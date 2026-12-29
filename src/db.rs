use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::model::{Snippet, normalize_tags, now_epoch, tags_from_db, tags_to_db};
use crate::query::to_fts_query;

const MIGRATIONS: &[&str] = &[MIGRATION_1];

const MIGRATION_1: &str = r#"
CREATE TABLE snippets (
    id         INTEGER PRIMARY KEY,
    title      TEXT    NOT NULL,
    cmd        TEXT    NOT NULL,
    tags       TEXT    NOT NULL DEFAULT '',
    use_count  INTEGER NOT NULL DEFAULT 0,
    updated_at INTEGER NOT NULL
);

CREATE INDEX idx_snippets_cmd ON snippets (cmd);

-- External-content FTS5 index kept in sync by the triggers below.
-- `remove_diacritics 2` lets "configuracao" match "configuração".
CREATE VIRTUAL TABLE snippets_fts USING fts5 (
    title, cmd, tags,
    content = 'snippets',
    content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TRIGGER snippets_ai AFTER INSERT ON snippets BEGIN
    INSERT INTO snippets_fts (rowid, title, cmd, tags)
    VALUES (new.id, new.title, new.cmd, new.tags);
END;

CREATE TRIGGER snippets_ad AFTER DELETE ON snippets BEGIN
    INSERT INTO snippets_fts (snippets_fts, rowid, title, cmd, tags)
    VALUES ('delete', old.id, old.title, old.cmd, old.tags);
END;

-- Only content columns: bumping use_count does not need to rebuild the FTS row.
CREATE TRIGGER snippets_au AFTER UPDATE OF title, cmd, tags ON snippets BEGIN
    INSERT INTO snippets_fts (snippets_fts, rowid, title, cmd, tags)
    VALUES ('delete', old.id, old.title, old.cmd, old.tags);
    INSERT INTO snippets_fts (rowid, title, cmd, tags)
    VALUES (new.id, new.title, new.cmd, new.tags);
END;
"#;

/// A snippet ready to be stored (the id is assigned by SQLite).
#[derive(Debug, Clone)]
pub struct NewSnippet {
    pub title: String,
    pub cmd: String,
    pub tags: Vec<String>,
    pub use_count: i64,
    pub updated_at: i64,
}

/// Outcome of a bulk import.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ImportReport {
    pub imported: usize,
    pub skipped_existing: usize,
    pub skipped_invalid: usize,
}

pub struct Db {
    conn: Connection,
}

impl Db {
    /// Open (creating parent directories and the schema if needed) a database file.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("failed to open database {}", path.display()))?;
        Self::init(conn)
    }

    /// In-memory database, used by tests.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&mut self) -> Result<()> {
        let current: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let current = current.max(0) as usize;
        if current > MIGRATIONS.len() {
            bail!(
                "database schema version {current} is newer than this build of cmdbox supports ({}); please upgrade cmdbox",
                MIGRATIONS.len()
            );
        }
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (index + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Save a new snippet. `title` and `cmd` are trimmed; tags are normalized.
    pub fn add(&self, title: &str, cmd: &str, tags: &[String]) -> Result<Snippet> {
        let title = title.trim();
        let cmd = cmd.trim();
        if title.is_empty() {
            bail!("title cannot be empty");
        }
        if cmd.is_empty() {
            bail!("command cannot be empty");
        }
        let new = NewSnippet {
            title: title.to_string(),
            cmd: cmd.to_string(),
            tags: normalize_tags(tags.iter().cloned()),
            use_count: 0,
            updated_at: now_epoch(),
        };
        let id = self.insert(&new)?;
        self.get(id)?.context("snippet vanished right after insert")
    }

    fn insert(&self, new: &NewSnippet) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO snippets (title, cmd, tags, use_count, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![new.title, new.cmd, tags_to_db(&new.tags), new.use_count, new.updated_at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn get(&self, id: i64) -> Result<Option<Snippet>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, title, cmd, tags, use_count, updated_at FROM snippets WHERE id = ?1",
                [id],
                row_to_snippet,
            )
            .optional()?)
    }

    /// Full-text search ordered by relevance (`bm25`), then by usage.
    ///
    /// With no searchable terms it lists the most used snippets first. `tag`
    /// is an exact, normalized tag filter.
    pub fn find(
        &self,
        query: Option<&str>,
        tag: Option<&str>,
        limit: usize,
    ) -> Result<Vec<Snippet>> {
        let tag: Option<String> = tag
            .map(|t| normalize_tags([t.trim().to_string()]))
            .and_then(|tags| tags.into_iter().next());
        let tag = tag.as_deref();
        let limit = limit as i64;
        let mut out = Vec::new();

        match query.and_then(to_fts_query) {
            Some(match_expr) => {
                // bm25 weights: title 10, cmd 1, tags 5. Lower (more negative) is better.
                let mut stmt = self.conn.prepare_cached(
                    "SELECT s.id, s.title, s.cmd, s.tags, s.use_count, s.updated_at
                     FROM snippets_fts
                     JOIN snippets s ON s.id = snippets_fts.rowid
                     WHERE snippets_fts MATCH ?1
                       AND (?2 IS NULL OR instr(',' || s.tags || ',', ',' || ?2 || ',') > 0)
                     ORDER BY bm25(snippets_fts, 10.0, 1.0, 5.0), s.use_count DESC, s.updated_at DESC
                     LIMIT ?3",
                )?;
                let rows = stmt.query_map(params![match_expr, tag, limit], row_to_snippet)?;
                for row in rows {
                    out.push(row?);
                }
            }
            None => {
                let mut stmt = self.conn.prepare_cached(
                    "SELECT s.id, s.title, s.cmd, s.tags, s.use_count, s.updated_at
                     FROM snippets s
                     WHERE (?1 IS NULL OR instr(',' || s.tags || ',', ',' || ?1 || ',') > 0)
                     ORDER BY s.use_count DESC, s.updated_at DESC, s.id DESC
                     LIMIT ?2",
                )?;
                let rows = stmt.query_map(params![tag, limit], row_to_snippet)?;
                for row in rows {
                    out.push(row?);
                }
            }
        }
        Ok(out)
    }

    pub fn increment_use(&self, id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE snippets SET use_count = use_count + 1 WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// Replace the editable fields of a snippet and bump `updated_at`.
    ///
    /// `use_count` is preserved and the FTS index is refreshed by the update trigger.
    pub fn update(&self, id: i64, title: &str, cmd: &str, tags: &[String]) -> Result<Snippet> {
        let title = title.trim();
        let cmd = cmd.trim();
        if title.is_empty() {
            bail!("title cannot be empty");
        }
        if cmd.is_empty() {
            bail!("command cannot be empty");
        }
        let changed = self.conn.execute(
            "UPDATE snippets SET title = ?1, cmd = ?2, tags = ?3, updated_at = ?4 WHERE id = ?5",
            params![
                title,
                cmd,
                tags_to_db(&normalize_tags(tags.iter().cloned())),
                now_epoch(),
                id
            ],
        )?;
        if changed == 0 {
            bail!("no snippet with id {id}");
        }
        self.get(id)?.context("snippet vanished right after update")
    }

    /// Delete a snippet. Returns `false` when the id does not exist.
    pub fn delete(&self, id: i64) -> Result<bool> {
        Ok(self
            .conn
            .execute("DELETE FROM snippets WHERE id = ?1", [id])?
            > 0)
    }

    /// Every snippet, oldest first (used by `export`).
    pub fn all(&self) -> Result<Vec<Snippet>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, cmd, tags, use_count, updated_at FROM snippets ORDER BY id",
        )?;
        let rows = stmt.query_map([], row_to_snippet)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM snippets", [], |row| row.get(0))?)
    }

    /// Insert snippets in one transaction, skipping invalid items and any whose
    /// command already exists in the database or earlier in the same batch.
    pub fn import(&self, items: &[NewSnippet]) -> Result<ImportReport> {
        let tx = self.conn.unchecked_transaction()?;
        let mut report = ImportReport::default();
        for item in items {
            let title = item.title.trim();
            let cmd = item.cmd.trim();
            if title.is_empty() || cmd.is_empty() {
                report.skipped_invalid += 1;
                continue;
            }
            let exists: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM snippets WHERE cmd = ?1)",
                [cmd],
                |row| row.get(0),
            )?;
            if exists {
                report.skipped_existing += 1;
                continue;
            }
            tx.execute(
                "INSERT INTO snippets (title, cmd, tags, use_count, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    title,
                    cmd,
                    tags_to_db(&normalize_tags(item.tags.iter().cloned())),
                    item.use_count.max(0),
                    item.updated_at
                ],
            )?;
            report.imported += 1;
        }
        tx.commit()?;
        Ok(report)
    }
}

fn row_to_snippet(row: &Row<'_>) -> rusqlite::Result<Snippet> {
    let tags: String = row.get(3)?;
    Ok(Snippet {
        id: row.get(0)?,
        title: row.get(1)?,
        cmd: row.get(2)?,
        tags: tags_from_db(&tags),
        use_count: row.get(4)?,
        updated_at: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Db {
        Db::open_in_memory().expect("in-memory database")
    }

    fn add(db: &Db, title: &str, cmd: &str, tags: &[&str]) -> Snippet {
        let tags: Vec<String> = tags.iter().map(|t| t.to_string()).collect();
        db.add(title, cmd, &tags).expect("add snippet")
    }

    fn ids(snippets: &[Snippet]) -> Vec<i64> {
        snippets.iter().map(|s| s.id).collect()
    }

    #[test]
    fn add_trims_and_normalizes() {
        let db = memory();
        let snippet = add(
            &db,
            "  Pull image  ",
            "  docker pull app  ",
            &[" Docker ", "#GHCR", "docker", ""],
        );
        assert_eq!(snippet.title, "Pull image");
        assert_eq!(snippet.cmd, "docker pull app");
        assert_eq!(snippet.tags, vec!["docker", "ghcr"]);
        assert_eq!(snippet.use_count, 0);
        assert!(snippet.updated_at > 0);
        assert_eq!(db.get(snippet.id).unwrap(), Some(snippet));
    }

    #[test]
    fn add_rejects_empty_title_or_command() {
        let db = memory();
        assert!(db.add("   ", "echo hi", &[]).is_err());
        assert!(db.add("Title", "   ", &[]).is_err());
        assert_eq!(db.count().unwrap(), 0);
    }

    #[test]
    fn finds_by_title_command_and_tag_with_prefixes() {
        let db = memory();
        let pull = add(
            &db,
            "Pull image from GHCR",
            "docker pull ghcr.io/org/app:latest",
            &["docker", "ghcr"],
        );
        let branches = add(&db, "List remote branches", "git branch -r", &["git"]);

        assert_eq!(
            ids(&db.find(Some("ghcr"), None, 10).unwrap()),
            vec![pull.id]
        );
        assert_eq!(
            ids(&db.find(Some("pull"), None, 10).unwrap()),
            vec![pull.id]
        );
        assert_eq!(ids(&db.find(Some("ghc"), None, 10).unwrap()), vec![pull.id]);
        assert_eq!(
            ids(&db.find(Some("dock"), None, 10).unwrap()),
            vec![pull.id]
        );
        assert_eq!(
            ids(&db.find(Some("branch"), None, 10).unwrap()),
            vec![branches.id]
        );
        assert!(db.find(Some("zzzz"), None, 10).unwrap().is_empty());
    }

    #[test]
    fn accented_text_matches_with_and_without_accents() {
        let db = memory();
        let snippet = add(&db, "Configuração de rede", "ip addr show", &[]);
        for query in [
            "configuracao",
            "configuração",
            "configuracao de",
            "CONFIGURAÇÃO",
        ] {
            assert_eq!(
                ids(&db.find(Some(query), None, 10).unwrap()),
                vec![snippet.id],
                "query {query:?}"
            );
        }
    }

    #[test]
    fn punctuation_and_operators_do_not_break_the_query() {
        let db = memory();
        let snippet = add(
            &db,
            "Force pull",
            "docker pull ghcr.io/org/app:latest --force",
            &["docker"],
        );
        for query in [
            "ghcr.io",
            "ghcr.io --force",
            "\"quoted\"",
            "AND",
            "OR NOT",
            "a:b",
            "(x)",
            "foo-bar*",
            "^start",
            "NEAR/2",
            "'; DROP TABLE snippets; --",
        ] {
            db.find(Some(query), None, 10)
                .unwrap_or_else(|err| panic!("query {query:?} failed: {err}"));
        }
        assert_eq!(
            ids(&db.find(Some("ghcr.io --force"), None, 10).unwrap()),
            vec![snippet.id]
        );
        assert_eq!(db.count().unwrap(), 1);
    }

    #[test]
    fn fts_stays_in_sync_on_update_and_delete() {
        let db = memory();
        let snippet = add(&db, "List branches", "git branch -a", &["git"]);
        assert_eq!(db.find(Some("branches"), None, 10).unwrap().len(), 1);

        db.conn
            .execute(
                "UPDATE snippets SET title = 'Show remotes', cmd = 'git remote -v' WHERE id = ?1",
                [snippet.id],
            )
            .unwrap();
        assert!(db.find(Some("branches"), None, 10).unwrap().is_empty());
        assert_eq!(
            ids(&db.find(Some("remotes"), None, 10).unwrap()),
            vec![snippet.id]
        );

        db.conn
            .execute("DELETE FROM snippets WHERE id = ?1", [snippet.id])
            .unwrap();
        assert!(db.find(Some("remotes"), None, 10).unwrap().is_empty());
        assert_eq!(db.count().unwrap(), 0);
    }

    #[test]
    fn incrementing_use_count_keeps_the_index_consistent() {
        let db = memory();
        let snippet = add(&db, "List branches", "git branch -a", &[]);
        db.increment_use(snippet.id).unwrap();
        let hits = db.find(Some("branches"), None, 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].use_count, 1);

        // A combined content + counter update must still refresh the FTS row.
        db.conn
            .execute(
                "UPDATE snippets SET use_count = 5, title = 'Show remotes' WHERE id = ?1",
                [snippet.id],
            )
            .unwrap();
        assert!(db.find(Some("branches"), None, 10).unwrap().is_empty());
        assert_eq!(db.find(Some("remotes"), None, 10).unwrap().len(), 1);
        assert_eq!(db.get(snippet.id).unwrap().unwrap().use_count, 5);
    }

    #[test]
    fn bm25_ranks_title_above_tag_above_command() {
        let db = memory();
        // Filler docs keep the term's document frequency low; SQLite clamps
        // non-positive IDFs to a tiny value, which would flatten the scores.
        for i in 0..12 {
            add(
                &db,
                &format!("Filler {i}"),
                "echo nothing to see here",
                &["misc"],
            );
        }
        let cmd_hit = add(
            &db,
            "Alpha",
            "deploy --to production --with-a-very-long-command-line --and-more-words",
            &[],
        );
        let tag_hit = add(&db, "Zeta", "echo nothing else", &["deploy"]);
        let title_hit = add(&db, "Deploy notes", "echo nothing", &[]);

        assert_eq!(
            ids(&db.find(Some("deploy"), None, 10).unwrap()),
            vec![title_hit.id, tag_hit.id, cmd_hit.id]
        );
    }

    #[test]
    fn equal_relevance_breaks_ties_by_use_count() {
        let db = memory();
        let first = add(
            &db,
            "Docker compose up",
            "docker compose up -d",
            &["docker"],
        );
        let second = add(
            &db,
            "Docker compose up",
            "docker compose up -d",
            &["docker"],
        );
        db.increment_use(second.id).unwrap();
        assert_eq!(
            ids(&db.find(Some("compose"), None, 10).unwrap()),
            vec![second.id, first.id]
        );
    }

    #[test]
    fn empty_query_lists_most_used_first() {
        let db = memory();
        let a = add(&db, "A", "echo a", &[]);
        let b = add(&db, "B", "echo b", &[]);
        let c = add(&db, "C", "echo c", &[]);
        db.increment_use(a.id).unwrap();
        db.increment_use(c.id).unwrap();
        db.increment_use(c.id).unwrap();

        let expected = vec![c.id, a.id, b.id];
        assert_eq!(ids(&db.find(Some(""), None, 10).unwrap()), expected);
        assert_eq!(ids(&db.find(Some("  --  "), None, 10).unwrap()), expected);
        assert_eq!(ids(&db.find(None, None, 10).unwrap()), expected);
    }

    #[test]
    fn tag_filter_is_exact_and_narrows_both_query_modes() {
        let db = memory();
        let docker = add(&db, "Pull image", "docker pull app", &["Docker", "ghcr"]);
        let git = add(&db, "List branches", "git branch -a", &["git"]);

        assert_eq!(
            ids(&db.find(Some(""), Some("docker"), 10).unwrap()),
            vec![docker.id]
        );
        assert_eq!(ids(&db.find(None, Some("GIT"), 10).unwrap()), vec![git.id]);
        assert!(db.find(Some("pull"), Some("git"), 10).unwrap().is_empty());
        assert!(db.find(Some(""), Some("doc"), 10).unwrap().is_empty());
        assert_eq!(db.find(Some(""), None, 10).unwrap().len(), 2);
    }

    #[test]
    fn find_respects_limit() {
        let db = memory();
        for i in 0..5 {
            add(&db, &format!("Snippet {i}"), &format!("echo {i}"), &[]);
        }
        assert_eq!(db.find(Some("snippet"), None, 2).unwrap().len(), 2);
        assert_eq!(db.find(None, None, 3).unwrap().len(), 3);
        assert!(db.find(None, None, 0).unwrap().is_empty());
    }

    #[test]
    fn import_skips_existing_commands_and_invalid_items() {
        let db = memory();
        add(&db, "Pull", "docker pull app", &[]);
        let now = now_epoch();
        let items = vec![
            NewSnippet {
                title: "Pull again".into(),
                cmd: "docker pull app".into(),
                tags: vec![],
                use_count: 0,
                updated_at: now,
            },
            NewSnippet {
                title: "Branches".into(),
                cmd: "git branch -a".into(),
                tags: vec!["Git".into()],
                use_count: 3,
                updated_at: 123,
            },
            NewSnippet {
                title: "No command".into(),
                cmd: "   ".into(),
                tags: vec![],
                use_count: 0,
                updated_at: now,
            },
            NewSnippet {
                title: "   ".into(),
                cmd: "echo x".into(),
                tags: vec![],
                use_count: 0,
                updated_at: now,
            },
            NewSnippet {
                title: "Branches again".into(),
                cmd: "git branch -a".into(),
                tags: vec![],
                use_count: 0,
                updated_at: now,
            },
        ];

        let report = db.import(&items).unwrap();
        assert_eq!(
            report,
            ImportReport {
                imported: 1,
                skipped_existing: 2,
                skipped_invalid: 2
            }
        );
        let all = db.all().unwrap();
        assert_eq!(all.len(), 2);
        let imported = all.iter().find(|s| s.cmd == "git branch -a").unwrap();
        assert_eq!(imported.title, "Branches");
        assert_eq!(imported.tags, vec!["git"]);
        assert_eq!(imported.use_count, 3);
        assert_eq!(imported.updated_at, 123);
    }

    #[test]
    fn update_replaces_fields_keeps_use_count_and_refreshes_the_index() {
        let db = memory();
        let snippet = add(&db, "List branches", "git branch -a", &["Git"]);
        db.increment_use(snippet.id).unwrap();
        db.increment_use(snippet.id).unwrap();
        db.conn
            .execute(
                "UPDATE snippets SET updated_at = 0 WHERE id = ?1",
                [snippet.id],
            )
            .unwrap();

        let updated = db
            .update(
                snippet.id,
                "  Show remotes  ",
                "  git remote -v  ",
                &[
                    " GIT ".to_string(),
                    "#remote".to_string(),
                    "remote".to_string(),
                ],
            )
            .unwrap();
        assert_eq!(updated.id, snippet.id);
        assert_eq!(updated.title, "Show remotes");
        assert_eq!(updated.cmd, "git remote -v");
        assert_eq!(updated.tags, vec!["git", "remote"]);
        assert_eq!(updated.use_count, 2, "use_count is preserved");
        assert!(updated.updated_at > 0, "updated_at is bumped");
        assert_eq!(db.get(snippet.id).unwrap(), Some(updated));

        // Old content is gone from the index, new content and tags are searchable.
        assert!(db.find(Some("branch"), None, 10).unwrap().is_empty());
        assert_eq!(
            ids(&db.find(Some("remotes"), None, 10).unwrap()),
            vec![snippet.id]
        );
        assert_eq!(
            ids(&db.find(Some("remote"), None, 10).unwrap()),
            vec![snippet.id]
        );
        assert_eq!(db.count().unwrap(), 1);
    }

    #[test]
    fn update_rejects_empty_fields_and_unknown_ids() {
        let db = memory();
        let snippet = add(&db, "Keep me", "echo keep", &[]);
        assert!(db.update(snippet.id, "  ", "echo x", &[]).is_err());
        assert!(db.update(snippet.id, "T", "  ", &[]).is_err());
        let err = db.update(999, "T", "echo x", &[]).unwrap_err().to_string();
        assert!(err.contains("no snippet with id 999"), "{err}");
        assert_eq!(db.get(snippet.id).unwrap().unwrap().title, "Keep me");
    }

    #[test]
    fn delete_removes_from_table_and_index_and_reports_missing_ids() {
        let db = memory();
        let first = add(&db, "List branches", "git branch -a", &["git"]);
        let second = add(&db, "Show status", "git status", &["git"]);

        assert!(db.delete(first.id).unwrap());
        assert!(!db.delete(first.id).unwrap(), "second delete is a no-op");
        assert!(!db.delete(999).unwrap());
        assert_eq!(db.get(first.id).unwrap(), None);
        assert!(db.find(Some("branch"), None, 10).unwrap().is_empty());
        assert_eq!(db.count().unwrap(), 1);

        // The remaining snippet is untouched and still searchable by tag.
        assert_eq!(
            ids(&db.find(Some("git"), None, 10).unwrap()),
            vec![second.id]
        );

        // Ids are not reused after a delete.
        let third = add(&db, "New one", "echo new", &[]);
        assert!(third.id > second.id);
    }

    #[test]
    fn open_creates_parent_dirs_and_migrations_are_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("data").join("cmdbox.db");
        {
            let db = Db::open(&path).unwrap();
            add(&db, "Persisted", "echo persisted", &[]);
            let version: i64 = db
                .conn
                .query_row("PRAGMA user_version", [], |row| row.get(0))
                .unwrap();
            assert_eq!(version, 1);
        }
        let reopened = Db::open(&path).unwrap();
        assert_eq!(reopened.count().unwrap(), 1);
        assert_eq!(reopened.find(Some("persisted"), None, 10).unwrap().len(), 1);
    }

    #[test]
    fn rejects_a_database_from_a_newer_schema() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("future.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", 99i64).unwrap();
        }
        let Err(err) = Db::open(&path) else {
            panic!("opening a database from a newer schema must fail");
        };
        let err = err.to_string();
        assert!(err.contains("newer"), "unexpected error: {err}");
    }
}
