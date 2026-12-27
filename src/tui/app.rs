use anyhow::Result;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::db::Db;
use crate::model::Snippet;

/// Upper bound of rows fetched per keystroke; plenty for interactive filtering.
pub const RESULT_LIMIT: usize = 200;

/// What the event loop should do after a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do (unbound key, or no snippet selected).
    None,
    /// The filter changed; results must be reloaded.
    Refresh,
    /// Copy the command to the clipboard and leave.
    Copy(String),
    /// Run the snippet `(id, command)`, then come back to the TUI.
    Run(i64, String),
    Quit,
}

#[derive(Debug, Default)]
pub struct App {
    pub query: String,
    pub results: Vec<Snippet>,
    pub selected: usize,
}

impl App {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reload results for the current filter, keeping the selection in range.
    pub fn refresh(&mut self, db: &Db) -> Result<()> {
        self.results = db.find(Some(&self.query), None, RESULT_LIMIT)?;
        if self.results.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.results.len() {
            self.selected = self.results.len() - 1;
        }
        Ok(())
    }

    pub fn selected_snippet(&self) -> Option<&Snippet> {
        self.results.get(self.selected)
    }

    /// Pure key handling: no terminal or database access here.
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        match key.code {
            KeyCode::Char('c') if ctrl => Action::Quit,
            KeyCode::Char('r') if ctrl => match self.selected_snippet() {
                Some(snippet) => Action::Run(snippet.id, snippet.cmd.clone()),
                None => Action::None,
            },
            KeyCode::Char('p') if ctrl => {
                self.select_previous();
                Action::None
            }
            KeyCode::Char('n') if ctrl => {
                self.select_next();
                Action::None
            }
            KeyCode::Esc => {
                if self.query.is_empty() {
                    Action::Quit
                } else {
                    self.query.clear();
                    self.selected = 0;
                    Action::Refresh
                }
            }
            KeyCode::Enter => match self.selected_snippet() {
                Some(snippet) => Action::Copy(snippet.cmd.clone()),
                None => Action::None,
            },
            KeyCode::Up => {
                self.select_previous();
                Action::None
            }
            KeyCode::Down | KeyCode::Tab => {
                self.select_next();
                Action::None
            }
            KeyCode::Backspace => {
                if self.query.pop().is_some() {
                    self.selected = 0;
                    Action::Refresh
                } else {
                    Action::None
                }
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.query.push(c);
                self.selected = 0;
                Action::Refresh
            }
            _ => Action::None,
        }
    }

    fn select_next(&mut self) {
        if !self.results.is_empty() {
            self.selected = (self.selected + 1) % self.results.len();
        }
    }

    fn select_previous(&mut self) {
        if !self.results.is_empty() {
            self.selected = if self.selected == 0 {
                self.results.len() - 1
            } else {
                self.selected - 1
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn setup() -> (Db, App) {
        let db = Db::open_in_memory().unwrap();
        db.add(
            "Pull image from GHCR",
            "docker pull ghcr.io/org/app:latest",
            &["docker".into(), "ghcr".into()],
        )
        .unwrap();
        db.add("List remote branches", "git branch -r", &["git".into()])
            .unwrap();
        db.add(
            "Run the test suite",
            "cargo test --workspace",
            &["rust".into()],
        )
        .unwrap();
        let mut app = App::new();
        app.refresh(&db).unwrap();
        (db, app)
    }

    fn type_text(app: &mut App, db: &Db, text: &str) {
        for c in text.chars() {
            assert_eq!(app.handle_key(key(KeyCode::Char(c))), Action::Refresh);
            app.refresh(db).unwrap();
        }
    }

    #[test]
    fn refresh_lists_most_used_first_and_clamps_selection() {
        let (db, mut app) = setup();
        assert_eq!(app.results.len(), 3);
        assert_eq!(app.selected, 0);

        app.selected = 99;
        app.refresh(&db).unwrap();
        assert_eq!(app.selected, 2);
    }

    #[test]
    fn typing_filters_incrementally_and_resets_selection() {
        let (db, mut app) = setup();
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.selected, 1);

        type_text(&mut app, &db, "git");
        assert_eq!(app.results.len(), 1);
        assert_eq!(app.results[0].title, "List remote branches");
        assert_eq!(app.selected, 0);

        type_text(&mut app, &db, " br");
        assert_eq!(app.results.len(), 1);
        assert_eq!(
            app.selected_snippet().unwrap().title,
            "List remote branches"
        );

        type_text(&mut app, &db, "zzz");
        assert!(app.results.is_empty());
        assert!(app.selected_snippet().is_none());

        // Backspace removes one character at a time and refreshes.
        for _ in 0..3 {
            assert_eq!(app.handle_key(key(KeyCode::Backspace)), Action::Refresh);
            app.refresh(&db).unwrap();
        }
        assert_eq!(app.query, "git br");
        assert_eq!(app.results.len(), 1);
    }

    #[test]
    fn backspace_on_empty_query_is_a_no_op() {
        let (db, mut app) = setup();
        assert_eq!(app.handle_key(key(KeyCode::Backspace)), Action::None);
        app.refresh(&db).unwrap();
        assert_eq!(app.results.len(), 3);
    }

    #[test]
    fn navigation_wraps_around() {
        let (_db, mut app) = setup();
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.selected, 2);
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.selected, 0);
        app.handle_key(ctrl('n'));
        assert_eq!(app.selected, 1);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.selected, 2);
        app.handle_key(ctrl('p'));
        assert_eq!(app.selected, 1);
    }

    #[test]
    fn enter_copies_the_selected_command() {
        let (db, mut app) = setup();
        type_text(&mut app, &db, "ghcr");
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            Action::Copy("docker pull ghcr.io/org/app:latest".to_string())
        );
    }

    #[test]
    fn enter_without_results_does_nothing() {
        let (db, mut app) = setup();
        type_text(&mut app, &db, "zzzz");
        assert_eq!(app.handle_key(key(KeyCode::Enter)), Action::None);
        assert_eq!(app.handle_key(ctrl('r')), Action::None);
    }

    #[test]
    fn ctrl_r_runs_the_selected_snippet_with_its_id() {
        let (db, mut app) = setup();
        type_text(&mut app, &db, "cargo");
        let expected = app.results[0].id;
        assert_eq!(
            app.handle_key(ctrl('r')),
            Action::Run(expected, "cargo test --workspace".to_string())
        );
    }

    #[test]
    fn esc_clears_the_filter_then_quits() {
        let (db, mut app) = setup();
        type_text(&mut app, &db, "git");
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Refresh);
        app.refresh(&db).unwrap();
        assert!(app.query.is_empty());
        assert_eq!(app.results.len(), 3);
        assert_eq!(app.handle_key(key(KeyCode::Esc)), Action::Quit);
    }

    #[test]
    fn ctrl_c_quits_and_modified_characters_are_ignored() {
        let (_db, mut app) = setup();
        assert_eq!(app.handle_key(ctrl('c')), Action::Quit);
        let before = app.query.clone();
        assert_eq!(
            app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)),
            Action::None
        );
        assert_eq!(app.query, before);
    }
}
