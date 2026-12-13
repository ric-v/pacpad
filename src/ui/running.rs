//! Renders the embedded pty pane (`txn::embed::RunningView`) as a
//! full-frame takeover -- the replacement for actually leaving
//! pacpad's screen. Pure rendering, like every other `ui::` module:
//! all the real work (spawning, reading, forwarding keystrokes)
//! happens in `cli::run_tui` and `txn::embed`; this only ever turns
//! the plain-data snapshot it's handed into styled `Line`s.

use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color as RColor, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use ratatui::Frame;

use super::{glyphs, theme};
use crate::txn::embed::{CellColor, RunningView, TermCell, ViewMode};
use crate::txn::progress::Phase;
use crate::txn::prompt::Prompt;

/// The `(rows, cols)` the embedded pty should be sized to for a given
/// full-frame `area` -- shared by `render` (so what's actually drawn
/// matches) and `cli::run_tui` (so the child is spawned at the exact
/// size its output will be rendered into, before a single byte of its
/// output exists to size anything by).
///
/// Unlike the confirm modal (a small popup that deliberately leaves
/// the tab underneath visible around it), this fills the *entire*
/// frame: a real terminal session -- especially one that might be
/// showing a `sudo` password prompt -- reads as a takeover, not a
/// floating dialog, and every cell not spent on it is a column/row the
/// actual command doesn't get to use.
pub fn content_dims(area: Rect) -> (u16, u16) {
    let inner_h = area.height.saturating_sub(2); // block borders, top + bottom
    let inner_w = area.width.saturating_sub(2); // block borders, left + right
    let content_h = inner_h.saturating_sub(1); // footer row
    (content_h, inner_w)
}

pub fn render(frame: &mut Frame, area: Rect, view: &RunningView, tick: u64) {
    frame.render_widget(Clear, area);

    let (title, accent) = title_and_color(view, tick);
    let block = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(accent))
        .style(Style::default().bg(theme::bg()).fg(theme::fg()))
        .title(title)
        .title_alignment(Alignment::Center);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let rows = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    match view.mode {
        ViewMode::Overlay => render_overlay(frame, rows[0], view, tick),
        ViewMode::Terminal => render_grid(frame, rows[0], view),
    }
    render_footer(frame, rows[1], view);
}

fn title_and_color(view: &RunningView, tick: u64) -> (Line<'static>, RColor) {
    let overlay = view.mode == ViewMode::Overlay;
    let name = if overlay { &view.label } else { &view.title };
    let (glyph, color, label) = match view.finished {
        None => (
            glyphs::chomper(glyphs::mouth_open(tick, 2)).to_string(),
            theme::yellow(),
            if overlay {
                view.label.clone()
            } else {
                format!("Running: {}", view.title)
            },
        ),
        Some(true) => ("✓".to_string(), theme::green(), format!("Done: {name}")),
        Some(false) => ("✗".to_string(), theme::red(), format!("Failed: {name}")),
    };
    let title = Line::from(vec![Span::styled(
        format!(" {glyph} {label} "),
        Style::default()
            .fg(theme::bg())
            .bg(color)
            .add_modifier(Modifier::BOLD),
    )]);
    (title, color)
}

fn key_hint(key: &str, label: &str) -> [Span<'static>; 2] {
    [
        Span::styled(
            format!(" {key} "),
            Style::default()
                .fg(theme::fg())
                .bg(theme::border())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" {label}   "), Style::default().fg(theme::fg_dim())),
    ]
}

fn hints(pairs: &[(&str, &str)]) -> Line<'static> {
    Line::from(
        pairs
            .iter()
            .flat_map(|(k, l)| key_hint(k, l))
            .collect::<Vec<_>>(),
    )
}

fn render_footer(frame: &mut Frame, area: Rect, view: &RunningView) {
    frame.render_widget(
        Paragraph::new(footer_line(view)).alignment(Alignment::Center),
        area,
    );
}

fn footer_line(view: &RunningView) -> Line<'static> {
    match (view.mode, view.finished) {
        (ViewMode::Overlay, Some(_)) => {
            hints(&[("any key", "back to pacpad"), ("l", "show terminal")])
        }
        (ViewMode::Overlay, None) => match &view.prompt {
            Some(Prompt::Password { .. }) => {
                hints(&[("enter", "submit"), ("esc", "show terminal")])
            }
            Some(Prompt::Confirm { default_yes, .. }) => hints(&[
                ("y", "yes"),
                ("n", "no"),
                (
                    "enter",
                    if *default_yes {
                        "yes (default)"
                    } else {
                        "no (default)"
                    },
                ),
                ("l", "show terminal"),
            ]),
            Some(Prompt::Choice { .. }) => {
                hints(&[("↑↓", "choose"), ("enter", "pick"), ("l", "show terminal")])
            }
            _ => hints(&[("l", "show terminal"), ("ctrl+c", "cancel")]),
        },
        (ViewMode::Terminal, finished) => {
            let mut pairs: Vec<(&str, &str)> = Vec::new();
            if finished.is_some() {
                pairs.push(("any key", "back to pacpad"));
            }
            if view.overlay_available {
                pairs.push(("F2", "animation"));
            }
            pairs.push(("shift+pgup/pgdn", "scroll"));
            let mut line = hints(&pairs);
            if view.scroll > 0 {
                line.spans.push(Span::styled(
                    format!("{} lines back", view.scroll),
                    Style::default().fg(theme::amber()),
                ));
            } else if finished.is_none() {
                line.spans.push(Span::styled(
                    "other keys go to the command",
                    Style::default().fg(theme::fg_faint()),
                ));
            } else if let (Some(false), Some(path)) = (finished, &view.log_path) {
                line.spans.push(Span::styled(
                    format!("log: {path}"),
                    Style::default().fg(theme::fg_faint()),
                ));
            }
            line
        }
    }
}

/// One cell of the overlay's progress row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lane {
    Eaten,
    Pellet,
    Power,
    /// `true` when facing right, `false` when facing left.
    Chomper(bool),
    Ghost,
}

/// The progress row: the chomper sits `fraction` of the way across,
/// everything behind him eaten, pellets ahead, a power pellet at each
/// package boundary. With no fraction (an AUR build) he paces back and
/// forth with a ghost on his tail. Pure, so it is tested without a
/// frame.
fn lane(
    width: usize,
    fraction: Option<f32>,
    packages: Option<u32>,
    tick: u64,
    failed: bool,
) -> Vec<Lane> {
    let width = width.max(4);
    let mut cells = vec![Lane::Pellet; width];
    if let Some(m) = packages.filter(|m| *m >= 1 && (*m as usize) < width) {
        for k in 1..=m as usize {
            let at = (k * width / m as usize).saturating_sub(1);
            cells[at] = Lane::Power;
        }
    }
    match fraction {
        Some(f) => {
            let pos = ((f.clamp(0.0, 1.0) * (width - 1) as f32).round() as usize).min(width - 1);
            for c in cells.iter_mut().take(pos) {
                *c = Lane::Eaten;
            }
            cells[pos] = if failed {
                Lane::Ghost
            } else {
                Lane::Chomper(true)
            };
        }
        None => {
            let pos = glyphs::ping_pong(tick, width as u16) as usize;
            let next = glyphs::ping_pong(tick + 1, width as u16) as usize;
            let right = next > pos || pos == 0;
            if right {
                for c in cells.iter_mut().take(pos) {
                    *c = Lane::Eaten;
                }
            } else {
                for c in cells.iter_mut().skip(pos + 1) {
                    *c = Lane::Eaten;
                }
            }
            cells[pos] = Lane::Chomper(right);
            let tail = if right {
                pos.checked_sub(4)
            } else {
                Some(pos + 4)
            };
            if let Some(t) = tail.filter(|t| *t < width) {
                cells[t] = Lane::Ghost;
            }
        }
    }
    cells
}

/// The finish: a fresh row of pellets that the chomper clears in one
/// quick lap, then he waits at the end with everything eaten.
fn victory_lane(width: usize, ticks: u64) -> Vec<Lane> {
    let width = width.max(4);
    const LAP_TICKS: usize = 12;
    let pos = if glyphs::motion() {
        ((ticks as usize) * width / LAP_TICKS).min(width - 1)
    } else {
        width - 1
    };
    let mut cells = vec![Lane::Pellet; width];
    for c in cells.iter_mut().take(pos) {
        *c = Lane::Eaten;
    }
    cells[pos] = Lane::Chomper(true);
    cells
}

fn lane_spans(cells: &[Lane], tick: u64) -> Line<'static> {
    let spans: Vec<Span> = cells
        .iter()
        .map(|c| match c {
            Lane::Eaten => Span::raw(" "),
            Lane::Pellet => Span::styled(glyphs::pellet(), Style::default().fg(theme::fg_dim())),
            Lane::Power => {
                Span::styled(glyphs::power_pellet(), Style::default().fg(theme::amber()))
            }
            Lane::Chomper(right) => Span::styled(
                glyphs::chomper_dir(*right, glyphs::mouth_open(tick, 1)),
                Style::default()
                    .fg(theme::yellow())
                    .add_modifier(Modifier::BOLD),
            ),
            Lane::Ghost => Span::styled(
                glyphs::ghost(),
                Style::default()
                    .fg(theme::red())
                    .add_modifier(Modifier::BOLD),
            ),
        })
        .collect();
    Line::from(spans)
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn render_overlay(frame: &mut Frame, area: Rect, view: &RunningView, tick: u64) {
    let p = &view.progress;
    let width = (area.width.saturating_sub(8) as usize).clamp(8, 56);
    let failed = view.finished == Some(false);
    let fraction = if view.finished == Some(true) {
        Some(1.0)
    } else {
        p.fraction
    };

    let finish_ticks = view
        .finished_for
        .map(|d| (d.as_millis() / crate::app::state::TICK.as_millis()) as u64);
    let cells = match (view.finished, finish_ticks) {
        (Some(true), Some(t)) => victory_lane(width, t),
        _ => lane(width, fraction, p.packages, tick, failed),
    };
    let mut lines: Vec<Line> = vec![lane_spans(&cells, tick), Line::default()];

    let (phase_text, phase_color) = match view.finished {
        Some(true) => (format!("✓ {}", "all done"), theme::green()),
        Some(false) => ("failed".to_string(), theme::red()),
        None if p.phase == Phase::Building => (p.label.clone(), theme::amber()),
        None => (p.label.clone(), theme::accent()),
    };
    let mut phase = vec![Span::styled(
        phase_text,
        Style::default()
            .fg(phase_color)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(item) = &p.item {
        phase.push(Span::styled(
            format!("  {}", truncate(item, width.saturating_sub(20))),
            Style::default().fg(theme::fg()),
        ));
    }
    if let Some((n, m)) = p.step {
        phase.push(Span::styled(
            format!("  ({n}/{m})"),
            Style::default().fg(theme::fg_dim()),
        ));
    }
    lines.push(Line::from(phase));

    let mut detail: Vec<String> = Vec::new();
    if let Some(stats) = p.stats.as_ref().filter(|_| view.finished.is_none()) {
        // pacman's own numbers while it downloads: files, size, speed,
        // time left.
        detail.push(stats.clone());
    } else if let Some(n) = p.packages {
        detail.push(format!("{n} package{}", if n == 1 { "" } else { "s" }));
    }
    if let Some(f) = fraction {
        detail.push(format!("{}%", (f * 100.0).round() as u32));
    } else if view.finished.is_none() && p.phase == Phase::Building {
        detail.push("building from the AUR".to_string());
    }
    lines.push(Line::styled(
        detail.join("  ·  "),
        Style::default().fg(theme::fg_dim()),
    ));
    lines.push(Line::default());

    if !p.errors.is_empty() {
        for e in p.errors.iter().rev().take(3).rev() {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{} ", glyphs::ghost()),
                    Style::default().fg(theme::red()),
                ),
                Span::styled(truncate(e, width), Style::default().fg(theme::red())),
            ]));
        }
    } else if !p.last_line.is_empty() {
        lines.push(Line::styled(
            truncate(&p.last_line, width),
            Style::default().fg(theme::fg_faint()),
        ));
    }

    let card = view
        .prompt
        .as_ref()
        .filter(|pr| pr.is_native() && view.finished.is_none())
        .map(|pr| card_lines(pr, view, tick, width));
    let card_height = card.as_ref().map(|c| c.len() as u16 + 2).unwrap_or(0);

    let scene_height = lines.len() as u16;
    let total = scene_height + if card.is_some() { card_height + 1 } else { 0 };
    let [block] = Layout::vertical([Constraint::Length(total.min(area.height))])
        .flex(Flex::Center)
        .areas(area);
    let scene = Rect {
        height: scene_height.min(block.height),
        ..block
    };
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), scene);

    if let Some(card) = card {
        let w = (width as u16 + 4).min(area.width);
        let y = scene.y + scene_height + 1;
        let h = card_height.min((area.y + area.height).saturating_sub(y));
        if h < 3 {
            return;
        }
        let rect = Rect {
            x: area.x + (area.width.saturating_sub(w)) / 2,
            y,
            width: w,
            height: h,
        };
        let title = match view.prompt {
            Some(Prompt::Password { .. }) => " password ",
            Some(Prompt::Confirm {
                keys_only: false, ..
            }) => " pacman asks ",
            Some(Prompt::Confirm { .. }) => " question ",
            _ => " choose a provider ",
        };
        let card_block = Block::bordered()
            .border_type(BorderType::Plain)
            .border_style(Style::default().fg(theme::yellow()))
            .title(Span::styled(
                title,
                Style::default()
                    .fg(theme::yellow())
                    .add_modifier(Modifier::BOLD),
            ))
            .title_alignment(Alignment::Center);
        let inner = card_block.inner(rect);
        frame.render_widget(Clear, rect);
        frame.render_widget(card_block, rect);
        frame.render_widget(Paragraph::new(card), inner);
    }
}

fn card_lines(prompt: &Prompt, view: &RunningView, tick: u64, width: usize) -> Vec<Line<'static>> {
    let mut out = Vec::new();
    match prompt {
        Prompt::Password { text } => {
            let who = text
                .trim()
                .trim_start_matches("[pacpad] ")
                .trim_start_matches("[sudo] ")
                .trim_end_matches(':')
                .to_string();
            out.push(Line::styled(
                format!(" {}", capitalise(&who)),
                Style::default().fg(theme::fg()),
            ));
            let dots = view.password_len.min(width.saturating_sub(6));
            let cursor = if glyphs::mouth_open(tick, 3) {
                "▏"
            } else {
                " "
            };
            out.push(Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    glyphs::power_pellet().repeat(dots),
                    Style::default().fg(theme::yellow()),
                ),
                Span::styled(cursor, Style::default().fg(theme::fg())),
            ]));
        }
        Prompt::Confirm {
            question, summary, ..
        } => {
            for l in summary.iter().take(6) {
                out.push(Line::styled(
                    format!(" {}", truncate(l, width)),
                    Style::default().fg(theme::fg_dim()),
                ));
            }
            if !summary.is_empty() {
                out.push(Line::default());
            }
            out.push(Line::styled(
                format!(" {}", truncate(question, width)),
                Style::default()
                    .fg(theme::fg())
                    .add_modifier(Modifier::BOLD),
            ));
        }
        Prompt::Choice {
            question, options, ..
        } => {
            out.push(Line::styled(
                format!(" {}", truncate(question, width)),
                Style::default().fg(theme::fg()),
            ));
            for (i, (n, name)) in options.iter().enumerate().take(9) {
                let selected = i == view.choice_index;
                let marker = if selected { glyphs::chomper(true) } else { " " };
                let style = if selected {
                    Style::default()
                        .fg(theme::yellow())
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme::fg_dim())
                };
                out.push(Line::styled(
                    format!(" {marker} {n}) {}", truncate(name, width.saturating_sub(8))),
                    style,
                ));
            }
        }
        Prompt::Other { .. } => {}
    }
    out
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn render_grid(frame: &mut Frame, area: Rect, view: &RunningView) {
    let visible_rows = (area.height as usize).min(view.rows.len());
    let lines: Vec<Line> = view.rows[..visible_rows]
        .iter()
        .map(|row| render_row(row, area.width as usize))
        .collect();
    frame.render_widget(Paragraph::new(lines), area);

    if let Some((row, col)) = view.cursor {
        let (row, col) = (row as usize, col as usize);
        if row < area.height as usize && col < area.width as usize {
            let cell_rect = Rect {
                x: area.x + col as u16,
                y: area.y + row as u16,
                width: 1,
                height: 1,
            };
            let ch = view
                .rows
                .get(row)
                .and_then(|r| r.get(col))
                .map(|c| c.ch)
                .unwrap_or(' ');
            frame.render_widget(
                Paragraph::new(ch.to_string())
                    .style(Style::default().bg(theme::fg()).fg(theme::bg())),
                cell_rect,
            );
        }
    }
}

/// Coalesces runs of cells sharing the same style into a single
/// `Span` each, rather than one `Span` per character -- purely a size
/// optimization (a full row is otherwise up to ~200 tiny allocations,
/// times however many visible rows, every single frame).
fn render_row(cells: &[TermCell], max_cols: usize) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut run = String::new();
    let mut run_style: Option<Style> = None;

    for cell in cells.iter().take(max_cols) {
        let style = cell_style(cell);
        match run_style {
            Some(s) if s == style => run.push(cell.ch),
            Some(s) => {
                spans.push(Span::styled(std::mem::take(&mut run), s));
                run.push(cell.ch);
                run_style = Some(style);
            }
            None => {
                run.push(cell.ch);
                run_style = Some(style);
            }
        }
    }
    if let Some(s) = run_style {
        if !run.is_empty() {
            spans.push(Span::styled(run, s));
        }
    }
    Line::from(spans)
}

fn cell_style(cell: &TermCell) -> Style {
    let mut fg = convert(cell.fg).unwrap_or(theme::fg());
    let mut bg = convert(cell.bg).unwrap_or(theme::bg());
    if cell.inverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    let mut style = Style::default().fg(fg).bg(bg);
    if cell.bold {
        style = style.add_modifier(Modifier::BOLD);
    }
    if cell.underline {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    style
}

fn convert(c: CellColor) -> Option<RColor> {
    match c {
        CellColor::Default => None,
        CellColor::Indexed(i) => Some(RColor::Indexed(i)),
        CellColor::Rgb(r, g, b) => Some(RColor::Rgb(r, g, b)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(ch: char) -> TermCell {
        TermCell {
            ch,
            fg: CellColor::Default,
            bg: CellColor::Default,
            bold: false,
            underline: false,
            inverse: false,
        }
    }

    #[test]
    fn adjacent_cells_with_identical_style_coalesce_into_one_span() {
        let row = vec![cell('a'), cell('b'), cell('c')];
        let line = render_row(&row, 80);
        assert_eq!(line.spans.len(), 1);
        assert_eq!(line.spans[0].content, "abc");
    }

    #[test]
    fn a_style_change_splits_into_a_new_span() {
        let mut bold_b = cell('b');
        bold_b.bold = true;
        let row = vec![cell('a'), bold_b, cell('c')];
        let line = render_row(&row, 80);
        assert_eq!(line.spans.len(), 3);
        assert_eq!(line.spans[0].content, "a");
        assert_eq!(line.spans[1].content, "b");
        assert_eq!(line.spans[2].content, "c");
    }

    #[test]
    fn inverse_swaps_foreground_and_background() {
        let mut inv = cell('x');
        inv.fg = CellColor::Rgb(1, 2, 3);
        inv.bg = CellColor::Rgb(4, 5, 6);
        inv.inverse = true;
        let style = cell_style(&inv);
        assert_eq!(style.fg, Some(RColor::Rgb(4, 5, 6)));
        assert_eq!(style.bg, Some(RColor::Rgb(1, 2, 3)));
    }

    #[test]
    fn row_rendering_truncates_to_the_available_width_without_panicking() {
        let row: Vec<TermCell> = "hello world".chars().map(cell).collect();
        let line = render_row(&row, 5);
        let total: usize = line.spans.iter().map(|s| s.content.len()).sum();
        assert_eq!(total, 5);
    }

    #[test]
    fn content_dims_never_panics_on_a_tiny_or_zero_sized_area() {
        for (w, h) in [(0, 0), (1, 1), (3, 3), (5, 5)] {
            let (rows, cols) = content_dims(Rect::new(0, 0, w, h));
            assert!(rows <= h && cols <= w);
        }
    }

    #[test]
    fn content_dims_accounts_for_the_block_border_and_footer_row() {
        let (rows, cols) = content_dims(Rect::new(0, 0, 120, 40));
        // full frame 120x40, inner (borders): 118x38, content: 118x37
        assert_eq!((rows, cols), (37, 118));
    }

    fn view(mode: ViewMode) -> RunningView {
        RunningView {
            title: "sudo pacman -S fd".to_string(),
            label: "Installing fd".to_string(),
            rows: vec![vec![cell(' '); 40]; 10],
            cursor: None,
            finished: None,
            mode,
            overlay_available: true,
            progress: crate::txn::progress::ProgressTracker::new().snapshot(),
            prompt: None,
            password_len: 0,
            choice_index: 0,
            scroll: 0,
            log_path: None,
            finished_for: None,
        }
    }

    fn draw(v: &RunningView) -> String {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let mut terminal = Terminal::new(TestBackend::new(90, 28)).unwrap();
        terminal.draw(|f| render(f, f.area(), v, 0)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut out = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                out.push_str(buffer.cell((x, y)).unwrap().symbol());
            }
            out.push('\n');
        }
        out
    }

    #[test]
    fn lane_eats_everything_behind_the_chomper() {
        let cells = lane(10, Some(0.5), None, 0, false);
        let pos = cells
            .iter()
            .position(|c| matches!(c, Lane::Chomper(_)))
            .unwrap();
        assert!(cells[..pos].iter().all(|c| *c == Lane::Eaten));
        assert!(cells[pos + 1..].iter().all(|c| *c == Lane::Pellet));
        assert_eq!(
            lane(10, Some(1.0), None, 0, false)[9],
            Lane::Chomper(true)
        );
    }

    #[test]
    fn lane_marks_package_boundaries_with_power_pellets() {
        let cells = lane(12, Some(0.0), Some(3), 0, false);
        assert_eq!(cells.iter().filter(|c| **c == Lane::Power).count(), 3);
    }

    #[test]
    fn lane_without_a_fraction_paces_with_a_ghost_on_its_tail() {
        // Going right at tick 8 on width 20: pos=8, ghost=4, dots eaten behind.
        let right = lane(20, None, None, 8, false);
        assert_eq!(right[8], Lane::Chomper(true));
        assert_eq!(right[4], Lane::Ghost);
        assert_eq!(right[7], Lane::Eaten);
        assert_eq!(right[9], Lane::Pellet);

        // Going left at tick 25 on width 20: pos=13, ghost=17, dots eaten behind (to the right).
        let left = lane(20, None, None, 25, false);
        assert_eq!(left[13], Lane::Chomper(false));
        assert_eq!(left[17], Lane::Ghost);
        assert_eq!(left[14], Lane::Eaten);
        assert_eq!(left[12], Lane::Pellet);
    }

    #[test]
    fn the_victory_lap_clears_a_fresh_row_then_waits_at_the_end() {
        let start = victory_lane(24, 0);
        assert_eq!(start[0], Lane::Chomper(true));
        assert!(start[1..].iter().all(|c| *c == Lane::Pellet));
        let mid = victory_lane(24, 6);
        let pos = mid
            .iter()
            .position(|c| matches!(c, Lane::Chomper(_)))
            .unwrap();
        assert!(pos > 6 && pos < 23, "{pos}");
        let end = victory_lane(24, 40);
        assert_eq!(end[23], Lane::Chomper(true));
        assert!(end[..23].iter().all(|c| *c == Lane::Eaten));
    }

    #[test]
    fn download_stats_from_pacman_show_under_the_phase() {
        let mut v = view(ViewMode::Overlay);
        let mut t = crate::txn::progress::ProgressTracker::new();
        t.observe(":: Retrieving packages...");
        t.observe_total(
            &crate::txn::progress::parse_total(
                "Total (7/8)  115.3 MiB  5.89 MiB/s 03:56 [---c o o] 7%",
            )
            .unwrap(),
        );
        v.progress = t.snapshot();
        let text = draw(&v);
        assert!(text.contains("7/8 files"), "{text}");
        assert!(text.contains("5.89 MiB/s"), "{text}");
        assert!(text.contains("03:56 left"), "{text}");
    }

    #[test]
    fn a_finished_run_says_so() {
        let mut v = view(ViewMode::Overlay);
        v.finished = Some(true);
        v.finished_for = Some(std::time::Duration::from_millis(200));
        let text = draw(&v);
        assert!(text.contains("all done"), "{text}");
        assert!(text.contains("Done: Installing fd"), "{text}");
    }

    #[test]
    fn a_failed_run_puts_a_ghost_where_the_chomper_stopped() {
        let cells = lane(10, Some(0.3), None, 0, true);
        assert!(cells.contains(&Lane::Ghost));
        assert!(!cells.iter().any(|c| matches!(c, Lane::Chomper(_))));
    }

    #[test]
    fn the_overlay_names_the_run_and_offers_the_terminal() {
        let mut v = view(ViewMode::Overlay);
        let mut t = crate::txn::progress::ProgressTracker::new();
        t.observe("Packages (2) fd-1 ripgrep-1");
        t.observe(":: Processing package changes...");
        t.observe("(1/2) installing fd     [###] 100%");
        v.progress = t.snapshot();
        let text = draw(&v);
        assert!(text.contains("Installing fd"), "{text}");
        assert!(text.contains("installing"), "{text}");
        assert!(text.contains("(1/2)"), "{text}");
        assert!(text.contains("2 packages"), "{text}");
        assert!(text.contains("show terminal"), "{text}");
        assert!(
            !text.contains("sudo pacman"),
            "the raw command stays hidden: {text}"
        );
    }

    #[test]
    fn the_confirm_card_shows_pacmans_summary_and_keys() {
        let mut v = view(ViewMode::Overlay);
        v.prompt = Some(Prompt::Confirm {
            question: "Proceed with installation? [Y/n]".to_string(),
            default_yes: true,
            summary: vec!["Packages (1) fd-10.2.0-1".to_string()],
            keys_only: false,
        });
        let text = draw(&v);
        assert!(text.contains("pacman asks"), "{text}");
        assert!(text.contains("Packages (1) fd-10.2.0-1"), "{text}");
        assert!(text.contains("Proceed with installation?"), "{text}");
        assert!(text.contains("yes (default)"), "{text}");
    }

    #[test]
    fn the_password_card_shows_only_pellets() {
        let mut v = view(ViewMode::Overlay);
        v.prompt = Some(Prompt::Password {
            text: "[pacpad] password for richie:".to_string(),
        });
        v.password_len = 4;
        let text = draw(&v);
        assert!(text.contains("Password for richie"), "{text}");
        assert!(text.contains("●●●●"), "{text}");
    }

    #[test]
    fn the_provider_card_marks_the_highlighted_option() {
        let mut v = view(ViewMode::Overlay);
        v.prompt = Some(Prompt::Choice {
            question: "There are 2 providers available for java-runtime:".to_string(),
            options: vec![
                (1, "jre-openjdk".to_string()),
                (2, "jre21-openjdk".to_string()),
            ],
            default: 1,
        });
        v.choice_index = 1;
        let text = draw(&v);
        let row = text.lines().find(|l| l.contains("jre21-openjdk")).unwrap();
        assert!(row.contains("ᗧ"), "{row}");
    }

    #[test]
    fn the_terminal_view_offers_the_animation_and_scrolling() {
        let mut v = view(ViewMode::Terminal);
        v.scroll = 12;
        let text = draw(&v);
        assert!(text.contains("Running: sudo pacman -S fd"), "{text}");
        assert!(text.contains("F2"), "{text}");
        assert!(text.contains("12 lines back"), "{text}");
    }

    #[test]
    fn a_failure_points_at_its_log() {
        let mut v = view(ViewMode::Terminal);
        v.finished = Some(false);
        v.log_path = Some("/tmp/x.log".to_string());
        let text = draw(&v);
        assert!(text.contains("Failed:"), "{text}");
        assert!(text.contains("log: /tmp/x.log"), "{text}");
    }
}
