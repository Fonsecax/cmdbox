use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use assert_cmd::cargo::cargo_bin_cmd;
use serde_json::Value;
use tempfile::TempDir;

/// An isolated cmdbox environment: private database, config and HOME.
struct Sandbox {
    dir: TempDir,
}

impl Sandbox {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().expect("tempdir"),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn db_path(&self) -> PathBuf {
        self.path("data").join("cmdbox.db")
    }

    /// A cmdbox command wired to this sandbox.
    fn cmd(&self) -> assert_cmd::Command {
        let mut cmd = cargo_bin_cmd!("cmdbox");
        cmd.env("CMDBOX_DB", self.db_path())
            .env("CMDBOX_CONFIG", self.path("config.toml"))
            .env("HISTFILE", self.path("no-such-history-file"))
            .env("SHELL", "/bin/sh")
            .current_dir(self.dir.path());
        cmd
    }

    fn run_output(&self, args: &[&str]) -> Output {
        self.cmd().args(args).output().expect("run cmdbox")
    }

    fn stdout(&self, args: &[&str]) -> String {
        let out = self.run_output(args);
        assert!(
            out.status.success(),
            "cmdbox {args:?} failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf-8 stdout")
    }

    /// `add` and return the new id parsed from `Added #N: ...`.
    fn add(&self, title: &str, cmd: &str, tags: &[&str]) -> i64 {
        let mut args = vec!["add", title, cmd];
        for tag in tags {
            args.push("-t");
            args.push(tag);
        }
        let stdout = self.stdout(&args);
        stdout
            .trim()
            .strip_prefix("Added #")
            .and_then(|rest| rest.split(':').next())
            .and_then(|id| id.parse().ok())
            .unwrap_or_else(|| panic!("unexpected add output: {stdout:?}"))
    }

    /// Run `find --json` with extra arguments (tags/options before `--`, query terms after it).
    fn find(&self, args: &[&str]) -> Vec<Value> {
        let mut full = vec!["find", "--json"];
        full.extend_from_slice(args);
        let stdout = self.stdout(&full);
        serde_json::from_str(&stdout)
            .unwrap_or_else(|err| panic!("invalid JSON ({err}): {stdout:?}"))
    }
}

fn file_arg(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn add_then_find_json_returns_the_snippet() {
    let sandbox = Sandbox::new();
    let id = sandbox.add(
        "Pull image from GHCR",
        "docker pull ghcr.io/org/app:latest",
        &["Docker", "ghcr", "docker"],
    );

    let hits = sandbox.find(&["ghcr"]);
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    assert_eq!(hit["id"], id);
    assert_eq!(hit["title"], "Pull image from GHCR");
    assert_eq!(hit["cmd"], "docker pull ghcr.io/org/app:latest");
    assert_eq!(hit["tags"], serde_json::json!(["docker", "ghcr"]));
    assert_eq!(hit["use_count"], 0);
    assert!(hit["updated_at"].as_i64().unwrap() > 0);

    // Prefix search and accent-insensitive search both hit.
    assert_eq!(sandbox.find(&["ghc"]).len(), 1);
    assert_eq!(sandbox.find(&["pull", "ghcr"]).len(), 1);
}

#[test]
fn find_without_matches_is_an_empty_json_array_with_exit_zero() {
    let sandbox = Sandbox::new();
    sandbox.add("List branches", "git branch -a", &["git"]);
    assert_eq!(sandbox.find(&["zzzz"]), Vec::<Value>::new());
    assert_eq!(sandbox.find(&["--tag", "nope"]), Vec::<Value>::new());
}

#[test]
fn find_survives_punctuation_quotes_and_operators() {
    let sandbox = Sandbox::new();
    sandbox.add(
        "Force pull",
        "docker pull ghcr.io/org/app:latest --force",
        &["docker"],
    );

    for query in [
        "ghcr.io",
        "--force",
        "\"quoted\"",
        "AND",
        "OR NOT",
        "a:b",
        "(x)",
        "foo-bar*",
        "; DROP TABLE snippets",
    ] {
        let _ = sandbox.find(&["--", query]);
    }

    let hits = sandbox.find(&["--", "ghcr.io --force"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "Force pull");
}

#[test]
fn find_filters_by_exact_tag() {
    let sandbox = Sandbox::new();
    sandbox.add("Pull image", "docker pull app", &["docker"]);
    sandbox.add("List branches", "git branch -a", &["git"]);

    let git = sandbox.find(&["--tag", "GIT"]);
    assert_eq!(git.len(), 1);
    assert_eq!(git[0]["title"], "List branches");

    let narrowed = sandbox.find(&["--tag", "git", "--", "pull"]);
    assert!(narrowed.is_empty());

    let limited = sandbox.find(&["--limit", "1"]);
    assert_eq!(limited.len(), 1);
}

#[test]
fn find_cmd_only_prints_one_command_per_line() {
    let sandbox = Sandbox::new();
    sandbox.add(
        "Pull image",
        "docker pull ghcr.io/org/app:latest",
        &["docker"],
    );
    sandbox.add("List branches", "git branch -a", &["git"]);

    let stdout = sandbox.stdout(&["find", "--cmd-only", "ghcr"]);
    assert_eq!(stdout, "docker pull ghcr.io/org/app:latest\n");

    let all = sandbox.stdout(&["find", "--cmd-only"]);
    let mut lines: Vec<&str> = all.lines().collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        vec!["docker pull ghcr.io/org/app:latest", "git branch -a"]
    );
}

#[test]
fn find_human_output_is_a_table_and_empty_output_is_a_message() {
    let sandbox = Sandbox::new();
    sandbox.add(
        "Pull image from GHCR",
        "docker pull ghcr.io/org/app:latest",
        &[],
    );

    let stdout = sandbox.stdout(&["find", "ghcr"]);
    let line = stdout.lines().next().expect("one line");
    assert!(
        line.starts_with("1  Pull image from GHCR"),
        "unexpected line: {line:?}"
    );
    assert!(line.ends_with("docker pull ghcr.io/org/app:latest"));
    assert_eq!(sandbox.stdout(&["find", "zzzz"]), "No snippets found.\n");
}

#[test]
fn empty_query_lists_most_used_first() {
    let sandbox = Sandbox::new();
    let a = sandbox.add("Alpha", "true", &[]);
    let b = sandbox.add("Beta", "true", &[]);

    sandbox.stdout(&["run", &b.to_string()]);
    sandbox.stdout(&["run", &b.to_string()]);

    let all = sandbox.find(&[]);
    let ids: Vec<i64> = all.iter().map(|s| s["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, vec![b, a]);
    assert_eq!(all[0]["use_count"], 2);
}

#[test]
fn run_by_id_executes_the_command_and_increments_use_count() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Echo marker", "echo cmdbox-ran-by-id", &[]);

    let out = sandbox.run_output(&["run", &id.to_string()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "cmdbox-ran-by-id"
    );

    let hits = sandbox.find(&["echo"]);
    assert_eq!(hits[0]["use_count"], 1);
}

#[test]
fn run_propagates_a_nonzero_exit_code_from_the_command() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Fail", "exit 3", &[]);
    let out = sandbox.run_output(&["run", &id.to_string()]);
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn run_by_unique_query_executes_the_snippet() {
    let sandbox = Sandbox::new();
    sandbox.add("Echo marker", "echo cmdbox-ran-by-query", &["marker"]);
    sandbox.add("List branches", "git branch -a", &["git"]);

    let out = sandbox.run_output(&["run", "cmdbox ran by query"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "cmdbox-ran-by-query"
    );
}

#[test]
fn run_with_an_ambiguous_query_exits_2_and_lists_candidates() {
    let sandbox = Sandbox::new();
    let one = sandbox.add("Deploy staging", "echo deploy-staging", &["deployzz"]);
    let two = sandbox.add("Deploy production", "echo deploy-production", &["deployzz"]);

    let out = sandbox.run_output(&["run", "deployzz"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("matches 2 snippets"), "stderr: {stderr}");
    assert!(stderr.contains(&format!("{one}")));
    assert!(stderr.contains("Deploy staging"), "stderr: {stderr}");
    assert!(stderr.contains(&format!("{two}")));
    assert!(stderr.contains("Deploy production"), "stderr: {stderr}");
    // Nothing was executed, so nothing was counted.
    assert!(
        sandbox
            .find(&["deploy"])
            .iter()
            .all(|s| s["use_count"] == 0)
    );
}

#[test]
fn run_with_an_unknown_query_or_id_exits_1() {
    let sandbox = Sandbox::new();
    sandbox.add("List branches", "git branch -a", &[]);

    let out = sandbox.run_output(&["run", "nothingzz"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no snippet matches"));

    let out = sandbox.run_output(&["run", "424242"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no snippet with id 424242"));
}

#[test]
fn add_rejects_an_empty_command() {
    let sandbox = Sandbox::new();
    let out = sandbox.run_output(&["add", "Title", "   "]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("command cannot be empty"));
}

#[test]
fn export_to_file_then_import_into_a_fresh_database_roundtrips() {
    let source = Sandbox::new();
    source.add(
        "Pull image",
        "docker pull ghcr.io/org/app:latest",
        &["Docker"],
    );
    let branches = source.add("List remote branches", "echo listing-branches", &["git"]);
    source.stdout(&["run", &branches.to_string()]);

    let backup = source.path("backup.json");
    let out = source.run_output(&["export", "-o", &file_arg(&backup)]);
    assert!(out.status.success());
    assert!(out.stdout.is_empty(), "file export must keep stdout clean");

    let raw = fs::read_to_string(&backup).unwrap();
    let exported: Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(exported["version"], 1);
    assert!(exported["exported_at"].as_i64().unwrap() > 0);
    let snippets = exported["snippets"].as_array().unwrap();
    assert_eq!(snippets.len(), 2);
    assert_eq!(snippets[0]["title"], "Pull image");
    assert_eq!(snippets[0]["tags"], serde_json::json!(["docker"]));
    assert!(snippets[0].get("id").is_none(), "ids are not exported");

    let target = Sandbox::new();
    let out = target.run_output(&["import", "json", &file_arg(&backup)]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Imported 2 snippets"));

    let imported = target.find(&["ghcr"]);
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0]["title"], "Pull image");
    assert_eq!(imported[0]["tags"], serde_json::json!(["docker"]));
    let imported_branches = target.find(&["branches"]);
    assert_eq!(imported_branches[0]["use_count"], 1);

    // Importing the same file again skips everything.
    let out = target.run_output(&["import", "json", &file_arg(&backup)]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Imported 0 snippets"), "stdout: {stdout}");
    assert!(stdout.contains("2 already existed"), "stdout: {stdout}");
    assert_eq!(target.find(&[]).len(), 2);
}

#[test]
fn export_to_stdout_is_valid_json() {
    let sandbox = Sandbox::new();
    sandbox.add("Pull image", "docker pull app", &[]);
    let stdout = sandbox.stdout(&["export"]);
    let value: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(value["snippets"].as_array().unwrap().len(), 1);
    assert_eq!(value["snippets"][0]["tags"], serde_json::json!([]));
    assert!(value["snippets"][0]["updated_at"].as_i64().unwrap() > 0);
}

#[test]
fn import_json_rejects_unknown_versions_and_bad_files() {
    let sandbox = Sandbox::new();
    let future = sandbox.path("future.json");
    fs::write(
        &future,
        r#"{"version": 99, "exported_at": 0, "snippets": []}"#,
    )
    .unwrap();
    let out = sandbox.run_output(&["import", "json", &file_arg(&future)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unsupported export version 99"));

    let garbage = sandbox.path("garbage.json");
    fs::write(&garbage, "not json at all").unwrap();
    let out = sandbox.run_output(&["import", "json", &file_arg(&garbage)]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid export JSON"));

    let out = sandbox.run_output(&["import", "json", &file_arg(&sandbox.path("missing.json"))]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn import_json_accepts_hand_written_files_with_defaults() {
    let sandbox = Sandbox::new();
    let file = sandbox.path("hand.json");
    fs::write(
        &file,
        r#"{
            "version": 1,
            "exported_at": 0,
            "snippets": [
                {"title": "Hand written", "cmd": "echo hand-written"},
                {"title": "Invalid", "cmd": "  "}
            ]
        }"#,
    )
    .unwrap();
    let out = sandbox.run_output(&["import", "json", &file_arg(&file)]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Imported 1 snippets"), "stdout: {stdout}");
    assert!(stdout.contains("1 invalid"), "stdout: {stdout}");

    let hits = sandbox.find(&["hand"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["tags"], serde_json::json!([]));
    assert_eq!(hits[0]["use_count"], 0);
}

const HISTORY_FIXTURE: &str = "\
#1700000000
git status
ls
cd /tmp
git status
docker pull ghcr.io/org/app:latest
#+1700000001
pwd
git status
echo \"hello world\"
docker pull ghcr.io/org/app:latest
";

#[test]
fn import_history_filters_noise_dedupes_and_skips_existing_commands() {
    let sandbox = Sandbox::new();
    let history = sandbox.path("bash_history");
    fs::write(&history, HISTORY_FIXTURE).unwrap();

    let out = sandbox.run_output(&["import", "history", "--file", &file_arg(&history)]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Imported 3 snippets"), "stdout: {stdout}");
    // 3 noise lines (ls, cd /tmp, pwd), 3 duplicate lines, 2 markers (#ts and #+ts)
    assert!(stdout.contains("3 noise"), "stdout: {stdout}");
    assert!(stdout.contains("3 duplicates"), "stdout: {stdout}");
    assert!(stdout.contains("2 markers"), "stdout: {stdout}");

    let imported = sandbox.find(&["--tag", "history"]);
    assert_eq!(imported.len(), 3);
    let ghcr = sandbox.find(&["ghcr"]);
    assert_eq!(ghcr.len(), 1);
    assert_eq!(ghcr[0]["cmd"], "docker pull ghcr.io/org/app:latest");
    assert_eq!(ghcr[0]["title"], "docker pull ghcr.io/org/app:latest");
    assert_eq!(ghcr[0]["tags"], serde_json::json!(["history"]));
    assert!(
        sandbox
            .find(&["git"])
            .iter()
            .any(|s| s["cmd"] == "git status")
    );
    assert!(
        sandbox.find(&["zzzz"]).is_empty(),
        "noise must not be imported"
    );

    // A second import skips everything already stored.
    let out = sandbox.run_output(&["import", "history", "--file", &file_arg(&history)]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Imported 0 snippets"), "stdout: {stdout}");
    assert!(stdout.contains("3 already in database"), "stdout: {stdout}");
    assert_eq!(sandbox.find(&["--tag", "history"]).len(), 3);
}

#[test]
fn import_history_all_keeps_trivial_commands() {
    let sandbox = Sandbox::new();
    let history = sandbox.path("bash_history");
    fs::write(&history, HISTORY_FIXTURE).unwrap();

    let out = sandbox.run_output(&["import", "history", "--file", &file_arg(&history), "--all"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Imported 6 snippets"));
    assert!(
        sandbox
            .find(&["--tag", "history"])
            .iter()
            .any(|s| s["cmd"] == "ls")
    );
}

#[test]
fn import_history_dry_run_does_not_touch_the_database() {
    let sandbox = Sandbox::new();
    let history = sandbox.path("bash_history");
    fs::write(&history, HISTORY_FIXTURE).unwrap();

    let out = sandbox.run_output(&[
        "import",
        "history",
        "--file",
        &file_arg(&history),
        "--dry-run",
    ]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Would import 3 snippets"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("docker pull ghcr.io/org/app:latest"),
        "stdout: {stdout}"
    );
    assert!(
        !sandbox.db_path().exists(),
        "dry run must not create the database"
    );
}

#[test]
fn import_history_uses_histfile_when_no_file_is_given() {
    let sandbox = Sandbox::new();
    let histfile = sandbox.path("custom_history");
    fs::write(&histfile, "cargo clippy --all-targets\ngit status\n").unwrap();

    let out = sandbox
        .cmd()
        .env("HISTFILE", &histfile)
        .args(["import", "history"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Imported 2 snippets"));
    assert_eq!(sandbox.find(&["clippy"]).len(), 1);
}

#[test]
fn import_history_reports_a_missing_file() {
    let sandbox = Sandbox::new();
    let out = sandbox.run_output(&[
        "import",
        "history",
        "--file",
        &file_arg(&sandbox.path("nope")),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("failed to read history file"));
}

#[test]
fn shell_can_be_configured_through_the_config_file() {
    let sandbox = Sandbox::new();
    let config = sandbox.path("config.toml");
    fs::write(&config, "shell = \"/bin/sh\"\n").unwrap();
    let id = sandbox.add("Echo", "echo configured-shell", &[]);
    let out = sandbox.run_output(&["run", &id.to_string()]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "configured-shell"
    );
}

#[test]
fn invalid_config_is_reported() {
    let sandbox = Sandbox::new();
    fs::write(sandbox.path("config.toml"), "shell = [broken\n").unwrap();
    let out = sandbox.run_output(&["find", "anything"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid config file"));
}

#[test]
fn database_location_can_be_set_in_the_config_file() {
    let sandbox = Sandbox::new();
    let custom_db = sandbox.path("custom").join("elsewhere.db");
    fs::write(
        sandbox.path("config.toml"),
        format!("db_path = \"{}\"\n", custom_db.display()),
    )
    .unwrap();

    let out = sandbox
        .cmd()
        .env_remove("CMDBOX_DB")
        .args(["add", "Custom db", "echo custom-db"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(custom_db.exists(), "config db_path must be used");
    assert!(!sandbox.db_path().exists());
}

#[test]
fn edit_flags_update_fields_and_refresh_search() {
    let sandbox = Sandbox::new();
    let id = sandbox.add(
        "Pull image",
        "docker pull ghcr.io/org/app:latest",
        &["docker", "ghcr"],
    );

    let stdout = sandbox.stdout(&[
        "edit",
        &id.to_string(),
        "--title",
        "Pull image from GHCR",
        "--untag",
        "GHCR",
        "--tag",
        "Registry",
    ]);
    assert!(
        stdout.contains(&format!("Updated #{id}: Pull image from GHCR")),
        "stdout: {stdout}"
    );

    let hits = sandbox.find(&["registry"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "Pull image from GHCR");
    assert_eq!(hits[0]["cmd"], "docker pull ghcr.io/org/app:latest");
    assert_eq!(hits[0]["tags"], serde_json::json!(["docker", "registry"]));
    assert!(sandbox.find(&["--tag", "ghcr"]).is_empty());

    // Replacing title and command removes the old text from the index.
    let stdout = sandbox.stdout(&[
        "edit",
        &id.to_string(),
        "--title",
        "Replaced title",
        "--cmd",
        "echo replaced",
    ]);
    assert!(
        stdout.contains(&format!("Updated #{id}: Replaced title")),
        "stdout: {stdout}"
    );
    assert!(
        sandbox.find(&["ghcr"]).is_empty(),
        "old title/command must be unsearchable"
    );
    assert_eq!(
        sandbox.find(&["--tag", "docker"]).len(),
        1,
        "tags are kept when not mentioned"
    );
    let hits = sandbox.find(&["replaced"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "Replaced title");
    assert_eq!(hits[0]["cmd"], "echo replaced");

    // Editing without changing anything is reported and keeps the row as is.
    let stdout = sandbox.stdout(&["edit", &id.to_string(), "--title", "Replaced title"]);
    assert!(stdout.contains("No changes"), "stdout: {stdout}");
}

#[test]
fn edit_flags_validate_input_and_report_missing_ids() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Keep", "echo keep", &[]);

    let out = sandbox.run_output(&["edit", &id.to_string(), "--title", "   "]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("title cannot be empty"));

    let out = sandbox.run_output(&["edit", &id.to_string(), "--cmd", "  "]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("command cannot be empty"));

    let out = sandbox.run_output(&["edit", "999", "--title", "X"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no snippet with id 999"));

    // Failed edits leave the snippet untouched.
    let hits = sandbox.find(&["keep"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "Keep");
    assert_eq!(hits[0]["cmd"], "echo keep");
}

#[cfg(unix)]
fn fake_editor(sandbox: &Sandbox, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = sandbox.path("fake-editor.sh");
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn edit_without_flags_opens_the_editor_and_saves_multiline_changes() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Old title", "echo old", &["old"]);
    let seen = sandbox.path("seen.toml");
    let editor = fake_editor(
        &sandbox,
        &format!(
            "cp \"$1\" \"{}\"\nprintf 'title = \"New title\"\\ncmd = \"\"\"\\necho new\\necho second line\\n\"\"\"\\ntags = [\"New\", \"#new\"]\\n' > \"$1\"",
            seen.display()
        ),
    );

    let out = sandbox
        .cmd()
        .env("EDITOR", &editor)
        .env_remove("VISUAL")
        .args(["edit", &id.to_string()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(&format!("Updated #{id}: New title")),
        "stdout: {stdout}"
    );

    // The editor received a TOML template seeded with the current snippet.
    let seed = fs::read_to_string(&seen).unwrap();
    assert!(
        seed.contains("# Edit the snippet"),
        "header comment:\n{seed}"
    );
    assert!(
        seed.contains("title = \"Old title\""),
        "seed title:\n{seed}"
    );
    assert!(seed.contains("cmd = \"echo old\""), "seed cmd:\n{seed}");
    assert!(seed.contains("\"old\""), "seed tags:\n{seed}");

    let hits = sandbox.find(&["second"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "New title");
    assert_eq!(hits[0]["cmd"], "echo new\necho second line");
    assert_eq!(hits[0]["tags"], serde_json::json!(["new"]));
    assert!(
        sandbox.find(&["echo", "old"]).is_empty(),
        "old command left the index"
    );
}

#[cfg(unix)]
#[test]
fn edit_left_unchanged_or_invalid_keeps_the_snippet() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Old title", "echo old", &["old"]);

    // Editor that changes nothing.
    let noop = fake_editor(&sandbox, "true");
    let out = sandbox
        .cmd()
        .env("EDITOR", &noop)
        .env_remove("VISUAL")
        .args(["edit", &id.to_string()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("No changes"));

    // Editor that writes an empty title.
    let bad = fake_editor(
        &sandbox,
        "printf 'title = \"\"\\ncmd = \"echo x\"\\n' > \"$1\"",
    );
    let out = sandbox
        .cmd()
        .env("EDITOR", &bad)
        .env_remove("VISUAL")
        .args(["edit", &id.to_string()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("title cannot be empty"));

    // Editor that fails.
    let failing = fake_editor(&sandbox, "exit 3");
    let out = sandbox
        .cmd()
        .env("EDITOR", &failing)
        .env_remove("VISUAL")
        .args(["edit", &id.to_string()])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("left unchanged"));

    let hits = sandbox.find(&["old"]);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["title"], "Old title");
    assert_eq!(hits[0]["cmd"], "echo old");
}

#[test]
fn rm_requires_yes_without_a_terminal_and_deletes_with_it() {
    let sandbox = Sandbox::new();
    let keep = sandbox.add("Keep me", "echo keep", &[]);
    let doomed = sandbox.add("Remove me", "echo remove", &[]);

    let out = sandbox.run_output(&["rm", &doomed.to_string()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("without --yes"));
    assert_eq!(
        sandbox.find(&[]).len(),
        2,
        "nothing is removed without confirmation"
    );

    let stdout = sandbox.stdout(&["rm", &doomed.to_string(), "--yes"]);
    assert!(
        stdout.contains(&format!("Removed #{doomed}: Remove me")),
        "stdout: {stdout}"
    );
    let remaining = sandbox.find(&[]);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0]["id"], keep);
    assert!(
        sandbox.find(&["remove"]).is_empty(),
        "deleted snippet left the index"
    );

    // Repeating the deletion is an error, and the `remove` alias works.
    let out = sandbox.run_output(&["remove", &doomed.to_string(), "--yes"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains(&format!("no snippet with id {doomed}")));
}

#[test]
fn copy_resolves_like_run_and_always_prints_the_command() {
    let sandbox = Sandbox::new();
    let id = sandbox.add("Echo marker", "echo cmdbox-copy-me", &[]);
    sandbox.add("List branches", "git branch -a", &[]);

    // Without any display variables the X11/Wayland clipboard is out of reach on
    // Linux, while macOS may still reach the pasteboard without a GUI session.
    let out = sandbox
        .cmd()
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .args(["copy", &id.to_string()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "echo cmdbox-copy-me\n"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    if cfg!(target_os = "linux") {
        assert!(stderr.contains("clipboard unavailable"), "stderr: {stderr}");
    } else {
        assert!(
            stderr.is_empty() || stderr.contains("clipboard unavailable"),
            "unexpected stderr: {stderr}"
        );
    }

    // By a query that matches exactly one snippet.
    let out = sandbox
        .cmd()
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .args(["copy", "copy", "me"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "echo cmdbox-copy-me\n"
    );

    // Copying is not running.
    assert_eq!(sandbox.find(&["copy"])[0]["use_count"], 0);

    // Unknown and ambiguous targets fail like `run`, printing nothing to stdout.
    let out = sandbox.run_output(&["copy", "zzzz"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no snippet matches"));
    assert!(out.stdout.is_empty());

    sandbox.add("Echo other", "echo copy-other", &["sharedzz"]);
    sandbox.add("Echo another", "echo copy-another", &["sharedzz"]);
    let out = sandbox.run_output(&["copy", "sharedzz"]);
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("matches 2 snippets"), "stderr: {stderr}");
    assert!(
        out.stdout.is_empty(),
        "nothing is printed when the target is ambiguous"
    );
}
