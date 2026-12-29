# cmdbox

**CLI/TUI for the commands and snippets you always forget.**

[![CI](https://github.com/Fonsecax/cmdbox/actions/workflows/ci.yml/badge.svg)](https://github.com/Fonsecax/cmdbox/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Fonsecax/cmdbox)](https://github.com/Fonsecax/cmdbox/releases/latest)
[![crates.io](https://img.shields.io/crates/v/cmdbox.svg)](https://crates.io/crates/cmdbox)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)

"Which command was it again to pull the image from GHCR / switch branches / run the tests?"
Save it once, then search it in a few keystrokes, copy it or run it.

![cmdbox demo](https://raw.githubusercontent.com/Fonsecax/cmdbox/main/assets/demo.gif)

<sub>Recorded from a real session; regenerate it with
[`vhs demo.tape`](https://github.com/Fonsecax/cmdbox/blob/main/demo.tape).</sub>

## Features

- **Full-text search with SQLite FTS5.** Every word you type is matched as a prefix against
  the title, the command and its tags. Accents are ignored, so `configuracao` finds
  `Configuração de rede`.
- **Relevance ranking with `bm25()`.** A hit in the title weighs more than a hit in the tags,
  which weighs more than a hit in the command; ties are broken by how often you used the
  snippet.
- **Safe queries.** `ghcr.io`, `--force`, `"quotes"`, `AND`, `OR`, `a:b` and stray punctuation
  are all fine: input is tokenized and quoted before it reaches FTS5, never interpolated raw.
- **Copy or run.** `cmdbox run <id|query>` executes the command in your shell; `cmdbox copy`
  puts it on the clipboard; the TUI does both with `Enter` and `Ctrl-R`.
- **Edit and remove.** Change title, command or tags with flags (`cmdbox edit 3 --tag ops
  --untag old`) or by editing a TOML template in your `$EDITOR` (`cmdbox edit 3`). Remove
  snippets with `cmdbox rm 3` (asks for confirmation, `--yes` skips it). The TUI offers the
  same through `Ctrl-E` and `Ctrl-X`.
- **TUI with live filtering.** Type to narrow the list, arrow keys to pick, preview pane with
  the command, tags and usage count.
- **Pipe-friendly.** `find --json` prints a plain JSON array for `jq`; `find --cmd-only` prints
  bare commands.
- **Import from your shell history.** Pulls unique, non-trivial commands from
  `~/.bash_history` (or `$HISTFILE`) and tags them `history`.
- **JSON export/import.** Versioned, idempotent (commands already present are skipped), so it
  doubles as a backup format.
- **Single binary, local data.** One SQLite file under XDG directories, an optional TOML
  config, no network, no daemon.

## Installation

### Prebuilt binaries

No Rust toolchain needed. Download the archive for your platform from the
[latest release](https://github.com/Fonsecax/cmdbox/releases/latest) and unpack it:

```sh
tar -xzf cmdbox-*-x86_64-unknown-linux-gnu.tar.gz
install -Dm755 cmdbox ~/.local/bin/cmdbox
cmdbox --version
```

| Platform | Target in the archive name |
| --- | --- |
| Linux x86_64, glibc (Fedora, Ubuntu, Debian, ...) | `x86_64-unknown-linux-gnu` |
| Linux x86_64, static musl (works on any distro, e.g. Alpine) | `x86_64-unknown-linux-musl` |
| Linux aarch64, glibc | `aarch64-unknown-linux-gnu` |
| macOS, universal (Apple Silicon and Intel) | `universal-apple-darwin` |

Each archive contains the `cmdbox` binary and both license files. A checksum file with the
same name (minus `.tar.gz`) is published next to every archive:

```sh
sha256sum -c cmdbox-*-x86_64-unknown-linux-gnu.sha256
```

On macOS the binary is not notarized, so the first run may need
`xattr -d com.apple.quarantine ./cmdbox`. Make sure `~/.local/bin` is on your `PATH`.

### With Cargo (crates.io)

Requirements:

- Stable Rust, edition 2024 (Rust 1.85 or newer). If you do not have Rust yet:
  `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh` and open a new terminal.
- A C compiler (`gcc` or `clang`) and `make`, used to build the bundled SQLite. On Fedora:
  `sudo dnf install gcc`; on Debian/Ubuntu: `sudo apt install build-essential`.

```sh
cargo install cmdbox --locked
```

The crate is published on [crates.io/crates/cmdbox](https://crates.io/crates/cmdbox).

### From git or a local clone

```sh
cargo install --git https://github.com/Fonsecax/cmdbox --locked
```

Or from a local clone:

```sh
git clone https://github.com/Fonsecax/cmdbox
cd cmdbox
cargo install --path . --locked
```

`--locked` is optional; it builds with the exact dependency versions in `Cargo.lock`.

### Updating and uninstalling

`cargo install` refuses to overwrite a version that is already installed:

```text
Ignored package `cmdbox v0.1.0` is already installed, use --force to override
```

That is expected when the version you are installing is already present (it also happens when
you installed earlier from a local clone or from git). Reinstall/upgrade with the same source
plus `--force`:

```sh
cargo install cmdbox --locked --force                                      # from crates.io
cargo install --git https://github.com/Fonsecax/cmdbox --locked --force    # from git
```

Once a newer version is published on crates.io, a plain `cargo install cmdbox` upgrades
without `--force`. To remove cmdbox: `cargo uninstall cmdbox`.

### If `cmdbox` is not found

Cargo installs into `~/.cargo/bin`. The rustup installer adds that directory to your `PATH`
in your shell's startup file, so a terminal opened after installing Rust already finds it. In
a terminal that was open before, run `source "$HOME/.cargo/env"` once. If cargo prints
`be sure to add .../.cargo/bin to your PATH`, the install itself still succeeded — add
`export PATH="$HOME/.cargo/bin:$PATH"` to your `~/.bashrc` or `~/.zshrc`.

To build without installing: `cargo build --release` and copy `target/release/cmdbox`
somewhere on your `PATH`.

## Usage

```sh
# Save snippets (repeat -t for more tags; use `--` before commands starting with `-`)
cmdbox add "Pull image from GHCR" "docker pull ghcr.io/org/app:latest" -t docker -t ghcr
cmdbox add "List remote branches" "git branch -r" -t git
cmdbox add "Run the test suite" "cargo test --workspace" -t rust

# Search: table for humans...
$ cmdbox find ghcr
1  Pull image from GHCR  docker pull ghcr.io/org/app:latest

# ...JSON for scripts...
$ cmdbox find ghcr --json | jq -r '.[0].cmd'
docker pull ghcr.io/org/app:latest

# ...or just the command, ready to pipe
$ cmdbox find docker --cmd-only --limit 1
docker pull ghcr.io/org/app:latest

# Filter by exact tag
cmdbox find --tag git

# Run by id, or by words that identify exactly one snippet
cmdbox run 1
cmdbox run ghcr pull

# Copy to the clipboard (same id/query rules as run; the command is also printed to stdout)
cmdbox copy 1
cmdbox copy ghcr pull

# Open the TUI (same as running `cmdbox` with no subcommand)
cmdbox
```

### Editing and removing snippets

```sh
# Quick changes with flags (repeat --tag / --untag as needed)
cmdbox edit 1 --title "Pull image from GHCR" --cmd "docker pull ghcr.io/org/app:latest"
cmdbox edit 1 --tag registry --untag ghcr

# No flags: opens $VISUAL / $EDITOR on a TOML template
cmdbox edit 1
```

The editor template looks like this (multi-line commands use `"""triple quotes"""`); saving
an invalid file, closing the editor with an error, or leaving it unchanged all leave the
snippet untouched:

```toml
# Edit the snippet below, save and close the editor to apply the changes.
# title and cmd must not be empty. Use """triple quotes""" for multi-line commands.

title = "Pull image from GHCR"
cmd = "docker pull ghcr.io/org/app:latest"
tags = ["docker", "ghcr"]
```

```sh
cmdbox rm 3          # asks "Remove #3 `...`? [y/N]" on a terminal
cmdbox rm 3 --yes    # no prompt; required when stdin is not a terminal
```

`rm` also answers to `remove` and `delete`. Editing and removing keep the search index in
sync, and `edit` keeps the snippet's `use_count`. Deleting an id that does not exist is an
error (exit code `1`).

### Running and copying snippets safely

- `cmdbox run 12` runs snippet 12.
- `cmdbox run some words` runs the snippet only if the query matches **exactly one** snippet.
  With several matches nothing is executed: the candidates are listed on stderr and the exit
  code is `2`. With no match the exit code is `1`. `cmdbox copy` resolves its target the same
  way and prints nothing to stdout when it fails.
- The command runs through `$SHELL -c` (or `shell` from the config file) with inherited
  stdio, and `cmdbox run` exits with the command's own exit code (`128 + signal` if it is
  killed by a signal).
- `use_count` is incremented when the snippet is executed, which feeds the tie-breaking and
  the default "most used first" ordering. Copying does not count as a use.
- `cmdbox copy` always prints the command to stdout, so it can still be selected and pasted
  when no clipboard is available (it then warns on stderr).

### TUI

| Key | Action |
| --- | --- |
| *type* | Narrow the list (incremental full-text filter) |
| `↑` / `↓` (or `Ctrl-P` / `Ctrl-N`, `Tab`) | Move the selection (wraps around) |
| `Enter` | Copy the command to the clipboard and quit |
| `Ctrl-R` | Leave the TUI, run the command, wait for `Enter`, come back |
| `Ctrl-E` | Leave the TUI, edit the selected snippet in `$VISUAL`/`$EDITOR`, come back |
| `Ctrl-X` | Ask to remove the selected snippet; `y` confirms, `n` or `Esc` cancels |
| `Esc` | Clear the filter; with an empty filter, quit |
| `Backspace` | Delete the last filter character |
| `Ctrl-C` | Quit |

Editing and removal use `Ctrl-` combinations on purpose: every printable key, including `e`
and `x`, keeps typing into the filter. While the removal question is on the footer, other
keys are ignored until you answer `y` or `n`/`Esc`.

If no clipboard is available (for example over SSH without X11/Wayland), `Enter` prints the
command after leaving the TUI and warns on stderr instead.

## Importing

### Bash history

```sh
cmdbox import history                  # $HISTFILE, else ~/.bash_history
cmdbox import history --file ./hist    # explicit file
cmdbox import history --dry-run        # list what would be imported, touch nothing
cmdbox import history --all            # also keep trivial commands (ls, cd, pwd, ...)
```

The parser skips blank lines, timestamps (`#1700000000`), histignore markers (`#+...`),
comments, duplicates, commands already in the database, and by default the noise list
`ls, ll, la, cd, pwd, clear, exit, history, logout, reset` plus bare `VAR=value`
assignments. Imported snippets get the tag `history` and the command as title.
Non-UTF-8 bytes are replaced rather than rejected.

### JSON export/import

```sh
cmdbox export > backup.json
cmdbox export -o backup.json
cmdbox import json backup.json
```

```json
{
  "version": 1,
  "exported_at": 1798410578,
  "snippets": [
    {
      "title": "Pull image from GHCR",
      "cmd": "docker pull ghcr.io/org/app:latest",
      "tags": ["docker", "ghcr"],
      "use_count": 3,
      "updated_at": 1798410578
    }
  ]
}
```

- `find --json` emits the stored snippets as a plain array (`id`, `title`, `cmd`, `tags`,
  `use_count`, `updated_at`).
- Ids are not exported. `tags`, `use_count` and `updated_at` are optional when importing by
  hand. Only `"version": 1` is accepted; anything else is an error.
- Importing is idempotent: snippets whose `cmd` already exists are skipped, invalid entries
  (empty title or command) are counted and skipped.

## How search works

Snippets live in `snippets(id, title, cmd, tags, use_count, updated_at)` where `tags` is a
normalized comma-separated list (trimmed, lowercased, deduplicated). An external-content FTS5
table indexes `title`, `cmd` and `tags` with `tokenize = 'unicode61 remove_diacritics 2'`, kept
in sync by `AFTER INSERT`, `AFTER DELETE` and `AFTER UPDATE OF title, cmd, tags` triggers (so
bumping `use_count` does not rebuild the index row).

A search for `git branch` becomes the FTS5 expression `"git"* AND "branch"*`: every
alphanumeric run in your input is a quoted prefix term, all of them must match. Results are
ordered by `bm25(snippets_fts, 10.0, 1.0, 5.0)` (title 10, command 1, tags 5), then
`use_count DESC`, then `updated_at DESC`. A query with no searchable characters lists the most
used snippets first.

This is prefix-based full-text search, **not** typo-tolerant fuzzy matching: `ghcr` finds
`ghcr.io`, but `ghrc` does not.

## Data and configuration

| What | Where |
| --- | --- |
| Database | `$XDG_DATA_HOME/cmdbox/cmdbox.db` (default `~/.local/share/cmdbox/cmdbox.db`) |
| Config | `$XDG_CONFIG_HOME/cmdbox/config.toml` (default `~/.config/cmdbox/config.toml`) |
| `CMDBOX_DB` | Overrides the database path |
| `CMDBOX_CONFIG` | Overrides the config file path |
| `$HISTFILE` | History file used by `import history` when `--file` is not given |

All optional — `config.toml` may be empty or absent:

```toml
# Shell used by `cmdbox run` and the TUI's Ctrl-R. Defaults to $SHELL, then /bin/sh.
shell = "/bin/bash"

# Where to keep the database (a leading ~ is expanded). CMDBOX_DB wins over this.
db_path = "~/sync/cmdbox.db"
```

The database uses WAL mode, so CLI commands and the TUI can run at the same time. Schema
changes are applied automatically and tracked with `PRAGMA user_version`; opening a database
written by a newer cmdbox is refused with a clear error.

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success (including "no results" for `find`, which still prints `[]` with `--json`, and a cancelled `rm` prompt) |
| `1` | Error, or `run`/`copy` found no matching snippet / id |
| `2` | `run`/`copy` query is ambiguous; candidates are listed on stderr |
| other | `run` propagates the executed command's exit code |

## Development

```sh
cargo test --locked            # unit tests + end-to-end CLI tests
cargo clippy --all-targets --locked -- -D warnings
cargo fmt --all -- --check
```

CI runs formatting, clippy, tests and a release build on Linux and macOS for every push and
pull request. Tests never touch your real database: unit tests use in-memory SQLite or
`tempfile`, and the CLI tests point `CMDBOX_DB`/`CMDBOX_CONFIG` at a temporary directory.

The demo GIF is `assets/demo.gif`. `demo.tape` is a [VHS](https://github.com/charmbracelet/vhs)
script that reproduces the same sequence against a throwaway database.

### Releasing

Releases follow [Semantic Versioning](https://semver.org/) and every user-visible change is
listed in [CHANGELOG.md](CHANGELOG.md) under `Unreleased`. To cut a release: bump the version
in `Cargo.toml`, move the changelog entries under the new version heading, commit, then push a
tag (`git tag vX.Y.Z && git push origin vX.Y.Z`). The
[Release workflow](.github/workflows/release.yml) creates the GitHub Release with the matching
changelog section as notes and uploads the prebuilt archives and checksums.

## License

Licensed under either of
[Apache License, Version 2.0](https://github.com/Fonsecax/cmdbox/blob/main/LICENSE-APACHE) or
[MIT license](https://github.com/Fonsecax/cmdbox/blob/main/LICENSE-MIT) at your option.
