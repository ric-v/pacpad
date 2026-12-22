//! The System tab (`5 System`): surfaces every maintenance and
//! advanced feature right inside the TUI — doctor health checks,
//! cached package browsing & downgrades, `.pacnew`/`.pacsave` files,
//! starter bundles, and manifest export / config init tools.

use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Cell, Paragraph, Row, Table, TableState};
use ratatui::Frame;

use super::theme;
use crate::alpm::cache;
use crate::alpm::pacnew::PacnewKind;
use crate::app::state::SystemSection;
use crate::app::AppState;
use crate::bundles;

pub fn render_subheader(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut spans = vec![Span::raw(" ")];
    for (i, sec) in SystemSection::ALL.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(theme::fg_faint())));
        }
        let active = *sec == state.system.section;
        let style = if active {
            Style::default()
                .fg(theme::bg())
                .bg(theme::accent())
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme::fg_dim())
        };
        let label = match sec {
            SystemSection::Doctor => format!(" Doctor ({}) ", state.system.checks.len()),
            SystemSection::Cache => format!(
                " Cache ({}) ",
                cache::format_bytes(state.updates.cache_total)
            ),
            SystemSection::Pacnew => format!(" Pacnew ({}) ", state.system.pacnew_files.len()),
            SystemSection::Bundles => format!(" Bundles ({}) ", bundles::all().len()),
            SystemSection::Tools => " Tools ".to_string(),
        };
        spans.push(Span::styled(label, style));
    }

    let hint = match state.system.section {
        SystemSection::Cache => "C clean · ↵ downgrade",
        SystemSection::Bundles => "↵ install bundle",
        SystemSection::Tools => "↵ run tool",
        SystemSection::Doctor => "←→ switch section",
        SystemSection::Pacnew => "←→ switch section",
    };

    let cols = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(hint.chars().count() as u16 + 2),
    ])
    .split(area);
    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::styled(hint, Style::default().fg(theme::fg_faint())))
            .alignment(Alignment::Right),
        cols[1],
    );
}

pub fn render_body(frame: &mut Frame, area: Rect, state: &AppState) {
    let detail_width = super::body_detail_width(area.width);
    let cols =
        Layout::horizontal([Constraint::Min(10), Constraint::Length(detail_width)]).split(area);

    match state.system.section {
        SystemSection::Doctor => render_doctor(frame, cols[0], cols[1], state),
        SystemSection::Cache => render_cache(frame, cols[0], cols[1], state),
        SystemSection::Pacnew => render_pacnew(frame, cols[0], cols[1], state),
        SystemSection::Bundles => render_bundles(frame, cols[0], cols[1], state),
        SystemSection::Tools => render_tools(frame, cols[0], cols[1], state),
    }
}

fn highlight_style() -> Style {
    Style::default()
        .bg(theme::accent())
        .fg(theme::bg())
        .add_modifier(Modifier::BOLD)
}

fn render_doctor(frame: &mut Frame, list: Rect, detail: Rect, state: &AppState) {
    if state.system.checks.is_empty() {
        render_empty(frame, list, "Running system health checks…");
        render_detail_note(frame, detail, "DOCTOR", &["Checking lock file, paccache, mirror ranker, and keyring."]);
        return;
    }

    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(Span::styled("STATUS", faint)),
        Cell::from(Span::styled("CHECK", faint)),
        Cell::from(Span::styled("DETAIL", faint)),
    ]);
    let rows: Vec<Row> = state
        .system
        .checks
        .iter()
        .map(|c| {
            let (badge, color) = if c.ok {
                ("OK", theme::green())
            } else {
                ("WARN", theme::amber())
            };
            Row::new(vec![
                Cell::from(Span::styled(badge, Style::default().fg(color).add_modifier(Modifier::BOLD))),
                Cell::from(Span::styled(c.name, Style::default().fg(theme::fg()))),
                Cell::from(Span::styled(c.detail.clone(), Style::default().fg(theme::fg_dim()))),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [Constraint::Length(6), Constraint::Length(20), Constraint::Min(10)],
    )
    .header(header)
    .column_spacing(1)
    .row_highlight_style(highlight_style());
    let mut ts = TableState::default().with_selected(Some(state.system.selected));
    frame.render_stateful_widget(table, list, &mut ts);

    if let Some(c) = state.system.checks.get(state.system.selected) {
        let mut lines = vec![
            format!("status: {}", if c.ok { "OK" } else { "WARN" }),
            format!("detail: {}", c.detail),
        ];
        if let Some(h) = &c.hint {
            lines.push(String::new());
            lines.push(format!("hint: {h}"));
        }
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        render_detail_note(frame, detail, c.name, &refs);
    }
}

fn render_cache(frame: &mut Frame, list: Rect, detail: Rect, state: &AppState) {
    if state.system.cached_packages.is_empty() {
        render_empty(frame, list, "No cached package archives found");
        render_detail_note(
            frame,
            detail,
            "PACKAGE CACHE",
            &[
                "Pacman caches downloaded .pkg.tar.* archives under CacheDir.",
                "Use C to prune older versions with paccache.",
            ],
        );
        return;
    }

    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(Span::styled("PACKAGE", faint)),
        Cell::from(Span::styled("VERSION", faint)),
        Cell::from(Span::styled("ARCH", faint)),
        Cell::from(Span::styled("SIZE", faint)),
    ]);
    let rows: Vec<Row> = state
        .system
        .cached_packages
        .iter()
        .map(|p| {
            Row::new(vec![
                Cell::from(Span::styled(p.name.clone(), Style::default().fg(theme::fg()))),
                Cell::from(Span::styled(p.version.clone(), Style::default().fg(theme::fg_dim()))),
                Cell::from(Span::styled(p.arch.clone(), faint)),
                Cell::from(Span::styled(cache::format_bytes(p.size), faint)),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Min(14),
            Constraint::Length(18),
            Constraint::Length(8),
            Constraint::Length(10),
        ],
    )
    .header(header)
    .column_spacing(1)
    .row_highlight_style(highlight_style());
    let mut ts = TableState::default().with_selected(Some(state.system.selected));
    frame.render_stateful_widget(table, list, &mut ts);

    if let Some(p) = state.system.cached_packages.get(state.system.selected) {
        let total = format!("total cache: {}", cache::format_bytes(state.updates.cache_total));
        let reclaim = format!(
            "reclaimable (keep {}): {}",
            state.updates.cache_keep,
            cache::format_bytes(state.updates.cache_reclaimable)
        );
        let path = format!("file: {}", p.path.display());
        render_detail_note(
            frame,
            detail,
            &format!("{} {}", p.name, p.version),
            &[
                &path,
                "",
                &total,
                &reclaim,
                "",
                "Enter  downgrade to this archive (pacman -U)",
                "C      clean old versions (paccache -rk)",
            ],
        );
    }
}

fn render_pacnew(frame: &mut Frame, list: Rect, detail: Rect, state: &AppState) {
    if state.system.pacnew_files.is_empty() {
        render_empty(frame, list, "No .pacnew or .pacsave files found under /etc");
        render_detail_note(
            frame,
            detail,
            "CONFIG MERGES",
            &["All /etc configs are clean — no pending merges."],
        );
        return;
    }

    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(Span::styled("KIND", faint)),
        Cell::from(Span::styled("PATH", faint)),
    ]);
    let rows: Vec<Row> = state
        .system
        .pacnew_files
        .iter()
        .map(|f| {
            let (kind, color) = match f.kind {
                PacnewKind::Pacnew => (".pacnew", theme::amber()),
                PacnewKind::Pacsave => (".pacsave", theme::fg_dim()),
            };
            Row::new(vec![
                Cell::from(Span::styled(kind, Style::default().fg(color))),
                Cell::from(Span::styled(
                    f.path.display().to_string(),
                    Style::default().fg(theme::fg()),
                )),
            ])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Length(10), Constraint::Min(10)])
        .header(header)
        .column_spacing(1)
        .row_highlight_style(highlight_style());
    let mut ts = TableState::default().with_selected(Some(state.system.selected));
    frame.render_stateful_widget(table, list, &mut ts);

    if let Some(f) = state.system.pacnew_files.get(state.system.selected) {
        let orig = format!("original: {}", f.original.display());
        let diff_cmd = format!("diff: sudo diff -u {} {}", f.original.display(), f.path.display());
        render_detail_note(
            frame,
            detail,
            "PACNEW / PACSAVE",
            &[
                &orig,
                &diff_cmd,
                "",
                "Merge upstream defaults with pacdiff or your editor.",
            ],
        );
    }
}

fn render_bundles(frame: &mut Frame, list: Rect, detail: Rect, state: &AppState) {
    let all = bundles::all();
    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(Span::styled("BUNDLE", faint)),
        Cell::from(Span::styled("PACKAGES", faint)),
        Cell::from(Span::styled("DESCRIPTION", faint)),
    ]);
    let rows: Vec<Row> = all
        .iter()
        .map(|b| {
            Row::new(vec![
                Cell::from(Span::styled(b.name, Style::default().fg(theme::fg()))),
                Cell::from(Span::styled(format!("{}", b.packages.len()), faint)),
                Cell::from(Span::styled(b.description, Style::default().fg(theme::fg_dim()))),
            ])
        })
        .collect();
    let table = Table::new(
        rows,
        [
            Constraint::Length(18),
            Constraint::Length(9),
            Constraint::Min(10),
        ],
    )
    .header(header)
    .column_spacing(1)
    .row_highlight_style(highlight_style());
    let mut ts = TableState::default().with_selected(Some(state.system.selected));
    frame.render_stateful_widget(table, list, &mut ts);

    if let Some(b) = all.get(state.system.selected) {
        let pkgs = b.packages.join(", ");
        let cli = format!("cli: pacpad bundle install {}", b.id);
        render_detail_note(
            frame,
            detail,
            b.name,
            &[
                b.description,
                "",
                "Packages:",
                &pkgs,
                "",
                "Enter  install missing packages from repos",
                &cli,
            ],
        );
    }
}

pub const TOOLS: &[(&str, &str)] = &[
    (
        "Export package manifest",
        "Write explicit packages, AUR packages, and launchers to ~/.config/pacpad/manifest.toml",
    ),
    (
        "Init config.toml",
        "Write commented starter config to ~/.config/pacpad/config.toml (if missing)",
    ),
    (
        "Clean package cache",
        "Run paccache -rk to prune old cached archives and reclaim disk space",
    ),
];

fn render_tools(frame: &mut Frame, list: Rect, detail: Rect, state: &AppState) {
    let faint = Style::default().fg(theme::fg_faint());
    let header = Row::new(vec![
        Cell::from(Span::styled("ACTION", faint)),
        Cell::from(Span::styled("DESCRIPTION", faint)),
    ]);
    let rows: Vec<Row> = TOOLS
        .iter()
        .map(|(name, desc)| {
            Row::new(vec![
                Cell::from(Span::styled(*name, Style::default().fg(theme::fg()))),
                Cell::from(Span::styled(*desc, Style::default().fg(theme::fg_dim()))),
            ])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Length(24), Constraint::Min(10)])
        .header(header)
        .column_spacing(1)
        .row_highlight_style(highlight_style());
    let mut ts = TableState::default().with_selected(Some(state.system.selected));
    frame.render_stateful_widget(table, list, &mut ts);

    if let Some((name, desc)) = TOOLS.get(state.system.selected) {
        render_detail_note(
            frame,
            detail,
            name,
            &[
                desc,
                "",
                "Enter  run now",
                "",
                "Other CLI tools:",
                "  pacpad owns <path>",
                "  pacpad sync <manifest.toml>",
                "  pacpad --json <subcommand>",
            ],
        );
    }
}

fn render_empty(frame: &mut Frame, area: Rect, message: &str) {
    frame.render_widget(
        Paragraph::new(vec![
            Line::default(),
            Line::styled(message, Style::default().fg(theme::fg_dim())),
        ])
        .alignment(Alignment::Center),
        area,
    );
}

fn render_detail_note(frame: &mut Frame, area: Rect, title: &str, body: &[&str]) {
    let mut lines = vec![
        Line::styled(
            format!(" {title}"),
            Style::default()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        ),
        Line::default(),
    ];
    for line in body {
        lines.push(Line::styled(
            format!(" {line}"),
            Style::default().fg(theme::fg_dim()),
        ));
    }
    frame.render_widget(Paragraph::new(lines), area);
}
