# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this
project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

[Unreleased]: https://github.com/Fonsecax/cmdbox/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Fonsecax/cmdbox/releases/tag/v0.1.0
