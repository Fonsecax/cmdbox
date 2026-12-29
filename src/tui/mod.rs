pub mod app;
pub mod ui;

use std::io;
use std::time::Duration;

use anyhow::Result;
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event, KeyEventKind};

use crate::db::Db;
use crate::edit::{self, SnippetEdit};
use crate::run;
use app::{Action, App};

/// What the event loop finished with.
enum Outcome {
    Quit,
    /// The user picked `cmd` but the clipboard failed; print it instead.
    Print {
        cmd: String,
        reason: String,
    },
}

/// Run the interactive TUI.
///
/// Returns `Some(cmd)` when a command was chosen but could not be copied, so
/// the caller can print it for manual copying.
pub fn run(db: &Db, shell: Option<&str>) -> Result<Option<String>> {
    let mut terminal = ratatui::init();
    let outcome = event_loop(&mut terminal, db, shell);
    ratatui::restore();

    match outcome? {
        Outcome::Quit => Ok(None),
        Outcome::Print { cmd, reason } => {
            eprintln!("warning: clipboard unavailable ({reason}); printing the command instead");
            Ok(Some(cmd))
        }
    }
}

fn event_loop(terminal: &mut DefaultTerminal, db: &Db, shell: Option<&str>) -> Result<Outcome> {
    let mut app = App::new();
    app.refresh(db)?;

    loop {
        terminal.draw(|frame| ui::render(frame, &app))?;

        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match app.handle_key(key) {
            Action::None => {}
            Action::Refresh => app.refresh(db)?,
            Action::Quit => return Ok(Outcome::Quit),
            Action::Copy(cmd) => {
                let copied = arboard::Clipboard::new()
                    .and_then(|mut clipboard| clipboard.set_text(cmd.as_str()));
                return Ok(match copied {
                    Ok(()) => Outcome::Quit,
                    Err(err) => Outcome::Print {
                        cmd,
                        reason: err.to_string(),
                    },
                });
            }
            Action::Run(id, cmd) => {
                run_in_real_terminal(terminal, db, shell, id, &cmd)?;
                app.refresh(db)?;
            }
            Action::Edit(id) => {
                edit_in_editor(terminal, db, id)?;
                app.refresh(db)?;
            }
            Action::Delete(id) => {
                db.delete(id)?;
                app.refresh(db)?;
            }
        }
    }
}

/// Leave the alternate screen, open the snippet in `$EDITOR`, save the result
/// if it changed, then reopen the TUI.
fn edit_in_editor(terminal: &mut DefaultTerminal, db: &Db, id: i64) -> Result<()> {
    let Some(snippet) = db.get(id)? else {
        return Ok(());
    };
    let before = SnippetEdit::from_snippet(&snippet);
    let template = edit::to_template(&before);

    ratatui::restore();
    let after = edit::open_editor(&template).and_then(|raw| edit::from_template(&raw))?;
    if after != before {
        db.update(id, &after.title, &after.cmd, &after.tags)?;
    }

    *terminal = ratatui::init();
    terminal.clear()?;
    Ok(())
}

/// Leave the alternate screen, run the command, wait for Enter, then reopen the TUI.
fn run_in_real_terminal(
    terminal: &mut DefaultTerminal,
    db: &Db,
    shell: Option<&str>,
    id: i64,
    cmd: &str,
) -> Result<()> {
    ratatui::restore();
    let code = run::run_command(cmd, shell)?;
    db.increment_use(id)?;

    println!("\n[cmdbox] exit code {code} — press Enter to return to cmdbox");
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;

    *terminal = ratatui::init();
    terminal.clear()?;
    Ok(())
}
