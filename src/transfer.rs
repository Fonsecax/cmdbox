use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::db::{Db, ImportReport, NewSnippet};
use crate::model::now_epoch;

pub const EXPORT_VERSION: u32 = 1;

/// Top-level shape of an exported JSON file.
#[derive(Debug, Serialize, Deserialize)]
pub struct ExportFile {
    pub version: u32,
    pub exported_at: i64,
    pub snippets: Vec<ExportSnippet>,
}

/// One exported snippet. Optional fields default so hand-written files work too.
#[derive(Debug, Serialize, Deserialize)]
pub struct ExportSnippet {
    pub title: String,
    pub cmd: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub use_count: i64,
    #[serde(default)]
    pub updated_at: Option<i64>,
}

/// Snapshot every snippet in the database (ids are not exported).
pub fn export(db: &Db) -> Result<ExportFile> {
    let snippets = db
        .all()?
        .into_iter()
        .map(|snippet| ExportSnippet {
            title: snippet.title,
            cmd: snippet.cmd,
            tags: snippet.tags,
            use_count: snippet.use_count,
            updated_at: Some(snippet.updated_at),
        })
        .collect();
    Ok(ExportFile {
        version: EXPORT_VERSION,
        exported_at: now_epoch(),
        snippets,
    })
}

pub fn to_json(file: &ExportFile) -> Result<String> {
    Ok(serde_json::to_string_pretty(file)?)
}

/// Parse and validate an export file.
pub fn from_json(raw: &str) -> Result<ExportFile> {
    let file: ExportFile = serde_json::from_str(raw).context("invalid export JSON")?;
    if file.version != EXPORT_VERSION {
        bail!(
            "unsupported export version {} (this build supports version {})",
            file.version,
            EXPORT_VERSION
        );
    }
    Ok(file)
}

/// Import an export file, skipping commands that already exist.
pub fn import(db: &Db, file: &ExportFile) -> Result<ImportReport> {
    let now = now_epoch();
    let items: Vec<NewSnippet> = file
        .snippets
        .iter()
        .map(|snippet| NewSnippet {
            title: snippet.title.clone(),
            cmd: snippet.cmd.clone(),
            tags: snippet.tags.clone(),
            use_count: snippet.use_count,
            updated_at: snippet.updated_at.unwrap_or(now),
        })
        .collect();
    db.import(&items)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_json_applies_defaults_for_optional_fields() {
        let raw = r#"{"version":1,"exported_at":0,"snippets":[{"title":"T","cmd":"echo t"}]}"#;
        let file = from_json(raw).unwrap();
        assert_eq!(file.version, 1);
        assert_eq!(file.snippets.len(), 1);
        assert_eq!(file.snippets[0].title, "T");
        assert!(file.snippets[0].tags.is_empty());
        assert_eq!(file.snippets[0].use_count, 0);
        assert!(file.snippets[0].updated_at.is_none());
    }

    #[test]
    fn from_json_rejects_unknown_versions_and_garbage() {
        let raw = r#"{"version":2,"exported_at":0,"snippets":[]}"#;
        let err = from_json(raw).expect_err("must fail").to_string();
        assert!(
            err.contains("unsupported export version 2"),
            "unexpected error: {err}"
        );

        assert!(from_json("not json").is_err());
        assert!(from_json(r#"{"version":1}"#).is_err());
    }

    #[test]
    fn export_then_import_roundtrips_through_json() {
        let source = Db::open_in_memory().unwrap();
        source
            .add(
                "Pull image",
                "docker pull ghcr.io/org/app:latest",
                &["Docker".into()],
            )
            .unwrap();
        source.add("Branches", "git branch -r", &[]).unwrap();
        let id = source.find(Some("branches"), None, 1).unwrap()[0].id;
        source.increment_use(id).unwrap();

        let json = to_json(&export(&source).unwrap()).unwrap();
        let file = from_json(&json).unwrap();
        assert_eq!(file.version, EXPORT_VERSION);
        assert_eq!(file.snippets.len(), 2);

        let target = Db::open_in_memory().unwrap();
        let report = import(&target, &file).unwrap();
        assert_eq!(
            report,
            ImportReport {
                imported: 2,
                skipped_existing: 0,
                skipped_invalid: 0
            }
        );
        let branches = target.find(Some("branches"), None, 1).unwrap().remove(0);
        assert_eq!(branches.title, "Branches");
        assert_eq!(branches.use_count, 1);
        assert_eq!(branches.tags, Vec::<String>::new());
        let pull = target.find(Some("ghcr"), None, 1).unwrap().remove(0);
        assert_eq!(pull.tags, vec!["docker"]);

        // Importing the same file again is a no-op.
        let again = import(&target, &file).unwrap();
        assert_eq!(again.imported, 0);
        assert_eq!(again.skipped_existing, 2);
        assert_eq!(target.count().unwrap(), 2);
    }
}
