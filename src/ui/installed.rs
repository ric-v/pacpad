//! The Installed tab: filter chips, a sortable table of installed
//! packages, and the shared detail pane on the right.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use super::{detail, theme};
use crate::alpm::index::PackageEntry;
use crate::alpm::InstallReason;
use crate::app::state::InstalledFilter;
use crate::app::AppState;

pub fn render_subheader(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut spans = Vec::new();
    for (i, filter) in [
        InstalledFilter::All,
        InstalledFilter::Explicit,
        InstalledFilter::Dependency,
        InstalledFilter::Orphan,
        InstalledFilter::Foreign,
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            spans.push(Span::raw("  "));
        }
        let label = if filter == InstalledFilter::Orphan {
            format!("{} {}", super::glyphs::ghost(), filter.label())
        } else {
            filter.label().to_string()
        };
        if filter == state.installed.filter {
            spans.push(Span::styled(
                format!(" {label} "),
                Style::default()
                    .bg(theme::accent())
                    .fg(theme::bg())
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(label, Style::default().fg(theme::fg_dim())));
        }
    }

    let sort_text = format!(
        "Sort: {} {}",
        state.installed.sort.label(),
        if state.installed.sort_desc {
            "▼"
        } else {
            "▲"
        }
    );
    let cols = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(sort_text.len() as u16 + 2),
    ])
    .split(area);
    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::styled(
            sort_text,
            Style::default().fg(theme::fg_faint()),
        ))
        .alignment(ratatui::layout::Alignment::Right),
        cols[1],
    );
}

pub fn render_body(frame: &mut Frame, area: Rect, state: &AppState) {
    let detail_width = super::body_detail_width(area.width);
    let cols =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(detail_width)]).split(area);

    render_table(frame, cols[0], state);
    detail::render(frame, cols[1], state.current_entry());
}

fn render_table(frame: &mut Frame, area: Rect, state: &AppState) {
    let header = Row::new(vec![
        Cell::from(""),
        Cell::from(""),
        Cell::from(Span::styled("NAME", Style::default().fg(theme::fg_faint()))),
        Cell::from(Span::styled(
            "VERSION",
            Style::default().fg(theme::fg_faint()),
        )),
        Cell::from(Span::styled("REPO", Style::default().fg(theme::fg_faint()))),
        Cell::from(Span::styled("SIZE", Style::default().fg(theme::fg_faint()))),
    ]);

    let rows: Vec<Row> = state
        .installed
        .visible
        .iter()
        .map(|&i| {
            let entry = &state.entries[i];
            package_row(
                entry,
                state.installed.checked.contains(&entry.name),
                entry.is_orphan(&state.required_names),
            )
        })
        .collect();

    let widths = [
        Constraint::Length(1),
        Constraint::Length(2),
        Constraint::Min(10),
        Constraint::Length(14),
        Constraint::Length(12),
        Constraint::Length(9),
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

    let selected = if state.installed.visible.is_empty() {
        None
    } else {
        Some(state.installed.selected)
    };
    let mut table_state = TableState::default().with_selected(selected);
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn package_row(entry: &PackageEntry, checked: bool, orphan: bool) -> Row<'_> {
    let (dot, dot_color) = match entry.reason() {
        // Orphans are the system's ghosts: installed as a dependency of
        // something that has since gone.
        _ if orphan => (super::glyphs::ghost(), theme::accent()),
        Some(InstallReason::Explicit) => ("●", theme::green()),
        Some(InstallReason::Dependency) => ("○", theme::fg_faint()),
        None => (" ", theme::fg_faint()),
    };
    let repo_label = entry
        .repo()
        .map(|r| format!("[{r}]"))
        .unwrap_or_else(|| "[aur]".to_string());
    let repo_color = if entry.repo().is_some() {
        theme::fg_faint()
    } else {
        theme::amber()
    };
    let name_color = if matches!(entry.reason(), Some(InstallReason::Dependency)) {
        theme::fg_dim()
    } else {
        theme::fg()
    };

    Row::new(vec![
        super::check_cell(checked),
        Cell::from(Span::styled(dot, Style::default().fg(dot_color))),
        Cell::from(Span::styled(
            entry.name.clone(),
            Style::default().fg(name_color),
        )),
        Cell::from(Span::styled(
            entry.version().unwrap_or("").to_string(),
            Style::default().fg(theme::fg_dim()),
        )),
        Cell::from(Span::styled(repo_label, Style::default().fg(repo_color))),
        Cell::from(Span::styled(
            detail::format_size(installed_size(entry)),
            Style::default().fg(theme::fg_dim()),
        )),
    ])
}

fn installed_size(entry: &PackageEntry) -> u64 {
    entry.local.as_ref().map(|l| l.installed_size).unwrap_or(0)
}
