# Contributing

Thanks for taking a look. Bug reports, fixes, features and translations are all
welcome, and a small PR needs no ceremony.

## Getting set up

[Building from Source](README.md#building-from-source) has the prerequisites and the
build. The toolchain is pinned by `rust-toolchain.toml`, so cargo picks the right one
on its own.

A build from this repository keeps its library, settings and database in a separate
`Tunebirch-dev` data directory, so you can break things without touching an installed
copy. Set `TUNEBIRCH_DATA_DIR` if you want a scratch directory of your own.

Run this once per clone, so the tree-wide formatting commits stay out of `git blame`:

```bash
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

Adding, changing or removing an `@tr(...)` string means regenerating the translation
catalogues, which needs two tools that building, testing and translating don't. The first
is the string extractor, at the `slint` version in the root `Cargo.toml`:

```bash
cargo install slint-tr-extractor --version <slint version> --locked
```

It moves with `slint`, and `scripts/update-translations.py` prints the exact line to run
when it is missing or out of step. The second is GNU gettext:

- Fedora: `sudo dnf install gettext`
- Debian and Ubuntu: `sudo apt install gettext`, since the default `gettext-base` has no
  `msgmerge`
- macOS: `brew install gettext`
- Windows: `winget install mlocati.GetText`, and Python 3 from python.org if it isn't
  installed, since that installer adds the `py` launcher. Then run the script as
  `py scripts\update-translations.py`. Open a new terminal first, since one already running
  doesn't see the PATH the installers set

The script itself is Python 3, standard library only.

## Reporting a bug

Open an issue with the bug report template, which says what to attach. A security
problem goes through the [security policy](SECURITY.md) instead, never a public issue.

## Before you build something big

For a fix or a small improvement, just open a PR. For anything with real scope, open
an issue first so we can agree on the shape. Tunebirch is opinionated about where things
live, and a conversation up front is cheaper than a rewrite after review.

Before proposing a different library, a different threading shape or a different boundary
between crates, read [`docs/adr/`](docs/adr/). Each record is one page and says what was
chosen, what was not, and what the choice costs, so you can see whether your idea was
already weighed and on what grounds. If it was and the grounds have changed, that is a good
issue to open. A change that moves one of those seams should name the ADR it follows, or add
one.

## Pull requests

- **Target `main`**, the only long-lived branch. Merging ships nothing on its own:
  releases are pushed tags.
- **One PR, one logical change**, with commit messages in the
  [Conventional Commits](https://www.conventionalcommits.org/) style the history uses.
- **Link the issue from the PR's Development sidebar** rather than writing `Fixes #N`.
  The link is set once on the branch and survives every reword of the description.
- **Say how you tested it.** For UI changes that means running the app, not just
  `cargo test`.
- **A change that alters the sound updates its fingerprint** in
  `crates/tunebirch/tests/effect_fingerprints.rs`: what the failure heard, and the why in the
  commit message.
- **A change to playback runs `scripts/compare-playback.py`** on Linux and pastes its table
  into the description, so a review sees what it costs against its base.

Before pushing:

```bash
cargo fmt --all
cargo clippy --all-targets --locked --workspace -- -D warnings
cargo test --locked --workspace
```

The lint configuration is strict on purpose, and `unwrap()` is denied everywhere,
tests included. Reach for `?`, for `expect()` with the invariant in the message, or
for `let ... else`.

If you add, change or remove a user-facing string, wrap it in `@tr(...)` and run
`scripts/update-translations.py`. It rebuilds the template,
`crates/tunebirch-ui/translations/tunebirch-ui.pot`, which nobody edits by hand. In every
catalogue beside it, each new or changed string comes back as an empty `msgstr`, or as a
`#, fuzzy` guess where gettext found a near match, for you to finish. A note for
translators goes in the `.slint` file as one `// Translators: …` line directly above the line
holding the `@tr`, with no second `@tr` on that line and at most 76 columns from
`Translators:` on. `cargo test` fails on a catalogue that is out of step with the source or
still has a fuzzy or empty entry. Slint shows either in English without a word, and a plural
counts as empty while any one of its forms is.

## What CI runs

Every pull request runs **PR Validation**: a `cargo audit` advisory scan, a `cargo fmt`
check, `clippy` with `-D warnings`, and the test suite on both Linux and Windows. The
Windows job skips the one integration test that needs an audio device. The aggregate
`pr-validation` check has to be green before a merge. Documentation-only changes skip
all six.

The Windows job is the one that can go red on a change you tested green locally, and
the usual cause is a path: build them with `Path::join` or `MAIN_SEPARATOR_STR` rather
than spelling a separator, in fixtures as much as in code.

Coverage is a separate manual run (**Actions → Deploy Coverage → Run workflow**),
published to [kenansalar.github.io/Tunebirch](https://kenansalar.github.io/Tunebirch/).

## On AI

Write it by hand or with an assistant, whichever you work best with. Review treats
both the same, which also means the bar is the same: you are responsible for what you
submit, so understand it well enough to explain it and fix it, and test it for real
rather than trusting generated tests.

If your assistant speaks MCP, `cargo mcp` runs the debug build with Slint's embedded MCP
server, which lets it read the element tree, click, type and take screenshots in the
running app. Point the client at `http://127.0.0.1:9315/mcp`; with Claude Code that is
`claude mcp add --transport http tunebirch-ui http://127.0.0.1:9315/mcp`. The server
listens on localhost only and has no authentication, and only a `cargo mcp` build carries
it, never a release.
