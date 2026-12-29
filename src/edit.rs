use std::env;
use std::fs;
use std::io::Write;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::model::{Snippet, normalize_tags};

/// The editable fields of a snippet, as shown in `$EDITOR`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnippetEdit {
    pub title: String,
    pub cmd: String,
    #[serde(default)]
    pub tags: Vec<String>,
}

impl SnippetEdit {
    pub fn from_snippet(snippet: &Snippet) -> Self {
        Self {
            title: snippet.title.clone(),
            cmd: snippet.cmd.clone(),
            tags: snippet.tags.clone(),
        }
    }

    /// Trim title and command, normalize tags, and reject empty title/command.
    pub fn validate(self) -> Result<Self> {
        let title = self.title.trim().to_string();
        let cmd = self.cmd.trim().to_string();
        if title.is_empty() {
            bail!("title cannot be empty");
        }
        if cmd.is_empty() {
            bail!("command cannot be empty");
        }
        Ok(Self {
            title,
            cmd,
            tags: normalize_tags(self.tags),
        })
    }
}

const TEMPLATE_HEADER: &str = "\
# Edit the snippet below, save and close the editor to apply the changes.
# title and cmd must not be empty. Use \"\"\"triple quotes\"\"\" for multi-line commands.
";

/// Render the editor template: a short comment header followed by TOML.
pub fn to_template(edit: &SnippetEdit) -> String {
    // Serializing three strings cannot fail.
    let body = toml::to_string(edit).unwrap_or_default();
    format!("{TEMPLATE_HEADER}\n{body}")
}

/// Parse an edited template back into a validated snippet edit.
pub fn from_template(raw: &str) -> Result<SnippetEdit> {
    let parsed: SnippetEdit = toml::from_str(raw)
        .context("the edited snippet is not valid TOML (or has unknown fields)")?;
    parsed.validate()
}

/// Open `$VISUAL` / `$EDITOR` (falling back to `vi`) on a temporary file seeded
/// with `initial`, wait for it to close, and return the file's new contents.
pub fn open_editor(initial: &str) -> Result<String> {
    edit_with(&editor_command(), initial)
}

/// Like [`open_editor`], but with an explicit editor command line.
fn edit_with(editor: &str, initial: &str) -> Result<String> {
    let mut file = tempfile::Builder::new()
        .prefix("cmdbox-edit-")
        .suffix(".toml")
        .tempfile()
        .context("failed to create a temporary file for the editor")?;
    file.write_all(initial.as_bytes())
        .context("failed to write the snippet to the temporary file")?;
    file.flush()?;

    let (program, args) = split_editor(editor);
    let status = Command::new(&program)
        .args(&args)
        .arg(file.path())
        .status()
        .with_context(|| format!("failed to start editor `{editor}` (set $VISUAL or $EDITOR)"))?;
    if !status.success() {
        bail!("editor `{editor}` exited with {status}; the snippet was left unchanged");
    }

    fs::read_to_string(file.path()).context("failed to read back the edited file")
}

/// `$VISUAL`, then `$EDITOR`, then `vi`.
fn editor_command() -> String {
    for var in ["VISUAL", "EDITOR"] {
        if let Ok(value) = env::var(var)
            && !value.trim().is_empty()
        {
            return value.trim().to_string();
        }
    }
    "vi".to_string()
}

/// Split an editor command line such as `code --wait` into program and arguments.
fn split_editor(editor: &str) -> (String, Vec<String>) {
    let mut parts = editor.split_whitespace();
    let program = parts.next().unwrap_or("vi").to_string();
    (program, parts.map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> SnippetEdit {
        SnippetEdit {
            title: "Pull image from GHCR".into(),
            cmd: "docker pull ghcr.io/org/app:latest".into(),
            tags: vec!["docker".into(), "ghcr".into()],
        }
    }

    #[test]
    fn template_roundtrips_including_multiline_and_unicode() {
        let edit = SnippetEdit {
            title: "Configuração de rede".into(),
            cmd: "ip addr show\nip route show\necho \"ação\"".into(),
            tags: vec!["rede".into()],
        };
        let template = to_template(&edit);
        assert!(
            template.starts_with("# Edit the snippet"),
            "template: {template}"
        );
        assert_eq!(from_template(&template).unwrap(), edit);
    }

    #[test]
    fn template_of_sample_is_plain_toml() {
        let template = to_template(&sample());
        assert!(
            template.contains("title = \"Pull image from GHCR\""),
            "{template}"
        );
        assert!(
            template.contains("cmd = \"docker pull ghcr.io/org/app:latest\""),
            "{template}"
        );
        assert_eq!(from_template(&template).unwrap(), sample());
    }

    #[test]
    fn from_template_normalizes_tags_and_trims_fields() {
        let raw = r##"
            # a comment the user left behind
            title = "  New title  "
            cmd = "  echo new  "
            tags = [" Docker ", "#GHCR", "docker"]
        "##;
        let edit = from_template(raw).unwrap();
        assert_eq!(edit.title, "New title");
        assert_eq!(edit.cmd, "echo new");
        assert_eq!(edit.tags, vec!["docker", "ghcr"]);
    }

    #[test]
    fn from_template_accepts_hand_written_triple_quoted_commands() {
        let raw = "title = \"Log\"\ncmd = \"\"\"\ngit log --oneline |\n  head -20\n\"\"\"\n";
        let edit = from_template(raw).unwrap();
        assert_eq!(edit.cmd, "git log --oneline |\n  head -20");
        assert!(edit.tags.is_empty(), "tags default to empty");
    }

    #[test]
    fn from_template_rejects_empty_fields_garbage_and_unknown_keys() {
        let err = from_template("title = \"  \"\ncmd = \"echo x\"\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("title cannot be empty"), "{err}");

        let err = from_template("title = \"T\"\ncmd = \"  \"\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("command cannot be empty"), "{err}");

        let err = from_template("this is not toml [").unwrap_err().to_string();
        assert!(err.contains("not valid TOML"), "{err}");

        let err = from_template("title = \"T\"\ncmd = \"echo x\"\ntgas = [\"typo\"]\n")
            .unwrap_err()
            .to_string();
        assert!(err.contains("not valid TOML"), "{err}");

        // An emptied file loses the required fields.
        assert!(from_template("# only comments\n").is_err());
    }

    #[test]
    fn split_editor_separates_program_and_arguments() {
        assert_eq!(split_editor("vim"), ("vim".to_string(), vec![]));
        assert_eq!(
            split_editor("  code   --wait  --reuse-window "),
            (
                "code".to_string(),
                vec!["--wait".to_string(), "--reuse-window".to_string()]
            )
        );
    }

    #[cfg(unix)]
    fn fake_editor(dir: &std::path::Path, body: &str) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-editor.sh");
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[cfg(unix)]
    #[test]
    fn edit_with_returns_what_the_editor_wrote() {
        let dir = tempfile::tempdir().unwrap();
        let editor = fake_editor(
            dir.path(),
            "printf 'title = \"Edited\"\\ncmd = \"echo edited\"\\ntags = [\"x\"]\\n' > \"$1\"",
        );
        let out = edit_with(&editor, "original").unwrap();
        assert_eq!(from_template(&out).unwrap().title, "Edited");
    }

    #[cfg(unix)]
    #[test]
    fn edit_with_passes_the_seeded_template_to_the_editor() {
        let dir = tempfile::tempdir().unwrap();
        // Echo the seeded file back, proving the editor receives the initial contents.
        let editor = fake_editor(dir.path(), "cat \"$1\"");
        let initial = to_template(&sample());
        assert_eq!(edit_with(&editor, &initial).unwrap(), initial);
    }

    #[cfg(unix)]
    #[test]
    fn edit_with_reports_a_failing_or_missing_editor() {
        let dir = tempfile::tempdir().unwrap();
        let failing = fake_editor(dir.path(), "exit 3");
        let err = edit_with(&failing, "x").unwrap_err().to_string();
        assert!(err.contains("left unchanged"), "{err}");

        let err = edit_with("/definitely/not/an/editor", "x")
            .unwrap_err()
            .to_string();
        assert!(err.contains("failed to start editor"), "{err}");
    }
}
