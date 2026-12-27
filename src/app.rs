use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};

use crate::cli::{Cli, Command, ImportSource};
use crate::config::{self, Config};
use crate::db::Db;
use crate::history;
use crate::model::{Snippet, truncate_chars};
use crate::run;
use crate::transfer;
use crate::tui;

/// Execute the parsed CLI, returning the process exit code.
///
/// Exit codes: `0` success, `1` error / no match, `2` ambiguous `run` target.
pub fn dispatch(cli: Cli) -> Result<ExitCode> {
    let config = Config::load()?;
    match cli.command {
        None | Some(Command::Tui) => cmd_tui(&config),
        Some(Command::Add { title, cmd, tags }) => cmd_add(&config, &title, &cmd, &tags),
        Some(Command::Find {
            query,
            json,
            tag,
            limit,
            cmd_only,
        }) => cmd_find(
            &config,
            &query.join(" "),
            json,
            tag.as_deref(),
            limit,
            cmd_only,
        ),
        Some(Command::Run { target }) => cmd_run(&config, &target),
        Some(Command::Import { source }) => match source {
            ImportSource::History { file, dry_run, all } => {
                cmd_import_history(&config, file.as_deref(), dry_run, all)
            }
            ImportSource::Json { file } => cmd_import_json(&config, &file),
        },
        Some(Command::Export { output }) => cmd_export(&config, output.as_deref()),
    }
}

fn open_db(config: &Config) -> Result<Db> {
    Db::open(&config::resolve_db_path(config)?)
}

fn cmd_add(config: &Config, title: &str, cmd: &str, tags: &[String]) -> Result<ExitCode> {
    let db = open_db(config)?;
    let snippet = db.add(title, cmd, tags)?;
    println!("Added #{}: {}", snippet.id, snippet.title);
    Ok(ExitCode::SUCCESS)
}

fn cmd_find(
    config: &Config,
    query: &str,
    json: bool,
    tag: Option<&str>,
    limit: usize,
    cmd_only: bool,
) -> Result<ExitCode> {
    let db = open_db(config)?;
    let results = db.find(Some(query), tag, limit)?;

    if json {
        println!("{}", serde_json::to_string(&results)?);
        return Ok(ExitCode::SUCCESS);
    }
    if cmd_only {
        for snippet in &results {
            println!("{}", snippet.cmd);
        }
        return Ok(ExitCode::SUCCESS);
    }
    if results.is_empty() {
        println!("No snippets found.");
        return Ok(ExitCode::SUCCESS);
    }
    print!("{}", format_table(&results));
    Ok(ExitCode::SUCCESS)
}

fn format_table(snippets: &[Snippet]) -> String {
    let id_width = snippets
        .iter()
        .map(|s| s.id.to_string().len())
        .max()
        .unwrap_or(1);
    let title_width = snippets
        .iter()
        .map(|s| s.title.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(8, 36);

    let mut out = String::new();
    for snippet in snippets {
        let title = truncate_chars(&snippet.title.replace('\n', " "), title_width);
        let padding = title_width.saturating_sub(title.chars().count());
        let cmd = snippet.cmd.lines().next().unwrap_or("");
        out.push_str(&format!(
            "{:>width$}  {}{}  {}\n",
            snippet.id,
            title,
            " ".repeat(padding),
            cmd,
            width = id_width
        ));
    }
    out
}

enum Resolved {
    One(Snippet),
    None(String),
    Many(Vec<Snippet>),
}

fn resolve_target(db: &Db, target: &[String]) -> Result<Resolved> {
    if target.len() == 1
        && let Ok(id) = target[0].parse::<i64>()
    {
        return Ok(match db.get(id)? {
            Some(snippet) => Resolved::One(snippet),
            None => Resolved::None(format!("no snippet with id {id}")),
        });
    }

    let query = target.join(" ");
    let hits = db.find(Some(&query), None, 2)?;
    match hits.len() {
        0 => Ok(Resolved::None(format!("no snippet matches `{query}`"))),
        1 => Ok(Resolved::One(hits.into_iter().next().expect("one hit"))),
        _ => Ok(Resolved::Many(db.find(Some(&query), None, 10)?)),
    }
}

fn cmd_run(config: &Config, target: &[String]) -> Result<ExitCode> {
    let db = open_db(config)?;
    match resolve_target(&db, target)? {
        Resolved::One(snippet) => {
            let code = run::run_command(&snippet.cmd, config.shell.as_deref())?;
            db.increment_use(snippet.id)?;
            Ok(ExitCode::from((code & 0xff) as u8))
        }
        Resolved::None(message) => {
            eprintln!("error: {message}");
            Ok(ExitCode::from(1))
        }
        Resolved::Many(candidates) => {
            eprintln!(
                "error: `{}` matches {} snippets; be more specific or pass an id:",
                target.join(" "),
                candidates.len()
            );
            for candidate in &candidates {
                eprintln!(
                    "  {:>4}  {}  —  {}",
                    candidate.id, candidate.title, candidate.cmd
                );
            }
            Ok(ExitCode::from(2))
        }
    }
}

fn cmd_import_history(
    config: &Config,
    file: Option<&Path>,
    dry_run: bool,
    all: bool,
) -> Result<ExitCode> {
    let path = match file {
        Some(path) => path.to_path_buf(),
        None => history::default_history_path()
            .context("cannot determine the history file; pass --file")?,
    };
    let parsed = history::read_bash_history(&path, all)?;
    let items = history::to_new_snippets(&parsed.commands);
    let report = &parsed.report;

    if dry_run {
        println!(
            "Would import {} snippets from {} (noise skipped: {}, duplicates: {}, markers: {})",
            items.len(),
            path.display(),
            report.skipped_noise,
            report.skipped_duplicate,
            report.skipped_marker
        );
        for item in &items {
            println!("  {}", item.cmd);
        }
        return Ok(ExitCode::SUCCESS);
    }

    let db = open_db(config)?;
    let outcome = db.import(&items)?;
    println!(
        "Imported {} snippets from {}",
        outcome.imported,
        path.display()
    );
    println!(
        "Skipped: {} already in database, {} noise, {} duplicates, {} markers, {} invalid",
        outcome.skipped_existing,
        report.skipped_noise,
        report.skipped_duplicate,
        report.skipped_marker,
        outcome.skipped_invalid
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_import_json(config: &Config, file: &Path) -> Result<ExitCode> {
    let raw =
        fs::read_to_string(file).with_context(|| format!("failed to read {}", file.display()))?;
    let export = transfer::from_json(&raw)?;
    let db = open_db(config)?;
    let report = transfer::import(&db, &export)?;
    println!(
        "Imported {} snippets ({} already existed, {} invalid)",
        report.imported, report.skipped_existing, report.skipped_invalid
    );
    Ok(ExitCode::SUCCESS)
}

fn cmd_export(config: &Config, output: Option<&Path>) -> Result<ExitCode> {
    let db = open_db(config)?;
    let mut json = transfer::to_json(&transfer::export(&db)?)?;
    json.push('\n');

    match output {
        Some(path) => {
            fs::write(path, json).with_context(|| format!("failed to write {}", path.display()))?;
            eprintln!("Exported {} snippets to {}", db.count()?, path.display());
        }
        None => {
            print!("{json}");
            io::stdout().flush()?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn cmd_tui(config: &Config) -> Result<ExitCode> {
    let db = open_db(config)?;
    if let Some(cmd) = tui::run(&db, config.shell.as_deref())? {
        // Clipboard was unavailable: hand the command to stdout so it can still be copied.
        println!("{cmd}");
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snippet(id: i64, title: &str, cmd: &str) -> Snippet {
        Snippet {
            id,
            title: title.into(),
            cmd: cmd.into(),
            tags: vec![],
            use_count: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn table_aligns_columns_and_uses_the_first_command_line() {
        let table = format_table(&[
            snippet(7, "Multi\nline title", "echo one\necho two"),
            snippet(
                123,
                "Pull image from GHCR",
                "docker pull ghcr.io/org/app:latest",
            ),
        ]);
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "  7  Multi line title      echo one");
        assert_eq!(
            lines[1],
            "123  Pull image from GHCR  docker pull ghcr.io/org/app:latest"
        );
    }

    #[test]
    fn table_truncates_long_titles_to_thirty_six_columns() {
        let long_title = "x".repeat(80);
        let table = format_table(&[snippet(1, &long_title, "echo hi")]);
        assert_eq!(table, format!("1  {}…  echo hi\n", "x".repeat(35)));
    }
}
