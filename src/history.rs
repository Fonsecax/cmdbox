use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::db::NewSnippet;
use crate::model::{now_epoch, truncate_chars};

/// Commands that are almost never worth saving from a shell history.
const NOISE: &[&str] = &[
    "ls", "ll", "la", "cd", "pwd", "clear", "exit", "history", "logout", "reset",
];

const MAX_TITLE_CHARS: usize = 80;

/// What `parse_bash_history` skipped.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ParseReport {
    pub skipped_noise: usize,
    pub skipped_duplicate: usize,
    pub skipped_marker: usize,
}

#[derive(Debug, Default)]
pub struct ParsedHistory {
    pub commands: Vec<String>,
    pub report: ParseReport,
}

/// Default history file: `$HISTFILE`, then `~/.bash_history`.
pub fn default_history_path() -> Option<PathBuf> {
    if let Some(path) = env::var_os("HISTFILE")
        && !path.is_empty()
    {
        return Some(PathBuf::from(path));
    }
    env::var_os("HOME").map(|home| PathBuf::from(home).join(".bash_history"))
}

/// Read and parse a bash history file. Non-UTF-8 bytes are replaced, not rejected.
pub fn read_bash_history(path: &Path, include_noise: bool) -> Result<ParsedHistory> {
    let bytes = fs::read(path)
        .with_context(|| format!("failed to read history file {}", path.display()))?;
    Ok(parse_bash_history(
        &String::from_utf8_lossy(&bytes),
        include_noise,
    ))
}

/// Extract unique, importable commands from bash history contents.
///
/// Skips blank lines, timestamps (`#1700000000`), histignore markers (`#+...`),
/// comments, trivial noise commands (unless `include_noise`) and duplicates.
pub fn parse_bash_history(content: &str, include_noise: bool) -> ParsedHistory {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut parsed = ParsedHistory::default();

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if is_history_marker(line) {
            parsed.report.skipped_marker += 1;
            continue;
        }
        if !include_noise && is_noise(line) {
            parsed.report.skipped_noise += 1;
            continue;
        }
        if !seen.insert(line) {
            parsed.report.skipped_duplicate += 1;
            continue;
        }
        parsed.commands.push(line.to_string());
    }
    parsed
}

/// Lines that are never commands: comments and the entry delimiters bash
/// writes (`#<timestamp>`, `#+<timestamp>` and the leaked `#+` histignore marker).
fn is_history_marker(line: &str) -> bool {
    line.starts_with('#')
}

fn is_noise(line: &str) -> bool {
    let mut words = line.split_whitespace();
    let Some(first) = words.next() else {
        return true;
    };
    if NOISE.contains(&first) {
        return true;
    }
    // A bare environment assignment such as `EDITOR=vim` is not a command worth keeping.
    first.contains('=') && words.next().is_none()
}

/// Turn plain commands into importable snippets tagged `history`.
pub fn to_new_snippets(commands: &[String]) -> Vec<NewSnippet> {
    let now = now_epoch();
    commands
        .iter()
        .map(|cmd| NewSnippet {
            title: truncate_chars(cmd, MAX_TITLE_CHARS),
            cmd: cmd.clone(),
            tags: vec!["history".to_string()],
            use_count: 0,
            updated_at: now,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_markers_noise_and_duplicates() {
        let content = "\
#1700000000
git status
ls
cd /tmp
git status

docker pull app
#+1700000001
pwd
# a comment
EDITOR=vim
git status
docker pull app
";
        let parsed = parse_bash_history(content, false);
        assert_eq!(parsed.commands, vec!["git status", "docker pull app"]);
        assert_eq!(parsed.report.skipped_marker, 3); // timestamp, #+, comment
        assert_eq!(parsed.report.skipped_noise, 4); // ls, cd /tmp, pwd, EDITOR=vim
        assert_eq!(parsed.report.skipped_duplicate, 3); // git status x2, docker pull x1
    }

    #[test]
    fn include_noise_keeps_trivial_commands_but_not_markers() {
        let parsed = parse_bash_history("#1700000000\nls\ncd /tmp\ngit status\n", true);
        assert_eq!(parsed.commands, vec!["ls", "cd /tmp", "git status"]);
        assert_eq!(parsed.report.skipped_noise, 0);
        assert_eq!(parsed.report.skipped_marker, 1);
    }

    #[test]
    fn hash_lines_are_markers_or_comments() {
        assert!(is_history_marker("#1700000000"));
        assert!(is_history_marker("#+1700000001"));
        assert!(is_history_marker("#+"));
        assert!(is_history_marker("# ls -la"));
        assert!(!is_history_marker("echo #123"));
        assert!(!is_history_marker("git status"));
    }

    #[test]
    fn lines_are_trimmed_and_keep_embedded_arguments() {
        let parsed =
            parse_bash_history("   docker   ps -a  \n\"git log --oneline | head\"\n", false);
        assert_eq!(
            parsed.commands,
            vec!["docker   ps -a", "\"git log --oneline | head\""]
        );
    }

    #[test]
    fn to_new_snippets_tags_history_and_truncates_long_titles() {
        let long = format!("echo {}", "x".repeat(200));
        let items = to_new_snippets(&[long.clone(), "git branch -r".to_string()]);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].cmd, long);
        assert_eq!(items[0].tags, vec!["history"]);
        assert_eq!(items[0].title.chars().count(), MAX_TITLE_CHARS);
        assert!(items[0].title.ends_with('…'));
        assert_eq!(items[1].title, "git branch -r");
        assert_eq!(items[1].use_count, 0);
    }

    #[test]
    fn read_replaces_invalid_utf8() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history");
        fs::write(&path, b"git status\n\xff\xfe broken\necho ok\n").unwrap();
        let parsed = read_bash_history(&path, false).unwrap();
        assert_eq!(parsed.commands.len(), 3);
        assert!(parsed.commands[0] == "git status");
        assert!(parsed.commands[2] == "echo ok");
    }

    #[test]
    fn read_reports_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let err = read_bash_history(&dir.path().join("missing"), false)
            .expect_err("must fail")
            .to_string();
        assert!(err.contains("missing"), "unexpected error: {err}");
    }
}
