#!/usr/bin/env python3
r"""Regenerates the Discord Rich Presence art in `assets/discord/`.

    python3 scripts/gen-discord-assets.py
    py scripts\gen-discord-assets.py

The images are uploaded by hand to the Discord Developer Portal. The icon and cover derive from the
logo; the play and pause badges are drawn here and have no other source.

    app-icon.png  General Information > App Icon, and the Rich Presence art keys "tunebirch" and
                  "melodia", the key v0.25.0 and earlier send
    cover.png     Rich Presence > Cover Image (16:9)
    playing.png   the Rich Presence art key "playing"
    paused.png    the Rich Presence art key "paused"

The keys are `payload.rs`'s ASSET_* constants, lowercase because Discord lowercases a key on upload.

Needs Inkscape and ImageMagick 7 on PATH.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOGO = ROOT / "assets/icons/logo.svg"
OUT = ROOT / "assets/discord"

ICON_SIZE = 1024  # the canvas the badges' coordinates are drawn on
COVER_WIDTH, COVER_HEIGHT = 1024, 576

# The logo's `tile` and `blade-lit` fills: recolouring the logo means recolouring these.
BACKGROUND = "#0F5E5A"
INK = "#F79A62"

# Without the write time, a rerun changes only the files whose pixels did.
UNSTAMPED = ("-define", "png:exclude-chunk=date,time")


class Failure(Exception):
    """Ends the run with its message on stderr rather than a traceback."""


@dataclass(frozen=True)
class Tools:
    inkscape: str
    magick: str
    scratch: Path


@dataclass(frozen=True)
class Badge:
    name: str
    # ImageMagick options that paint the shape on the background, the fill already `INK`.
    drawing: tuple[str, ...]


BADGES = (
    Badge(
        "playing",
        # The wide, round-joined stroke is what rounds the triangle's corners.
        (
            "-stroke", INK, "-strokewidth", "64",
            "-draw", "stroke-linejoin round polygon 400,320 400,704 730,512",
        ),
    ),
    Badge(
        "paused",
        (
            "-draw", "roundrectangle 312,296 456,728 48,48",
            "-draw", "roundrectangle 568,296 712,728 48,48",
        ),
    ),
)


def main() -> int:
    try:
        inkscape = find_tool("inkscape", "Inkscape")
        magick = find_tool("magick", "ImageMagick 7")
        OUT.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(prefix="tunebirch-discord-") as scratch:
            tools = Tools(inkscape, magick, Path(scratch))
            written = [
                paint_logo(tools, "app-icon.png", ICON_SIZE, ICON_SIZE),
                paint_logo(tools, "cover.png", COVER_WIDTH, COVER_HEIGHT),
            ]
            written += [paint_badge(tools, badge) for badge in BADGES]

        print(f"Wrote Discord assets to {OUT}:")
        for path in written:
            size = run(magick, "identify", "-format", "%wx%h", path)
            print(f"  {path.name:<12} {size}")
    except Failure as failure:
        print(f"error: {failure}", file=sys.stderr)
        return 1
    return 0


def find_tool(name: str, package: str) -> str:
    found = shutil.which(name)
    if found is None:
        raise Failure(f"{name} not found on PATH; install {package}")
    return found


def paint_logo(tools: Tools, name: str, width: int, height: int) -> Path:
    """Centres the tile on its own petrol, hiding its corners: Discord rounds or crops it."""
    tile = rasterize(tools, LOGO, height, height)
    out = OUT / name
    run(
        tools.magick,
        "-size", f"{width}x{height}", f"xc:{BACKGROUND}",
        tile, "-gravity", "center", "-composite", *UNSTAMPED, out,
    )
    return out


def paint_badge(tools: Tools, badge: Badge) -> Path:
    out = OUT / f"{badge.name}.png"
    run(
        tools.magick,
        "-size", f"{ICON_SIZE}x{ICON_SIZE}", f"xc:{BACKGROUND}",
        "-fill", INK, *badge.drawing, *UNSTAMPED, out,
    )
    return out


def rasterize(tools: Tools, svg: Path, width: int, height: int) -> Path:
    png = tools.scratch / f"{svg.stem}.png"
    run(
        tools.inkscape, svg,
        "--export-type=png", "--export-area-page", f"--export-filename={png}",
        "-w", str(width), "-h", str(height),
    )
    return png


def run(*command: str | Path) -> str:
    """Returns `command`'s stdout. Its stderr surfaces only on failure, Inkscape's being noise."""
    answer = subprocess.run(
        [str(part) for part in command],
        stdin=subprocess.DEVNULL,
        capture_output=True,
        text=True,
        errors="replace",
    )
    if answer.returncode != 0:
        raise Failure(f"{Path(command[0]).stem} failed: {answer.stderr.strip()}")
    return answer.stdout


if __name__ == "__main__":
    sys.exit(main())
