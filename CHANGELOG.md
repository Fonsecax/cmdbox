# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1] - 2026-12-28

### Changed

- Documentation-only release: the crate published to crates.io now carries the current
  README, with the crates.io badge, the `cargo install cmdbox` instructions and the refreshed
  demo GIF. No code changes since 0.2.0.

## [0.2.0] - 2026-12-28

### Added

- `cmdbox edit <id>`: change `--title`, `--cmd`, add tags with `-t/--tag` and remove them
  with `--untag`; with no flags it opens `$VISUAL`/`$EDITOR` on a TOML template of the snippet
  (multi-line commands supported). Invalid or unchanged edits leave the snippet untouched,
  and `use_count` is preserved.
- `cmdbox rm <id>` (aliases `remove`, `delete`): removes a snippet after a `[y/N]`
  confirmation on the terminal; `--yes` skips the prompt and is required when stdin is not a
  terminal.
- `cmdbox copy <id|query>`: copies the snippet's command to the clipboard, using the same
  target resolution and exit codes as `run` (unique match only; ambiguous targets list the
  candidates and exit `2`). The command is also printed to stdout, and a warning is printed
  on stderr when no clipboard is available. Copying does not increment `use_count`.
- TUI: `Ctrl-E` edits the selected snippet in `$VISUAL`/`$EDITOR` and returns to the TUI;
  `Ctrl-X` removes it after a `y`/`n` confirmation shown in the footer. `Ctrl-` combinations
  were chosen so plain keys such as `e` and `x` keep filtering.
- Prebuilt binary archives (Linux x86_64 glibc/musl, Linux aarch64, universal macOS) with
  SHA-256 checksums, published by the release workflow on every version tag.

### Changed

- `README`: prebuilt binary install instructions, editing/removing/copying sections, updated
  TUI key table and exit codes.

## [0.1.0] - 2026-12-27

First public release.

### Added

- `cmdbox add <title> <cmd> -t <tag>...` to save a snippet with optional tags.
- `cmdbox find [QUERY] [--json] [--tag TAG] [--limit N] [--cmd-only]`: full-text search over
  title, command and tags, powered by SQLite FTS5 (prefix matching per word,
  accent-insensitive) ranked with `bm25()` (title > tags > command) and `use_count` as
  tie-breaker. User input is tokenized and quoted, so punctuation and FTS5 operators never
  break a query.
- `cmdbox run <id|query>`: execute a snippet through `$SHELL -c`, with the snippet's exit code
  propagated. A query only runs when it matches exactly one snippet; otherwise the candidates
  are listed and the exit code is `2`.
- `cmdbox` / `cmdbox tui`: interactive TUI (ratatui) with incremental filtering, preview pane,
  `Enter` to copy the command to the clipboard (falls back to printing it when no clipboard is
  available) and `Ctrl-R` to run it in the real terminal and come back.
- `cmdbox import history [--file FILE] [--dry-run] [--all]`: import unique commands from a
  bash history file, skipping timestamps, histignore markers, comments, duplicates and common
  noise (`ls`, `cd`, `pwd`, ...). Imported snippets are tagged `history`.
- `cmdbox export [-o FILE]` and `cmdbox import json FILE`: versioned JSON backup/transfer;
  imports are idempotent and skip commands that already exist.
- XDG data/config locations, `CMDBOX_DB` / `CMDBOX_CONFIG` overrides, and an optional
  `config.toml` (`shell`, `db_path`).
- SQLite schema migrations tracked with `PRAGMA user_version`; databases from a newer schema
  are rejected with a clear error.
- 88 tests (unit + end-to-end CLI), clippy/fmt enforcement, and a GitHub Actions CI workflow
  on Linux and macOS.
- README with a recorded demo GIF and a VHS script (`demo.tape`) to regenerate it.
- Dual license: MIT OR Apache-2.0.

[Unreleased]: https://github.com/Fonsecax/cmdbox/compare/v0.2.1...HEAD
[0.2.1]: https://github.com/Fonsecax/cmdbox/releases/tag/v0.2.1
[0.2.0]: https://github.com/Fonsecax/cmdbox/releases/tag/v0.2.0
[0.1.0]: https://github.com/Fonsecax/cmdbox/releases/tag/v0.1.0
