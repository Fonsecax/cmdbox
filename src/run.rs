use std::env;
use std::process::{Command, ExitStatus};

use anyhow::{Context, Result};

/// Resolve the shell: explicit config > `$SHELL` > platform default.
pub fn resolve_shell(configured: Option<&str>) -> String {
    configured
        .map(str::trim)
        .filter(|shell| !shell.is_empty())
        .map(str::to_string)
        .or_else(|| {
            env::var("SHELL")
                .ok()
                .map(|shell| shell.trim().to_string())
                .filter(|shell| !shell.is_empty())
        })
        .unwrap_or_else(|| {
            if cfg!(windows) {
                "cmd".to_string()
            } else {
                "/bin/sh".to_string()
            }
        })
}

/// Run `cmd` through the user's shell, inheriting stdio, and return its exit code.
///
/// A process killed by a signal is reported as `128 + signal` on Unix.
pub fn run_command(cmd: &str, shell: Option<&str>) -> Result<i32> {
    let shell = resolve_shell(shell);
    let mut command = Command::new(&shell);
    #[cfg(windows)]
    command.arg("/C");
    #[cfg(not(windows))]
    command.arg("-c");
    let status = command
        .arg(cmd)
        .status()
        .with_context(|| format!("failed to start shell `{shell}`"))?;
    Ok(exit_code(status))
}

fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(|signal| 128 + signal).unwrap_or(1)
    }
    #[cfg(not(unix))]
    {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_shell_wins_and_blank_falls_back() {
        assert_eq!(resolve_shell(Some("/bin/bash")), "/bin/bash");
        assert_eq!(resolve_shell(Some("  /usr/bin/zsh  ")), "/usr/bin/zsh");
        assert!(!resolve_shell(Some("   ")).trim().is_empty());
        assert!(!resolve_shell(None).trim().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn returns_the_child_exit_code() {
        assert_eq!(run_command("exit 0", Some("/bin/sh")).unwrap(), 0);
        assert_eq!(run_command("exit 7", Some("/bin/sh")).unwrap(), 7);
    }

    #[cfg(unix)]
    #[test]
    fn missing_shell_is_an_error() {
        let err = run_command("true", Some("/definitely/not/a/shell"))
            .expect_err("must fail")
            .to_string();
        assert!(
            err.contains("failed to start shell"),
            "unexpected error: {err}"
        );
    }
}
