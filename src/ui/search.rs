//! The Search tab: a live query line (with the terminal's own cursor
//! placed at the end of it -- no hand-drawn cursor block needed, the
//! real tty cursor is more authentic than faking one), ranked results
//! across every repo plus what's installed, and the shared detail
//! pane.

use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use super::{detail, theme};
use crate::alpm::index::PackageEntry;
use crate::app::state::AurStatus;
use crate::app::AppState;
use crate::aur::rpc::AurPackage;

pub fn render_subheader(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut count_text = format!("{} match(es)", state.search.results.len());
    if !state.search.aur_hits.is_empty() {
        count_text.push_str(&format!(" + {} aur", state.search.aur_hits.len()));
    }
    let cols = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(count_text.len() as u16 + 2),
    ])
    .split(area);

    let line = Line::from(vec![
        Span::styled(" Search: ", Style::default().fg(theme::fg_faint())),
        Span::styled("› ", Style::default().fg(theme::accent())),
        Span::raw(state.search.query.clone()),
    ]);
    frame.render_widget(Paragraph::new(line), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::styled(
            count_text,
            Style::default().fg(theme::fg_faint()),
        ))
        .alignment(ratatui::layout::Alignment::Right),
        cols[1],
    );

    // Real terminal cursor, right after the typed query -- the Search
    // tab is always "focused" for typing (see app::input's docs).
    let cursor_x = area.x + 11 + state.search.query.chars().count() as u16;
    frame.set_cursor_position(Position::new(
        cursor_x.min(area.x + area.width.saturating_sub(1)),
        area.y,
    ));
}

pub fn render_body(frame: &mut Frame, area: Rect, state: &AppState) {
    let detail_width = super::body_detail_width(area.width);
    let cols =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(detail_width)]).split(area);

    render_table(frame, cols[0], state);
    match state.current_aur() {
        Some(pkg) => detail::render_aur(frame, cols[1], pkg),
        None => detail::render(frame, cols[1], state.current_entry()),
    }
}

fn render_table(frame: &mut Frame, area: Rect, state: &AppState) {
    let header = Row::new(vec![
        Cell::from(Span::styled("NAME", Style::default().fg(theme::fg_faint()))),
        Cell::from(Span::styled(
            "VERSION",
            Style::default().fg(theme::fg_faint()),
        )),
        Cell::from(Span::styled(
            "SOURCE",
            Style::default().fg(theme::fg_faint()),
        )),
        Cell::from(Span::styled(
            "STATUS",
            Style::default().fg(theme::fg_faint()),
        )),
    ]);

    let mut rows: Vec<Row> = state
        .search
        .results
        .iter()
        .map(|&(i, matched_desc)| {
            let e = &state.entries[i];
            result_row(e, matched_desc, state.search.checked.contains(&e.name))
        })
        .collect();
    rows.extend(
        state
            .search
            .aur_hits
            .iter()
            .map(|p| aur_row(p, state.search.checked.contains(&p.name))),
    );
    // A trailing status line, never selectable: selection is clamped
    // to `search_len()`, which doesn't count it.
    let loading;
    let status = match state.search.aur_status {
        AurStatus::Loading => {
            loading = format!("{} searching the AUR", super::glyphs::loader(state.tick, 5));
            Some(loading.as_str())
        }
        AurStatus::Unavailable => Some("AUR unavailable"),
        AurStatus::Ready if state.search.aur_hits.is_empty() => Some("no AUR-only matches"),
        _ => None,
    };
    if let Some(text) = status {
        rows.push(Row::new(vec![Cell::from(Span::styled(
            format!("  {text}"),
            Style::default()
                .fg(theme::fg_faint())
                .add_modifier(Modifier::DIM),
        ))]));
    }

    let widths = [
        Constraint::Min(10),
        Constraint::Length(14),
        Constraint::Length(12),
        Constraint::Length(14),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .column_spacing(1)
        .highlight_symbol(super::row_marker(state.tick))
        .row_highlight_style(
            Style::default()
                .bg(theme::accent())
                .fg(theme::bg())
                .add_modifier(Modifier::BOLD),
        );

    let selected = if state.search_len() == 0 {
        None
    } else {
        Some(state.search.selected)
    };
    let mut table_state = TableState::default().with_selected(selected);
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn aur_row(pkg: &AurPackage, checked: bool) -> Row<'static> {
    let mut name = vec![
        super::check_span(checked),
        Span::raw(" "),
        Span::raw(pkg.name.clone()),
    ];
    if pkg.out_of_date.is_some() {
        name.push(Span::styled(
            "  (out of date)",
            Style::default().fg(theme::red()),
        ));
    }
    Row::new(vec![
        Cell::from(Line::from(name)),
        Cell::from(Span::styled(
            pkg.version.clone(),
            Style::default().fg(theme::fg_dim()),
        )),
        Cell::from(Span::styled("[aur]", Style::default().fg(theme::amber()))),
        Cell::from(Span::styled(
            format!("▲ {}", pkg.num_votes),
            Style::default().fg(theme::fg_faint()),
        )),
    ])
}

fn result_row(entry: &PackageEntry, matched_description: bool, checked: bool) -> Row<'_> {
    let source = entry
        .repo()
        .map(|r| format!("[{r}]"))
        .unwrap_or_else(|| "[aur]".to_string());
    let source_color = if entry.repo().is_some() {
        theme::fg_faint()
    } else {
        theme::amber()
    };
    let (status, status_color) = if entry.is_installed() {
        ("✓ installed", theme::green())
    } else {
        ("not installed", theme::fg_faint())
    };

    let check = super::check_span(checked);
    let name_line = if matched_description {
        Line::from(vec![
            check,
            Span::raw(" "),
            Span::raw(entry.name.clone()),
            Span::styled("  (desc match)", Style::default().fg(theme::fg_faint())),
        ])
    } else {
        Line::from(vec![check, Span::raw(" "), Span::raw(entry.name.clone())])
    };

    Row::new(vec![
        Cell::from(name_line),
        Cell::from(Span::styled(
            entry.version().unwrap_or("").to_string(),
            Style::default().fg(theme::fg_dim()),
        )),
        Cell::from(Span::styled(source, Style::default().fg(source_color))),
        Cell::from(Span::styled(status, Style::default().fg(status_color))),
    ])
}
