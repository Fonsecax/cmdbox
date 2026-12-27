use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::Deserialize;

pub const APP_NAME: &str = "cmdbox";

/// Optional user configuration, read from `~/.config/cmdbox/config.toml`
/// (or `$CMDBOX_CONFIG`). Every field has a sensible default.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Shell used by `cmdbox run` and the TUI. Defaults to `$SHELL`, then `/bin/sh`.
    pub shell: Option<String>,
    /// Override the database location (a leading `~` is expanded).
    pub db_path: Option<PathBuf>,
}

impl Config {
    /// Load the config file, returning defaults when it does not exist.
    pub fn load() -> Result<Self> {
        Self::load_from(&config_path()?)
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        match fs::read_to_string(path) {
            Ok(raw) => toml::from_str(&raw)
                .with_context(|| format!("invalid config file {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err).with_context(|| format!("failed to read {}", path.display())),
        }
    }
}

fn project_dirs() -> Result<ProjectDirs> {
    ProjectDirs::from("", "", APP_NAME).context("cannot determine the user's home directory")
}

/// Config file path: `$CMDBOX_CONFIG`, else `$XDG_CONFIG_HOME/cmdbox/config.toml`.
pub fn config_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("CMDBOX_CONFIG") {
        return Ok(PathBuf::from(path));
    }
    Ok(project_dirs()?.config_dir().join("config.toml"))
}

/// Default database path: `$XDG_DATA_HOME/cmdbox/cmdbox.db` (`~/.local/share/cmdbox`).
pub fn default_db_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("CMDBOX_DB") {
        return Ok(PathBuf::from(path));
    }
    Ok(project_dirs()?.data_dir().join("cmdbox.db"))
}

/// Database path: `$CMDBOX_DB` > config `db_path` > XDG data dir.
pub fn resolve_db_path(config: &Config) -> Result<PathBuf> {
    if let Some(path) = env::var_os("CMDBOX_DB") {
        return Ok(PathBuf::from(path));
    }
    if let Some(path) = &config.db_path {
        return Ok(expand_tilde(path));
    }
    default_db_path()
}

fn expand_tilde(path: &Path) -> PathBuf {
    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_config_yields_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load_from(&dir.path().join("nope.toml")).unwrap();
        assert!(config.shell.is_none());
        assert!(config.db_path.is_none());
    }

    #[test]
    fn parses_shell_and_db_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "shell = \"/bin/bash\"\ndb_path = \"~/cmdbox.db\"\n").unwrap();
        let config = Config::load_from(&path).unwrap();
        assert_eq!(config.shell.as_deref(), Some("/bin/bash"));
        assert_eq!(config.db_path.as_deref(), Some(Path::new("~/cmdbox.db")));
    }

    #[test]
    fn invalid_toml_is_reported_with_the_file_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "shell = [not valid\n").unwrap();
        let err = Config::load_from(&path).expect_err("must fail").to_string();
        assert!(err.contains("config.toml"), "unexpected error: {err}");
    }

    #[test]
    fn tilde_is_expanded() {
        let expanded = expand_tilde(Path::new("~/data/cmdbox.db"));
        assert!(expanded.is_absolute());
        assert!(expanded.ends_with("data/cmdbox.db"));
        assert_eq!(
            expand_tilde(Path::new("/abs/path.db")),
            Path::new("/abs/path.db")
        );
    }
}
