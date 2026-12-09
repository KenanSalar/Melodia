#!/usr/bin/env python3
"""Compares what playback costs in two builds of Melodia, on Linux, with nothing to switch by hand.

Builds the playback_cost example at a base revision and from the working tree, runs every case
both builds know on the same music, the two taking turns, and prints a Markdown table to paste into
the PR. Standard library only:

    python3 scripts/compare-playback.py --music ~/Music/Some/Album
    python3 scripts/compare-playback.py --music DIR --base main --runs 9

The base defaults to where the branch left main, and has to carry the example: an older one is
refused rather than patched. It is checked out in a detached worktree under target/, kept for the
next run (git worktree remove deletes it), and builds into a target directory of its own beside
it. Cargo checks a workspace crate by its sources' paths inside the crate, which both trees share,
so one shared directory hands a side the other's crate whenever its sources are the older. Two
identical binaries end the run, there being nothing to compare.

Each case plays the folder's audio files back to back, gapless, at the settings the effect
fingerprints pin, each file decoding whole before it plays. Music at 44.1 kHz keeps the cases that
match the device's rate free of conversion.

Columns, each per minute of music:

    CPU is user plus system time in milliseconds, as the median of the runs and their range. A
    change reads as real once head's median sits outside base's range.

    Allocations and KiB count every call into the allocator across the process, reallocations
    included.

    Peak RSS holds two decoded files, each in a ring sized for the longest, so it compares the two
    builds. The app's footprint is what measure-footprint.py measures.

    Output is identical when every run of both builds played the same samples, differs when each
    build agrees with itself and not with the other, and unstable when a build disagrees with
    itself or a deck held.
"""

from __future__ import annotations

import argparse
import filecmp
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
EXAMPLE = "playback_cost"
EXAMPLE_SOURCE = f"crates/melodia/examples/{EXAMPLE}.rs"
TARGET_DIR = REPO_ROOT / "target"
WORK_DIR = TARGET_DIR / "compare-playback"
BASE_TREE = WORK_DIR / "base"
BASE_TARGET_DIR = WORK_DIR / "base-target"
BUILD = ["cargo", "build", "--release", "--locked", "-p", "melodia", "--example", EXAMPLE]
MAIN_BRANCH = "main"
DEFAULT_RUNS = 5

MS_PER_MINUTE = 60_000
SECONDS_PER_MINUTE = 60
KIB = 1024


class Failure(Exception):
    """Ends the run with one line rather than a traceback."""


@dataclass
class Settings:
    music: Path
    base: str
    runs: int


@dataclass
class Build:
    label: str
    binary: Path


@dataclass
class Run:
    cpu_ms: float
    peak_rss_kib: int
    music_ms: int
    allocations: int
    bytes_allocated: int
    held_steps: int
    digest: str

    def per_minute(self, value: float) -> float:
        return value * MS_PER_MINUTE / self.music_ms


def parse_settings(argv: list[str] | None) -> Settings:
    parser = argparse.ArgumentParser(
        prog="scripts/compare-playback.py",
        description="Compares what playback costs in two builds. The docstring at the top of the "
        "script explains every column.",
    )
    parser.add_argument("--music", required=True, metavar="DIR", help="Folder of audio to play.")
    parser.add_argument(
        "--base",
        metavar="REV",
        help=f"Revision to compare against. Defaults to the merge base with {MAIN_BRANCH}.",
    )
    parser.add_argument(
        "--runs", type=int, default=DEFAULT_RUNS, help=f"Runs per build and case ({DEFAULT_RUNS})."
    )
    args = parser.parse_args(argv)

    music = Path(args.music).expanduser()
    if not music.is_dir():
        raise Failure(f"--music must be a folder, and {music} is not one.")
    if args.runs < 1:
        raise Failure("--runs must be at least 1.")
    base = args.base or git("merge-base", "HEAD", MAIN_BRANCH)
    revision = git("rev-parse", "--verify", f"{base}^{{commit}}")
    return Settings(music=music, base=revision, runs=args.runs)


def git(*args: str, cwd: Path = REPO_ROOT) -> str:
    answer = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True)
    if answer.returncode != 0:
        raise Failure(f"git {' '.join(args)}: {answer.stderr.strip()}")
    return answer.stdout.strip()


def build_base(revision: str) -> Build:
    try:
        git("cat-file", "-e", f"{revision}:{EXAMPLE_SOURCE}")
    except Failure:
        raise Failure(f"{revision[:12]} has no {EXAMPLE_SOURCE}. Pick a later --base.") from None
    if (BASE_TREE / ".git").exists():
        git("checkout", "--quiet", "--force", "--detach", revision, cwd=BASE_TREE)
    else:
        git("worktree", "prune")
        git("worktree", "add", "--quiet", "--detach", str(BASE_TREE), revision)
    return build("base", f"base {revision[:12]}", BASE_TREE, BASE_TARGET_DIR)


def build(side: str, label: str, tree: Path, target_dir: Path) -> Build:
    """Copied out of the target directory, which the next build of that side overwrites."""
    print(f"Building {label}", file=sys.stderr)
    built = subprocess.run([*BUILD, "--target-dir", str(target_dir)], cwd=tree)
    if built.returncode != 0:
        raise Failure(f"The {label} build failed.")
    binary = WORK_DIR / f"{side}-{EXAMPLE}"
    shutil.copy2(target_dir / "release" / "examples" / EXAMPLE, binary)
    return Build(label, binary)


def cases_of(build: Build) -> list[str]:
    listed = subprocess.run([build.binary, "--list"], capture_output=True, text=True)
    if listed.returncode != 0:
        raise Failure(f"{build.label} could not list its cases: {listed.stderr.strip()}")
    return listed.stdout.splitlines()


def measure(build: Build, case: str, music: Path) -> Run:
    """Reaps the process itself, since wait4 is what hands back its CPU time and peak RSS."""
    command = [build.binary, "--case", case, music]
    process = subprocess.Popen(command, stdout=subprocess.PIPE, text=True)
    assert process.stdout is not None
    line = process.stdout.read()
    _, status, usage = os.wait4(process.pid, 0)
    process.returncode = os.waitstatus_to_exitcode(status)
    if process.returncode != 0:
        raise Failure(f"{build.label} failed on {case!r} with exit code {process.returncode}.")
    report = json.loads(line)
    return Run(
        cpu_ms=(usage.ru_utime + usage.ru_stime) * 1000,
        peak_rss_kib=usage.ru_maxrss,
        music_ms=report["music_ms"],
        allocations=report["allocations"],
        bytes_allocated=report["bytes_allocated"],
        held_steps=report["held_steps"],
        digest=report["digest"],
    )


Runs = dict[str, dict[str, list[Run]]]


def measure_all(builds: tuple[Build, Build], cases: list[str], settings: Settings) -> Runs:
    """Base and head take turns, the first of each pair flipping every run, so drift hits both."""
    runs: Runs = {build.label: {case: [] for case in cases} for build in builds}
    for case in cases:
        print(f"Measuring {case}", file=sys.stderr)
        for index in range(settings.runs):
            for side in builds if index % 2 == 0 else reversed(builds):
                runs[side.label][case].append(measure(side, case, settings.music))
    return runs


def spread(values: list[float]) -> str:
    return f"{statistics.median(values):,.0f} ({min(values):,.0f}–{max(values):,.0f})"


def median_per_minute(runs: list[Run], field: str, unit: float = 1) -> str:
    return f"{statistics.median(run.per_minute(getattr(run, field)) / unit for run in runs):,.0f}"


def peak_rss_mib(runs: list[Run]) -> str:
    return f"{statistics.median(run.peak_rss_kib for run in runs) / KIB:,.0f}"


def verdict(base: list[Run], head: list[Run]) -> str:
    base_digests = {run.digest for run in base}
    head_digests = {run.digest for run in head}
    if any(run.held_steps for run in base + head) or len(base_digests) > 1 or len(head_digests) > 1:
        return "unstable"
    return "identical" if base_digests == head_digests else "differs"


def report(builds: tuple[Build, Build], runs: Runs, cases: list[str]) -> str:
    sides = [runs[build.label] for build in builds]
    lines = [
        "| Case | CPU ms/min, base | CPU ms/min, head | Allocations/min | KiB/min | Peak RSS MiB "
        "| Output |",
        "|---|---|---|---|---|---|---|",
    ]
    for case in cases:
        base, head = (side[case] for side in sides)
        cpu = [[run.per_minute(run.cpu_ms) for run in side] for side in (base, head)]
        allocations = " → ".join(median_per_minute(side, "allocations") for side in (base, head))
        kib = " → ".join(median_per_minute(side, "bytes_allocated", KIB) for side in (base, head))
        rss = " → ".join(peak_rss_mib(side) for side in (base, head))
        lines.append(
            f"| {case} | {spread(cpu[0])} | {spread(cpu[1])} | {allocations} | {kib} | {rss} "
            f"| {verdict(base, head)} |"
        )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    try:
        if not sys.platform.startswith("linux"):
            raise Failure("Linux only: CPU time and peak RSS come from wait4's rusage.")
        settings = parse_settings(argv)
        started = time.monotonic()
        WORK_DIR.mkdir(parents=True, exist_ok=True)
        builds = (
            build_base(settings.base),
            build("head", "head (working tree)", REPO_ROOT, TARGET_DIR),
        )
        built = time.monotonic()
        if filecmp.cmp(builds[0].binary, builds[1].binary, shallow=False):
            print(f"{builds[0].label} and head build identical binaries: nothing to compare.")
            return 0

        listed = [cases_of(build) for build in builds]
        cases = [case for case in listed[1] if case in listed[0]]
        if not cases:
            raise Failure("The two builds share no case.")
        runs = measure_all(builds, cases, settings)
        finished = time.monotonic()

        print(report(builds, runs, cases))
        music_minutes = runs[builds[0].label][cases[0]][0].music_ms / MS_PER_MINUTE
        build_minutes = (built - started) / SECONDS_PER_MINUTE
        measure_minutes = (finished - built) / SECONDS_PER_MINUTE
        print(
            f"\n{settings.runs} runs per build and case on {music_minutes:.1f} min of music, "
            f"against {builds[0].label}: built in {build_minutes:.1f} min, measured in "
            f"{measure_minutes:.1f} min."
        )
        for side, own, other in zip(builds, listed, reversed(listed)):
            unshared = [case for case in own if case not in other]
            if unshared:
                print(f"Only {side.label} knows: {', '.join(unshared)}.")
        return 0
    except Failure as failure:
        print(f"ERROR: {failure}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130


if __name__ == "__main__":
    sys.exit(main())
