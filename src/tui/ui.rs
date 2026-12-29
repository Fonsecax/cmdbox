use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph, Wrap};

use super::app::App;
use crate::model::{now_epoch, truncate_chars};

const FOOTER: &str =
    " ↑↓ select · Enter copy · Ctrl-R run · Ctrl-E edit · Ctrl-X remove · Esc quit";

pub fn render(frame: &mut Frame, app: &App) {
    let [input_area, body_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(frame.area());

    render_input(frame, app, input_area);

    let [list_area, preview_area] =
        Layout::horizontal([Constraint::Percentage(42), Constraint::Percentage(58)])
            .areas(body_area);

    render_list(frame, app, list_area);
    render_preview(frame, app, preview_area);
    render_footer(frame, app, footer_area);
}

fn render_input(frame: &mut Frame, app: &App, area: Rect) {
    let line = Line::from(vec![
        Span::styled(
            " / ",
            Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
        ),
        Span::raw(app.query.clone()),
    ]);
    frame.render_widget(Paragraph::new(line), area);

    // Put the terminal cursor right after the typed filter.
    let max_x = area.x + area.width.saturating_sub(1);
    let x = (area.x + 3 + app.query.chars().count() as u16).min(max_x);
    frame.set_cursor_position((x, area.y));
}

fn render_list(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::bordered().title(format!(" Snippets ({}) ", app.results.len()));
    if app.results.is_empty() {
        let empty = Paragraph::new("  no matches")
            .style(Style::new().dim())
            .block(block);
        frame.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem> = app
        .results
        .iter()
        .map(|snippet| {
            let title = truncate_chars(&snippet.title.replace('\n', " "), 48);
            ListItem::new(Span::raw(title))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::new().add_modifier(Modifier::REVERSED | Modifier::BOLD));

    let mut state = ListState::default().with_selected(Some(app.selected));
    frame.render_stateful_widget(list, area, &mut state);
}

fn render_preview(frame: &mut Frame, app: &App, area: Rect) {
    let block = Block::bordered().title(" Preview ");

    let Some(snippet) = app.selected_snippet() else {
        let hint = if app.query.is_empty() {
            "No snippets yet. Add one with `cmdbox add`."
        } else {
            "Nothing matches this filter. Backspace to widen it."
        };
        let paragraph = Paragraph::new(hint)
            .style(Style::new().dim())
            .wrap(Wrap { trim: true })
            .block(block);
        frame.render_widget(paragraph, area);
        return;
    };

    let mut lines: Vec<Line> = vec![
        Line::from(Span::styled(
            snippet.title.clone(),
            Style::new().add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        )),
        Line::from(Span::styled(
            snippet.cmd.clone(),
            Style::new().fg(Color::Yellow),
        )),
        Line::raw(""),
    ];

    if snippet.tags.is_empty() {
        lines.push(Line::from(Span::raw("tags: —").dim()));
    } else {
        let tags = snippet
            .tags
            .iter()
            .map(|tag| format!("#{tag}"))
            .collect::<Vec<_>>()
            .join(" ");
        lines.push(Line::from(vec![Span::raw("tags: ").dim(), Span::raw(tags)]));
    }

    lines.push(Line::from(
        Span::raw(format!(
            "used {}× · updated {}",
            snippet.use_count,
            human_age(snippet.updated_at, now_epoch())
        ))
        .dim(),
    ));

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    if let Some(id) = app.pending_delete {
        let title = app
            .selected_snippet()
            .map(|snippet| truncate_chars(&snippet.title.replace('\n', " "), 32))
            .unwrap_or_default();
        let prompt = format!(" Remove #{id} `{title}`?  y confirm · n/Esc cancel");
        let style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
        frame.render_widget(Paragraph::new(Span::styled(prompt, style)), area);
        return;
    }
    frame.render_widget(Paragraph::new(Span::raw(FOOTER).dim()), area);
}

/// Coarse relative age, e.g. `just now`, `5m ago`, `3d ago`, `2mo ago`.
pub fn human_age(timestamp: i64, now: i64) -> String {
    let secs = (now - timestamp).max(0);
    match secs {
        0..60 => "just now".to_string(),
        60..3_600 => format!("{}m ago", secs / 60),
        3_600..86_400 => format!("{}h ago", secs / 3_600),
        86_400..2_592_000 => format!("{}d ago", secs / 86_400),
        2_592_000..31_536_000 => format!("{}mo ago", secs / 2_592_000),
        _ => format!("{}y ago", secs / 31_536_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn render_to_string(app: &App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        let mut out = String::new();
        for y in 0..height {
            for x in 0..width {
                if let Some(cell) = buffer.cell((x, y)) {
                    out.push_str(cell.symbol());
                }
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn human_age_buckets() {
        let now = 1_000_000_000;
        assert_eq!(human_age(now, now), "just now");
        assert_eq!(human_age(now - 59, now), "just now");
        assert_eq!(human_age(now - 60, now), "1m ago");
        assert_eq!(human_age(now - 3_599, now), "59m ago");
        assert_eq!(human_age(now - 3_600, now), "1h ago");
        assert_eq!(human_age(now - 86_400, now), "1d ago");
        assert_eq!(human_age(now - 2_592_000, now), "1mo ago");
        assert_eq!(human_age(now - 31_536_000, now), "1y ago");
        assert_eq!(human_age(now + 500, now), "just now");
    }

    #[test]
    fn renders_empty_state() {
        let app = App::new();
        let screen = render_to_string(&app, 80, 20);
        assert!(screen.contains("Snippets (0)"), "screen:\n{screen}");
        assert!(screen.contains("No snippets yet"), "screen:\n{screen}");
        assert!(screen.contains("Enter copy"), "screen:\n{screen}");
        assert!(screen.contains("Ctrl-E edit"), "screen:\n{screen}");
        assert!(screen.contains("Ctrl-X remove"), "screen:\n{screen}");
    }

    #[test]
    fn renders_delete_confirmation_instead_of_the_shortcuts() {
        let mut app = App::new();
        app.results = vec![crate::model::Snippet {
            id: 7,
            title: "Pull image from GHCR".into(),
            cmd: "docker pull ghcr.io/org/app:latest".into(),
            tags: vec![],
            use_count: 0,
            updated_at: now_epoch(),
        }];
        app.pending_delete = Some(7);
        let screen = render_to_string(&app, 100, 24);
        assert!(
            screen.contains("Remove #7 `Pull image from GHCR`?"),
            "screen:\n{screen}"
        );
        assert!(screen.contains("y confirm"), "screen:\n{screen}");
        assert!(screen.contains("n/Esc cancel"), "screen:\n{screen}");
        assert!(
            !screen.contains("Ctrl-E edit"),
            "footer is replaced by the prompt:\n{screen}"
        );
    }

    #[test]
    fn renders_selected_snippet_details() {
        let mut app = App::new();
        app.query = "ghcr".into();
        app.results = vec![crate::model::Snippet {
            id: 1,
            title: "Pull image from GHCR".into(),
            cmd: "docker pull ghcr.io/org/app:latest".into(),
            tags: vec!["docker".into(), "ghcr".into()],
            use_count: 4,
            updated_at: now_epoch(),
        }];
        let screen = render_to_string(&app, 100, 24);
        assert!(screen.contains("Snippets (1)"), "screen:\n{screen}");
        assert!(screen.contains("Pull image from GHCR"), "screen:\n{screen}");
        assert!(screen.contains("#docker #ghcr"), "screen:\n{screen}");
        assert!(screen.contains("used 4×"), "screen:\n{screen}");
        assert!(screen.contains("docker pull"), "screen:\n{screen}");
    }

    #[test]
    fn renders_no_matches_hint_for_non_empty_filter() {
        let mut app = App::new();
        app.query = "zzz".into();
        let screen = render_to_string(&app, 80, 20);
        assert!(screen.contains("Nothing matches"), "screen:\n{screen}");
    }

    #[test]
    fn long_filter_renders_inside_a_narrow_terminal() {
        let mut app = App::new();
        app.query = "x".repeat(200);
        let screen = render_to_string(&app, 40, 10);
        assert!(screen.contains("Snippets (0)"), "screen:\n{screen}");
    }
}
