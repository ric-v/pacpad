//! The Updates tab: every installed repo package whose sync version is
//! newer by `vercmp`, with the installed and available versions side
//! by side, multi-selectable like the Installed tab, plus the shared
//! detail pane on the right.
//!
//! On startup, `alpm::check::SyncWorker` runs an unprivileged
//! `fakeroot -- pacman -Sy` into a private cache database so fresh
//! updates are discovered automatically without touching
//! `/var/lib/pacman/sync/`.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use super::{detail, theme};
use crate::alpm::index::PackageEntry;
use crate::app::state::{AurUpdateStatus, UpdateCheckStatus};
use crate::app::AppState;
use crate::aur::updates::AurUpdate;

pub fn render_subheader(frame: &mut Frame, area: Rect, state: &AppState) {
    let count = state.updates_len();
    let mut spans = vec![Span::styled(
        format!(
            " {count} update{} available",
            if count == 1 { "" } else { "s" }
        ),
        Style::default().fg(if count > 0 {
            theme::amber()
        } else {
            theme::fg_dim()
        }),
    )];
    if count > 0 {
        // One pellet per pending update, capped so a big backlog
        // doesn't push the rest of the line away.
        let shown = count.min(24);
        let mut pellets = format!("  {}", super::glyphs::power_pellet().repeat(shown));
        if count > shown {
            pellets.push('…');
        }
        spans.push(Span::styled(pellets, Style::default().fg(theme::amber())));
    }
    let checked = state.updates.checked.len();
    if checked > 0 {
        spans.push(Span::styled(
            format!("  ·  {checked} selected"),
            Style::default().fg(theme::fg_dim()),
        ));
    }
    if let Some(ver) = &state.updates.self_update {
        spans.push(Span::styled(
            format!("  ·  pacpad v{ver} (P)"),
            Style::default()
                .fg(theme::yellow())
                .add_modifier(Modifier::BOLD),
        ));
    }
    let (mut note, note_color) = match state.updates.status {
        UpdateCheckStatus::Checking => (
            format!("{} checking repos", super::glyphs::loader(state.tick, 5)),
            theme::fg_dim(),
        ),
        UpdateCheckStatus::Fresh => ("synced from repos".to_string(), theme::fg_faint()),
        UpdateCheckStatus::LocalOnly => ("from local sync dbs".to_string(), theme::fg_faint()),
        UpdateCheckStatus::Failed => ("offline · local sync dbs".to_string(), theme::fg_faint()),
    };
    match state.updates.aur_status {
        AurUpdateStatus::Off | AurUpdateStatus::Ready => {}
        AurUpdateStatus::Checking => note.push_str(" · checking AUR"),
        AurUpdateStatus::Failed => note.push_str(" · AUR offline"),
    }
    let cols = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(note.chars().count() as u16 + 2),
    ])
    .split(area);
    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::styled(note, Style::default().fg(note_color)))
            .alignment(ratatui::layout::Alignment::Right),
        cols[1],
    );
}

pub fn render_body(frame: &mut Frame, area: Rect, state: &AppState) {
    let detail_width = super::body_detail_width(area.width);
    let cols =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(detail_width)]).split(area);

    let has_updates = !state.updates.visible.is_empty() || !state.updates.aur_updates.is_empty();
    let left_area = cols[0];

    if !has_updates {
        let lines = if let Some(ver) = &state.updates.self_update {
            vec![
                Line::default(),
                Line::styled(
                    super::glyphs::chomper(super::glyphs::mouth_open(state.tick, 6)),
                    Style::default()
                        .fg(theme::yellow())
                        .add_modifier(Modifier::BOLD),
                ),
                Line::default(),
                Line::styled(
                    format!("pacpad v{} → v{ver} available", env!("CARGO_PKG_VERSION")),
                    Style::default()
                        .fg(theme::yellow())
                        .add_modifier(Modifier::BOLD),
                ),
                Line::styled(
                    "press P to upgrade pacpad  ·  system packages are up to date",
                    Style::default().fg(theme::fg_dim()),
                ),
            ]
        } else if state.updates.status == UpdateCheckStatus::Checking
            || state.updates.aur_status == AurUpdateStatus::Checking
        {
            vec![
                Line::default(),
                Line::styled(
                    super::glyphs::loader(state.tick, 7),
                    Style::default().fg(theme::yellow()),
                ),
                Line::default(),
                Line::styled(
                    "Checking for updates...",
                    Style::default()
                        .fg(theme::fg())
                        .add_modifier(Modifier::BOLD),
                ),
                Line::styled(
                    "syncing repo databases and checking the AUR",
                    Style::default().fg(theme::fg_faint()),
                ),
            ]
        } else {
            let mouth = super::glyphs::mouth_open(state.tick, 12);
            let z = if mouth { "z" } else { "z z" };
            vec![
                Line::default(),
                Line::from(vec![
                    Span::styled(
                        super::glyphs::chomper(true),
                        Style::default().fg(theme::yellow()),
                    ),
                    Span::styled(format!(" {z:<3}"), Style::default().fg(theme::fg_faint())),
                ]),
                Line::default(),
                Line::styled(
                    "Everything is up to date",
                    Style::default()
                        .fg(theme::green())
                        .add_modifier(Modifier::BOLD),
                ),
                Line::styled(
                    "u runs a full system update  ·  r re-checks repos",
                    Style::default().fg(theme::fg_faint()),
                ),
            ]
        };
        frame.render_widget(
            Paragraph::new(lines).alignment(ratatui::layout::Alignment::Center),
            left_area,
        );
    } else if let Some(ver) = &state.updates.self_update {
        let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).split(left_area);
        let banner = Line::from(vec![
            Span::styled(
                format!(" {} ", super::glyphs::chomper(true)),
                Style::default()
                    .fg(theme::yellow())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("pacpad v{} → v{ver} available", env!("CARGO_PKG_VERSION")),
                Style::default()
                    .fg(theme::yellow())
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  ·  press P to upgrade",
                Style::default().fg(theme::fg_dim()),
            ),
        ]);
        frame.render_widget(Paragraph::new(banner), rows[0]);
        render_table(frame, rows[1], state);
    } else {
        render_table(frame, left_area, state);
    }

    let system_height = 6.min(cols[1].height / 2);
    if cols[1].height >= 12 {
        let right =
            Layout::vertical([Constraint::Min(4), Constraint::Length(system_height)]).split(cols[1]);
        detail::render(frame, right[0], state.current_entry());
        render_system_panel(frame, right[1], state);
    } else {
        detail::render(frame, cols[1], state.current_entry());
    }
}

fn render_system_panel(frame: &mut Frame, area: Rect, state: &AppState) {
    let faint = Style::default().fg(theme::fg_faint());
    let sep = Line::styled("─".repeat(area.width as usize), Style::default().fg(theme::border()));
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(1)]).split(area);
    frame.render_widget(Paragraph::new(sep), rows[0]);

    let orphans = state
        .entries
        .iter()
        .filter(|e| e.is_orphan(&state.required_names))
        .count();
    let cache_line = if state.updates.cache_total > 0 {
        format!(
            "  cache   {} ({} reclaim)",
            crate::alpm::cache::format_bytes(state.updates.cache_total),
            crate::alpm::cache::format_bytes(state.updates.cache_reclaimable),
        )
    } else {
        "  cache   —".to_string()
    };
    let pacnew_color = if state.updates.pacnew_count > 0 {
        theme::amber()
    } else {
        theme::fg_dim()
    };
    let lines = vec![
        Line::styled(
            " SYSTEM",
            Style::default()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        ),
        Line::styled(cache_line, Style::default().fg(theme::fg_dim())),
        Line::from(vec![
            Span::styled("  pacnew  ", faint),
            Span::styled(
                format!("{}", state.updates.pacnew_count),
                Style::default().fg(pacnew_color),
            ),
            Span::styled("   orphans  ", faint),
            Span::styled(
                format!("{orphans}"),
                Style::default().fg(if orphans > 0 {
                    theme::amber()
                } else {
                    theme::fg_dim()
                }),
            ),
        ]),
        Line::styled("  C clean cache · cli: downgrade, doctor, bundle", faint),
    ];
    frame.render_widget(Paragraph::new(lines), rows[1]);
}

fn render_table(frame: &mut Frame, area: Rect, state: &AppState) {
    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(""),
        Cell::from(Span::styled("NAME", faint)),
        Cell::from(Span::styled("INSTALLED", faint)),
        Cell::from(""),
        Cell::from(Span::styled("AVAILABLE", faint)),
        Cell::from(Span::styled("REPO", faint)),
    ]);

    let rows: Vec<Row> = state
        .updates
        .visible
        .iter()
        .map(|&i| {
            let e = &state.entries[i];
            update_row(e, state.updates.checked.contains(&e.name))
        })
        .chain(
            state
                .updates
                .aur_updates
                .iter()
                .map(|u| aur_update_row(u, state.updates.checked.contains(&u.name))),
        )
        .collect();

    let widths = [
        Constraint::Length(1),
        Constraint::Min(10),
        Constraint::Length(14),
        Constraint::Length(2),
        Constraint::Length(14),
        Constraint::Length(12),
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

    let mut table_state = TableState::default().with_selected(Some(state.updates.selected));
    frame.render_stateful_widget(table, area, &mut table_state);
}

fn update_row(entry: &PackageEntry, checked: bool) -> Row<'static> {
    let installed = entry
        .local
        .as_ref()
        .map(|l| l.version.clone())
        .unwrap_or_default();
    let available = entry
        .sync
        .as_ref()
        .map(|s| s.version.clone())
        .unwrap_or_default();
    let repo = entry.repo().map(|r| format!("[{r}]")).unwrap_or_default();

    Row::new(vec![
        super::check_cell(checked),
        Cell::from(Span::styled(
            entry.name.clone(),
            Style::default().fg(theme::fg()),
        )),
        Cell::from(Span::styled(
            installed,
            Style::default().fg(theme::fg_dim()),
        )),
        Cell::from(Span::styled("→", Style::default().fg(theme::fg_faint()))),
        Cell::from(Span::styled(available, Style::default().fg(theme::green()))),
        Cell::from(Span::styled(repo, Style::default().fg(theme::fg_faint()))),
    ])
}

fn aur_update_row(update: &AurUpdate, checked: bool) -> Row<'static> {
    Row::new(vec![
        super::check_cell(checked),
        Cell::from(Span::styled(
            update.name.clone(),
            Style::default().fg(theme::fg()),
        )),
        Cell::from(Span::styled(
            update.installed.clone(),
            Style::default().fg(theme::fg_dim()),
        )),
        Cell::from(Span::styled("→", Style::default().fg(theme::fg_faint()))),
        Cell::from(Span::styled(
            update.available.clone(),
            Style::default().fg(theme::green()),
        )),
        Cell::from(Span::styled(
            "[AUR]",
            Style::default()
                .fg(theme::amber())
                .add_modifier(Modifier::BOLD),
        )),
    ])
}
