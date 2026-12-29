use std::fs;
use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};

use crate::cli::{Cli, Command, ImportSource};
use crate::config::{self, Config};
use crate::db::Db;
use crate::edit::{self, SnippetEdit};
use crate::history;
use crate::model::{Snippet, normalize_tags, truncate_chars};
use crate::run;
use crate::transfer;
use crate::tui;

/// Execute the parsed CLI, returning the process exit code.
///
/// Exit codes: `0` success, `1` error / no match, `2` ambiguous `run`/`copy` target.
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
        Some(Command::Copy { target }) => cmd_copy(&config, &target),
        Some(Command::Edit {
            id,
            title,
            cmd,
            tags,
            untag,
        }) => cmd_edit(&config, id, title.as_deref(), cmd.as_deref(), &tags, &untag),
        Some(Command::Rm { id, yes }) => cmd_rm(&config, id, yes),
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

/// Resolve a `run`/`copy` target. On failure, reports the problem (and the
/// candidates, when ambiguous) and returns the exit code to use instead.
fn resolve_or_fail(db: &Db, target: &[String]) -> Result<std::result::Result<Snippet, ExitCode>> {
    match resolve_target(db, target)? {
        Resolved::One(snippet) => Ok(Ok(snippet)),
        Resolved::None(message) => {
            eprintln!("error: {message}");
            Ok(Err(ExitCode::from(1)))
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
            Ok(Err(ExitCode::from(2)))
        }
    }
}

fn cmd_run(config: &Config, target: &[String]) -> Result<ExitCode> {
    let db = open_db(config)?;
    let snippet = match resolve_or_fail(&db, target)? {
        Ok(snippet) => snippet,
        Err(code) => return Ok(code),
    };
    let code = run::run_command(&snippet.cmd, config.shell.as_deref())?;
    db.increment_use(snippet.id)?;
    Ok(ExitCode::from((code & 0xff) as u8))
}

fn cmd_copy(config: &Config, target: &[String]) -> Result<ExitCode> {
    let db = open_db(config)?;
    let snippet = match resolve_or_fail(&db, target)? {
        Ok(snippet) => snippet,
        Err(code) => return Ok(code),
    };

    // Always print the command so it can be pasted even when no clipboard is available.
    println!("{}", snippet.cmd);
    if let Err(err) = copy_to_clipboard(&snippet.cmd) {
        eprintln!(
            "warning: clipboard unavailable ({err}); the command was printed to stdout instead"
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn copy_to_clipboard(cmd: &str) -> std::result::Result<(), String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.set_text(cmd))
        .map_err(|err| err.to_string())
}

fn cmd_edit(
    config: &Config,
    id: i64,
    title: Option<&str>,
    cmd: Option<&str>,
    add_tags: &[String],
    remove_tags: &[String],
) -> Result<ExitCode> {
    let db = open_db(config)?;
    let snippet = db
        .get(id)?
        .with_context(|| format!("no snippet with id {id}"))?;
    let before = SnippetEdit::from_snippet(&snippet);
    let has_flags =
        title.is_some() || cmd.is_some() || !add_tags.is_empty() || !remove_tags.is_empty();

    let after = if has_flags {
        let mut next = before.clone();
        if let Some(title) = title {
            next.title = title.to_string();
        }
        if let Some(cmd) = cmd {
            next.cmd = cmd.to_string();
        }
        for tag in add_tags {
            for tag in normalize_tags([tag.clone()]) {
                if !next.tags.contains(&tag) {
                    next.tags.push(tag);
                }
            }
        }
        for tag in remove_tags {
            for tag in normalize_tags([tag.clone()]) {
                next.tags.retain(|existing| existing != &tag);
            }
        }
        next.validate()?
    } else {
        let template = edit::to_template(&before);
        let raw = edit::open_editor(&template)?;
        edit::from_template(&raw)?
    };

    if after == before {
        println!("No changes to snippet #{id}.");
        return Ok(ExitCode::SUCCESS);
    }
    db.update(id, &after.title, &after.cmd, &after.tags)?;
    println!("Updated #{id}: {}", after.title);
    Ok(ExitCode::SUCCESS)
}

fn cmd_rm(config: &Config, id: i64, yes: bool) -> Result<ExitCode> {
    let db = open_db(config)?;
    let snippet = db
        .get(id)?
        .with_context(|| format!("no snippet with id {id}"))?;

    if !yes {
        if !io::stdin().is_terminal() {
            bail!("refusing to remove snippet #{id} without --yes (stdin is not a terminal)");
        }
        eprint!(
            "Remove #{} `{}` — {}? [y/N] ",
            snippet.id, snippet.title, snippet.cmd
        );
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if !matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Cancelled.");
            return Ok(ExitCode::SUCCESS);
        }
    }

    db.delete(id)?;
    println!("Removed #{}: {}", snippet.id, snippet.title);
    Ok(ExitCode::SUCCESS)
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
