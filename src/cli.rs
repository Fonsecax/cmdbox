use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(
    name = "cmdbox",
    version,
    about = "CLI/TUI for the commands and snippets you always forget",
    long_about = None,
    after_help = "Run `cmdbox` with no subcommand to open the TUI.\n\
                  Queries are full-text, prefix-matched and accent-insensitive.\n\
                  Examples:\n  \
                    cmdbox add \"Pull image from GHCR\" \"docker pull ghcr.io/org/app:latest\" -t docker -t ghcr\n  \
                    cmdbox find ghcr --json | jq -r '.[0].cmd'\n  \
                    cmdbox run ghcr pull",
    arg_required_else_help = false
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Save a new snippet (use `--` before a command that starts with `-`)
    Add {
        /// Short description shown in results
        title: String,
        /// The command to save
        cmd: String,
        /// Tag for the snippet; repeat for more tags
        #[arg(short, long = "tag", value_name = "TAG")]
        tags: Vec<String>,
    },

    /// Search snippets by title, command or tag
    Find {
        /// Words to search for (all must match, as prefixes)
        #[arg(value_name = "QUERY")]
        query: Vec<String>,
        /// Print a JSON array instead of a table
        #[arg(long)]
        json: bool,
        /// Only show snippets with this exact tag
        #[arg(long, value_name = "TAG")]
        tag: Option<String>,
        /// Maximum number of results
        #[arg(long, default_value_t = 20, value_name = "N")]
        limit: usize,
        /// Print only the commands, one per line
        #[arg(long)]
        cmd_only: bool,
    },

    /// Run a snippet by id, or by a query that matches exactly one snippet
    Run {
        /// Snippet id, or words that identify a single snippet
        #[arg(required = true, value_name = "ID|QUERY")]
        target: Vec<String>,
    },

    /// Copy a snippet's command to the clipboard (by id or a query that matches exactly one)
    Copy {
        /// Snippet id, or words that identify a single snippet
        #[arg(required = true, value_name = "ID|QUERY")]
        target: Vec<String>,
    },

    /// Edit a snippet: pass flags for a quick change, or no flags to open $EDITOR
    Edit {
        /// Snippet id
        #[arg(value_name = "ID")]
        id: i64,
        /// Replace the title
        #[arg(long, value_name = "TEXT")]
        title: Option<String>,
        /// Replace the command
        #[arg(long, value_name = "CMD")]
        cmd: Option<String>,
        /// Add a tag; repeat for more tags
        #[arg(short, long = "tag", value_name = "TAG")]
        tags: Vec<String>,
        /// Remove a tag; repeat for more tags
        #[arg(long = "untag", value_name = "TAG")]
        untag: Vec<String>,
    },

    /// Remove a snippet by id
    #[command(visible_alias = "remove", alias = "delete")]
    Rm {
        /// Snippet id
        #[arg(value_name = "ID")]
        id: i64,
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
    },

    /// Import snippets from a bash history file or a JSON export
    Import {
        #[command(subcommand)]
        source: ImportSource,
    },

    /// Export all snippets as JSON
    Export {
        /// Write to a file instead of stdout
        #[arg(short, long, value_name = "FILE")]
        output: Option<PathBuf>,
    },

    /// Open the interactive TUI (same as running `cmdbox` with no subcommand)
    Tui,
}

#[derive(Debug, Subcommand)]
pub enum ImportSource {
    /// Import commands from a bash history file (default: $HISTFILE or ~/.bash_history)
    History {
        /// History file to read
        #[arg(short, long, value_name = "FILE")]
        file: Option<PathBuf>,
        /// Show what would be imported without touching the database
        #[arg(long)]
        dry_run: bool,
        /// Also import trivial commands such as `ls`, `cd` and `pwd`
        #[arg(long)]
        all: bool,
    },

    /// Import snippets from a JSON export
    Json {
        /// JSON file produced by `cmdbox export`
        #[arg(value_name = "FILE")]
        file: PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_definition_is_consistent() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_add_with_repeated_tags() {
        let cli = Cli::try_parse_from([
            "cmdbox",
            "add",
            "Pull image",
            "docker pull app",
            "-t",
            "docker",
            "--tag",
            "ghcr",
        ])
        .unwrap();
        match cli.command {
            Some(Command::Add { title, cmd, tags }) => {
                assert_eq!(title, "Pull image");
                assert_eq!(cmd, "docker pull app");
                assert_eq!(tags, vec!["docker", "ghcr"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_find_defaults_and_options() {
        let cli = Cli::try_parse_from(["cmdbox", "find", "ghcr", "pull", "--json"]).unwrap();
        match cli.command {
            Some(Command::Find {
                query,
                json,
                tag,
                limit,
                cmd_only,
            }) => {
                assert_eq!(query, vec!["ghcr", "pull"]);
                assert!(json);
                assert!(tag.is_none());
                assert_eq!(limit, 20);
                assert!(!cmd_only);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn find_allows_queries_starting_with_a_dash_after_double_dash() {
        let cli = Cli::try_parse_from(["cmdbox", "find", "--json", "--", "--force"]).unwrap();
        match cli.command {
            Some(Command::Find { query, json, .. }) => {
                assert_eq!(query, vec!["--force"]);
                assert!(json);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn bare_invocation_has_no_subcommand() {
        let cli = Cli::try_parse_from(["cmdbox"]).unwrap();
        assert!(cli.command.is_none());
    }

    #[test]
    fn run_requires_a_target() {
        assert!(Cli::try_parse_from(["cmdbox", "run"]).is_err());
    }

    #[test]
    fn parses_edit_flags() {
        let cli = Cli::try_parse_from([
            "cmdbox",
            "edit",
            "7",
            "--title",
            "New title",
            "--cmd",
            "echo new",
            "-t",
            "a",
            "--tag",
            "b",
            "--untag",
            "old",
        ])
        .unwrap();
        match cli.command {
            Some(Command::Edit {
                id,
                title,
                cmd,
                tags,
                untag,
            }) => {
                assert_eq!(id, 7);
                assert_eq!(title.as_deref(), Some("New title"));
                assert_eq!(cmd.as_deref(), Some("echo new"));
                assert_eq!(tags, vec!["a", "b"]);
                assert_eq!(untag, vec!["old"]);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn edit_without_change_flags_is_valid_and_opens_the_editor() {
        let cli = Cli::try_parse_from(["cmdbox", "edit", "3"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Edit {
                id: 3,
                title: None,
                cmd: None,
                tags,
                untag,
            }) if tags.is_empty() && untag.is_empty()
        ));
        assert!(
            Cli::try_parse_from(["cmdbox", "edit"]).is_err(),
            "id is required"
        );
    }

    #[test]
    fn parses_rm_with_aliases_and_copy() {
        for name in ["rm", "remove", "delete"] {
            let cli = Cli::try_parse_from(["cmdbox", name, "5", "--yes"]).unwrap();
            assert!(matches!(
                cli.command,
                Some(Command::Rm { id: 5, yes: true })
            ));
        }
        let cli = Cli::try_parse_from(["cmdbox", "rm", "5"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Rm { id: 5, yes: false })
        ));
        assert!(Cli::try_parse_from(["cmdbox", "rm"]).is_err());

        let cli = Cli::try_parse_from(["cmdbox", "copy", "ghcr", "pull"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Copy { target }) if target == ["ghcr", "pull"]
        ));
        assert!(Cli::try_parse_from(["cmdbox", "copy"]).is_err());
    }

    #[test]
    fn parses_import_and_export_variants() {
        let cli =
            Cli::try_parse_from(["cmdbox", "import", "history", "--dry-run", "--all"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Import {
                source: ImportSource::History {
                    file: None,
                    dry_run: true,
                    all: true
                }
            })
        ));
        let cli = Cli::try_parse_from(["cmdbox", "import", "json", "backup.json"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Import {
                source: ImportSource::Json { .. }
            })
        ));
        let cli = Cli::try_parse_from(["cmdbox", "export", "-o", "out.json"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Export { output: Some(_) })
        ));
    }
}
