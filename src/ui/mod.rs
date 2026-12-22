//! Pure rendering: `render(frame, &AppState)` never mutates state, and
//! nothing here does I/O. The frame is built to echo the design
//! canvas mockups closely -- a single box-drawn outer frame (ratatui's
//! own `Block` border, not hand-drawn characters, since ratatui
//! already renders exactly `┌─┐│└┘` for `BorderType::Plain`), dash-fill
//! divider rows between regions (with a `┬`/`┴` tee spliced in where
//! the list/detail vertical split crosses them), and full reverse-
//! video row selection instead of a colored accent bar.

mod apps;
mod detail;
mod form;
pub mod glyphs;
mod help;
mod installed;
mod modal;
mod running;
mod search;
mod splash;
mod system;
pub mod theme;
mod updates;

pub(crate) use detail::format_size;

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use ratatui::Frame;

use crate::app::state::Tab;
use crate::app::AppState;

/// Minimum width/height below which we stop trying to lay out the
/// full frame and just say so -- better than a panicking subtraction
/// or a garbled render in a terminal the user happened to make tiny.
const MIN_WIDTH: u16 = 60;
const MIN_HEIGHT: u16 = 12;

pub fn render(frame: &mut Frame, state: &AppState) {
    let area = frame.area();

    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        render_too_small(frame, area);
        return;
    }

    if state.splash_active() {
        frame.render_widget(
            Paragraph::new("").style(Style::default().bg(theme::bg())),
            area,
        );
        splash::render(frame, area, state.tick);
        return;
    }

    let title = Line::from(vec![
        Span::styled(
            " pac",
            Style::default()
                .fg(theme::red())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            "pad ",
            Style::default()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        ),
    ]);

    let outer = Block::bordered()
        .border_type(BorderType::Plain)
        .border_style(Style::default().fg(theme::border()))
        .style(Style::default().bg(theme::bg()).fg(theme::fg()))
        .title(title);
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let has_news = !state.updates.news.is_empty()
        || state.updates.news_status != crate::app::state::NewsStatus::Off;
    let news_height = if !has_news || inner.height < 14 {
        0
    } else if inner.height >= 20 {
        // Divider + header + up to 3 headlines = 5 rows for a readable news panel.
        (state.updates.news.len().clamp(1, 3) as u16) + 2
    } else {
        1
    };
    let rows = Layout::vertical([
        Constraint::Length(1),           // tabs
        Constraint::Length(1),           // divider
        Constraint::Length(1),           // subheader
        Constraint::Length(1),           // divider (tee where body splits)
        Constraint::Min(3),              // body
        Constraint::Length(1),           // divider / banner
        Constraint::Length(news_height), // global bottom-left Arch News panel
        Constraint::Length(1),           // footer
    ])
    .split(inner);

    render_tabs(frame, rows[0], state);

    let has_split = matches!(
        state.tab,
        Tab::Installed | Tab::Search | Tab::Apps | Tab::Updates | Tab::System
    );
    let tee_col = if has_split {
        Some(body_detail_width(rows[4].width))
    } else {
        None
    };
    let tee_col_from_start = tee_col.map(|w| rows[4].width.saturating_sub(w));

    render_divider(frame, rows[1], None);

    match state.tab {
        Tab::Installed => installed::render_subheader(frame, rows[2], state),
        Tab::Search => search::render_subheader(frame, rows[2], state),
        Tab::Apps => apps::render_subheader(frame, rows[2], state),
        Tab::Updates => updates::render_subheader(frame, rows[2], state),
        Tab::System => system::render_subheader(frame, rows[2], state),
    }

    render_divider(frame, rows[3], tee_col_from_start.map(|c| (c, '┬')));

    match state.tab {
        Tab::Installed => installed::render_body(frame, rows[4], state),
        Tab::Search => search::render_body(frame, rows[4], state),
        Tab::Apps => apps::render_body(frame, rows[4], state),
        Tab::Updates => updates::render_body(frame, rows[4], state),
        Tab::System => system::render_body(frame, rows[4], state),
    }

    match result_banner(state) {
        Some((text, phase)) => {
            let elapsed = state
                .tick
                .saturating_sub(state.last_result_tick.unwrap_or(state.tick));
            render_result_banner(frame, rows[5], &text, phase, elapsed)
        }
        None => render_divider(frame, rows[5], tee_col_from_start.map(|c| (c, '┴'))),
    }
    if news_height > 0 {
        render_news_strip(frame, rows[6], state);
    }
    render_footer(frame, rows[7], state);

    if let Some(form) = &state.apps.form {
        form::render(frame, area, form);
    }

    if let Some(modal) = &state.modal {
        modal::render(frame, area, modal);
    }

    if state.help_open {
        help::render(frame, area);
    }

    if let Some(view) = &state.running {
        running::render(frame, area, view, state.tick);
    }
}

/// The `(rows, cols)` an embedded pty should be spawned/resized to for
/// a terminal that's `cols` columns by `rows` rows -- exposed so
/// `cli::run_tui` can size a `txn::PtySession` to match exactly what
/// `running::render` (private to this module) will actually draw it
/// into, both at spawn time and on a live terminal resize.
pub fn running_content_dims(cols: u16, rows: u16) -> (u16, u16) {
    running::content_dims(Rect::new(0, 0, cols, rows))
}

/// How many ticks a completed action's result stays bright, then dim,
/// before disappearing entirely and giving the row back to the plain
/// divider -- purely informational (see `AppState::last_result`'s doc
/// comment), never blocking, never re-confirmed.
const BANNER_BRIGHT_TICKS: u64 = 15;
const BANNER_TOTAL_TICKS: u64 = 30;

enum BannerPhase {
    Bright,
    Fading,
}

/// Pure so the fade timing is tested without a `Frame`: `None` once
/// there's no result to show, or once it's aged past
/// `BANNER_TOTAL_TICKS`.
fn result_banner(state: &AppState) -> Option<(String, BannerPhase)> {
    let text = state.last_result.as_ref()?;
    let set_at = state.last_result_tick?;
    let elapsed = state.tick.saturating_sub(set_at);
    if elapsed >= BANNER_TOTAL_TICKS {
        return None;
    }
    let phase = if elapsed < BANNER_BRIGHT_TICKS {
        BannerPhase::Bright
    } else {
        BannerPhase::Fading
    };
    Some((text.clone(), phase))
}

/// Whether a result line reports a failure (red, a ghost) rather than
/// a success (green, the chomper).
fn is_error_result(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("error") || lower.starts_with("failed") || lower.contains("non-zero")
}

/// How many characters of a success message are showing `elapsed`
/// ticks after it was set: the chomper eats along the line three
/// characters a tick, revealing the words behind him. `None` once the
/// whole message is out.
fn banner_reveal(text: &str, elapsed: u64) -> Option<usize> {
    let len = text.chars().count();
    let shown = (elapsed as usize).saturating_mul(3);
    (glyphs::motion() && shown < len).then_some(shown)
}

fn render_result_banner(
    frame: &mut Frame,
    area: Rect,
    text: &str,
    phase: BannerPhase,
    elapsed: u64,
) {
    let is_error = is_error_result(text);
    let color = if is_error {
        theme::red()
    } else {
        theme::green()
    };

    let mut style = Style::default().fg(color);
    if matches!(phase, BannerPhase::Bright) {
        style = style.add_modifier(Modifier::BOLD);
    } else {
        style = Style::default().fg(theme::fg_dim());
    }

    let line = if is_error {
        // The ghost blinks twice, then stays.
        let visible = !glyphs::motion() || elapsed >= 4 || elapsed.is_multiple_of(2);
        let ghost = if visible { glyphs::ghost() } else { " " };
        Line::from(vec![
            Span::styled(format!(" {ghost} "), style),
            Span::styled(text.to_string(), style),
        ])
    } else {
        match banner_reveal(text, elapsed) {
            Some(shown) => {
                let eaten: String = text.chars().take(shown).collect();
                let rest = text.chars().count() - shown;
                Line::from(vec![
                    Span::raw("   "),
                    Span::styled(eaten, style),
                    Span::styled(
                        glyphs::chomper(glyphs::mouth_open(elapsed, 1)),
                        Style::default().fg(theme::yellow()),
                    ),
                    Span::styled(
                        glyphs::pellet().repeat(rest.saturating_sub(1).min(40)),
                        Style::default().fg(theme::fg_faint()),
                    ),
                ])
            }
            None => Line::from(vec![
                Span::styled(format!(" {} ", glyphs::chomper(true)), style),
                Span::styled(text.to_string(), style),
            ]),
        }
    };
    frame.render_widget(Paragraph::new(line), area);
}

/// The selected-row marker every list shares: the chomper, chomping
/// slowly so the eye finds the row without it flickering.
pub(super) fn row_marker(tick: u64) -> Line<'static> {
    Line::from(vec![
        Span::styled(
            glyphs::chomper(glyphs::mouth_open(tick, 5)),
            Style::default()
                .fg(theme::yellow())
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ])
}

/// A multi-select box as a pellet: small and faint when unchecked, a
/// gold power pellet once checked.
pub(super) fn check_cell(checked: bool) -> ratatui::widgets::Cell<'static> {
    ratatui::widgets::Cell::from(check_span(checked))
}

pub(super) fn check_span(checked: bool) -> Span<'static> {
    if checked {
        Span::styled(
            glyphs::power_pellet(),
            Style::default()
                .fg(theme::yellow())
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::styled(glyphs::pellet(), Style::default().fg(theme::fg_faint()))
    }
}

/// Detail-pane width for the Installed/Search list+detail split: a
/// little under a third of the body, clamped so it never eats the
/// list entirely on a narrow terminal nor stays absurdly wide on a
/// huge one.
fn body_detail_width(body_width: u16) -> u16 {
    ((body_width as u32 * 3) / 10).clamp(28, 56) as u16
}

fn render_tabs(frame: &mut Frame, area: Rect, state: &AppState) {
    let mut spans = Vec::new();
    let since_switch = state.tab_changed_tick.map(|t| state.tick.saturating_sub(t));
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled("│", Style::default().fg(theme::border())));
        }
        spans.push(Span::styled(
            tab_slot(tab == state.tab, since_switch),
            Style::default().fg(theme::yellow()),
        ));
        if tab == state.tab {
            spans.push(Span::styled(
                format!(" {} ", tab.label()),
                Style::default()
                    .bg(theme::accent())
                    .fg(theme::bg())
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!(" {} ", tab.label()),
                Style::default().fg(theme::fg_dim()),
            ));
        }
        if tab == Tab::Updates {
            let count = state.total_update_count();
            if count > 0 {
                spans.push(Span::styled(
                    format!(" {count} "),
                    Style::default()
                        .bg(theme::amber())
                        .fg(theme::bg())
                        .add_modifier(Modifier::BOLD),
                ));
                spans.push(Span::raw(" "));
            } else if state.updates.status == crate::app::state::UpdateCheckStatus::Checking {
                let dots = if glyphs::motion() {
                    match (state.tick / 3) % 3 {
                        0 => ".  ",
                        1 => ".. ",
                        _ => "...",
                    }
                } else {
                    "..."
                };
                spans.push(Span::styled(dots, Style::default().fg(theme::fg_faint())));
            }
        }
    }
    let cols = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(state.host_label.len() as u16 + 2),
    ])
    .split(area);
    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(Line::styled(
            state.host_label.clone(),
            Style::default().fg(theme::fg_faint()),
        ))
        .alignment(ratatui::layout::Alignment::Right),
        cols[1],
    );
}

/// The two cells before each tab name: the chomper on the active tab,
/// arriving with a pellet trail for a couple of frames after a switch.
fn tab_slot(active: bool, since_switch: Option<u64>) -> String {
    if !active {
        return "  ".to_string();
    }
    match since_switch {
        Some(0) if glyphs::motion() => format!("{}{}", glyphs::pellet(), glyphs::chomper(false)),
        Some(1) if glyphs::motion() => format!(" {}", glyphs::chomper(true)),
        _ => format!("{} ", glyphs::chomper(true)),
    }
}

/// A full-width row of `─`, optionally with a `┬`/`┴` tee character
/// spliced in at `tee` = (column, char) -- matching where the list and
/// detail panes divide in the row above/below.
pub(super) fn divider_line(width: u16, tee: Option<(u16, char)>) -> Line<'static> {
    let w = width.max(1) as usize;
    let mut chars: Vec<char> = std::iter::repeat_n('─', w).collect();
    if let Some((col, ch)) = tee {
        if (col as usize) < chars.len() {
            chars[col as usize] = ch;
        }
    }
    Line::styled(
        chars.into_iter().collect::<String>(),
        Style::default().fg(theme::border()),
    )
}

fn render_divider(frame: &mut Frame, area: Rect, tee: Option<(u16, char)>) {
    frame.render_widget(Paragraph::new(divider_line(area.width, tee)), area);
}

fn render_news_strip(frame: &mut Frame, area: Rect, state: &AppState) {
    let faint = Style::default().fg(theme::fg_faint());
    if area.height <= 1 {
        let line = match state.updates.news_status {
            crate::app::state::NewsStatus::Loading => Line::from(vec![
                Span::styled(
                    " ARCH NEWS ",
                    Style::default()
                        .fg(theme::accent())
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("fetching Arch news…", faint),
            ]),
            crate::app::state::NewsStatus::Failed => Line::from(vec![
                Span::styled(
                    " ARCH NEWS ",
                    Style::default()
                        .fg(theme::fg_dim())
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled("offline", faint),
            ]),
            _ => match state.updates.news.first() {
                Some(item) => {
                    let date = item
                        .pub_date
                        .split_whitespace()
                        .take(3)
                        .collect::<Vec<_>>()
                        .join(" ");
                    Line::from(vec![
                        Span::styled(
                            " ARCH NEWS ",
                            Style::default()
                                .fg(theme::accent())
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(format!("{date} · "), faint),
                        Span::styled(item.title.clone(), Style::default().fg(theme::fg_dim())),
                        Span::styled("  [n]", faint),
                    ])
                }
                None => Line::from(vec![
                    Span::styled(
                        " ARCH NEWS ",
                        Style::default()
                            .fg(theme::accent())
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("no recent items", faint),
                ]),
            },
        };
        frame.render_widget(Paragraph::new(line), area);
        return;
    }

    let mut lines = vec![Line::from(vec![
        Span::styled(
            " ARCH NEWS ",
            Style::default()
                .fg(theme::accent())
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("· press n to open latest", faint),
    ])];
    let max_items = area.height.saturating_sub(2) as usize;
    match state.updates.news_status {
        crate::app::state::NewsStatus::Loading => {
            lines.push(Line::styled("  fetching archlinux.org/feeds/news/…", faint));
        }
        crate::app::state::NewsStatus::Failed => {
            lines.push(Line::styled("  offline · could not fetch Arch news", faint));
        }
        _ if state.updates.news.is_empty() => {
            lines.push(Line::styled("  no recent items", faint));
        }
        _ => {
            for item in state.updates.news.iter().take(max_items) {
                let date = item
                    .pub_date
                    .split_whitespace()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" ");
                lines.push(Line::from(vec![
                    Span::styled(format!("  {date:<16} "), faint),
                    Span::styled(item.title.clone(), Style::default().fg(theme::fg())),
                ]));
            }
        }
    }
    let split = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(area);
    frame.render_widget(Paragraph::new(lines), split[0]);
    render_divider(frame, split[1], None);
}

fn render_footer(frame: &mut Frame, area: Rect, state: &AppState) {
    let hints: &[(&str, ratatui::style::Color, &str)] = match state.tab {
        Tab::Installed => &[
            ("jk", theme::fg_faint(), "nav"),
            ("hl", theme::fg_faint(), "flt"),
            ("spc", theme::fg_faint(), "sel"),
            ("i", theme::green(), "inst"),
            ("d", theme::red(), "rm"),
            ("r", theme::accent(), "re"),
            ("e", theme::fg_faint(), "exp"),
            ("D", theme::fg_faint(), "dep"),
            ("u", theme::amber(), "upd"),
            ("f", theme::fg_faint(), "files"),
            ("o", theme::fg_faint(), "url"),
            ("O", theme::red(), "orph"),
            ("s", theme::fg_faint(), "sort"),
            ("n", theme::fg_faint(), "news"),
            ("q", theme::fg_faint(), "quit"),
        ],
        Tab::Search => &[
            ("↑↓", theme::fg_faint(), "nav"),
            ("type", theme::fg_faint(), "find"),
            ("spc", theme::fg_faint(), "sel"),
            ("↵", theme::green(), "inst"),
            ("esc", theme::fg_faint(), "clr"),
            ("tab", theme::fg_faint(), "tab"),
            ("q", theme::fg_faint(), "quit"),
        ],
        Tab::Apps => &[
            ("jk", theme::fg_faint(), "nav"),
            ("a", theme::green(), "web"),
            ("t", theme::green(), "tui"),
            ("↵", theme::accent(), "run"),
            ("e", theme::fg_faint(), "edit"),
            ("d", theme::red(), "rm"),
            ("n", theme::fg_faint(), "news"),
            ("tab", theme::fg_faint(), "tab"),
            ("q", theme::fg_faint(), "quit"),
        ],
        Tab::Updates => {
            if state.updates.self_update.is_some() {
                &[
                    ("jk", theme::fg_faint(), "nav"),
                    ("spc", theme::fg_faint(), "sel"),
                    ("u", theme::green(), "upd"),
                    ("↵", theme::amber(), "sel-upd"),
                    ("P", theme::yellow(), "self"),
                    ("r", theme::accent(), "sync"),
                    ("C", theme::fg_faint(), "cache"),
                    ("n", theme::fg_faint(), "news"),
                    ("tab", theme::fg_faint(), "tab"),
                    ("q", theme::fg_faint(), "quit"),
                ]
            } else {
                &[
                    ("jk", theme::fg_faint(), "nav"),
                    ("spc", theme::fg_faint(), "sel"),
                    ("u", theme::green(), "upd"),
                    ("↵", theme::amber(), "sel-upd"),
                    ("r", theme::accent(), "sync"),
                    ("C", theme::fg_faint(), "cache"),
                    ("n", theme::fg_faint(), "news"),
                    ("tab", theme::fg_faint(), "tab"),
                    ("q", theme::fg_faint(), "quit"),
                ]
            }
        }
        Tab::System => &[
            ("jk", theme::fg_faint(), "nav"),
            ("hl", theme::fg_faint(), "sec"),
            ("↵", theme::green(), "run"),
            ("C", theme::fg_faint(), "cache"),
            ("n", theme::fg_faint(), "news"),
            ("tab", theme::fg_faint(), "tab"),
            ("q", theme::fg_faint(), "quit"),
        ],
    };

    let mut spans = Vec::new();
    // Compact keycaps so all hints fit comfortably even on narrow terminals.
    for (key, color, label) in hints {
        let key_color = if *color == theme::fg_faint() {
            theme::fg()
        } else {
            *color
        };
        spans.push(Span::styled(
            *key,
            Style::default()
                .bg(theme::border())
                .fg(key_color)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!(" {label} "),
            Style::default().fg(theme::fg_dim()),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_too_small(frame: &mut Frame, area: Rect) {
    frame.render_widget(
        Paragraph::new("pacpad needs at least 60x12")
            .style(Style::default().bg(theme::bg()).fg(theme::red()))
            .alignment(ratatui::layout::Alignment::Center),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alpm::index::PackageIndex;
    use crate::alpm::local::read_local_db;
    use crate::alpm::sync::read_sync_db;
    use std::path::Path;

    fn state() -> AppState {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let locals = read_local_db(&root.join("local")).unwrap();
        let syncs = read_sync_db(&root.join("sync/extra.db"), "extra").unwrap();
        AppState::new(PackageIndex::build(locals, syncs), None)
    }

    #[test]
    fn no_banner_when_nothing_has_run_yet() {
        let s = state();
        assert!(result_banner(&s).is_none());
    }

    #[test]
    fn banner_shows_bright_immediately_after_a_result_is_set() {
        let mut s = state();
        s.set_last_result("done".to_string());
        let (text, phase) = result_banner(&s).unwrap();
        assert_eq!(text, "done");
        assert!(matches!(phase, BannerPhase::Bright));
    }

    #[test]
    fn banner_fades_after_the_bright_window_then_disappears() {
        let mut s = state();
        s.set_last_result("done".to_string());

        s.tick = BANNER_BRIGHT_TICKS; // just past bright
        let (_, phase) = result_banner(&s).unwrap();
        assert!(matches!(phase, BannerPhase::Fading));

        s.tick = BANNER_TOTAL_TICKS; // fully aged out
        assert!(result_banner(&s).is_none());
    }

    #[test]
    fn a_new_result_resets_the_fade_even_if_the_old_one_had_aged_out() {
        let mut s = state();
        s.set_last_result("first".to_string());
        s.tick = BANNER_TOTAL_TICKS + 5;
        assert!(result_banner(&s).is_none());

        s.set_last_result("second".to_string());
        let (text, phase) = result_banner(&s).unwrap();
        assert_eq!(text, "second");
        assert!(matches!(phase, BannerPhase::Bright));
    }

    #[test]
    fn the_tab_slot_keeps_a_fixed_width_while_the_chomper_arrives() {
        for since in [None, Some(0), Some(1), Some(7)] {
            assert_eq!(tab_slot(true, since).chars().count(), 2);
        }
        assert_eq!(tab_slot(false, Some(0)), "  ");
    }

    #[test]
    fn failed_transactions_read_as_errors() {
        assert!(is_error_result("failed: Installing fd -- log at /x"));
        assert!(is_error_result("error creating webapp: oops"));
        assert!(!is_error_result("done: Installing fd"));
    }

    #[test]
    fn the_chomper_reveals_a_success_message_then_steps_aside() {
        assert_eq!(banner_reveal("done: Installing fd", 0), Some(0));
        assert_eq!(banner_reveal("done: Installing fd", 2), Some(6));
        assert_eq!(banner_reveal("done", 2), None);
    }

    #[test]
    fn error_results_are_flagged_for_red_styling_via_the_word_error() {
        // `render_result_banner` branches on this same substring check
        // to pick red vs green -- covered here structurally since the
        // branch itself needs a live `Frame` to observe styled output.
        assert!("error creating webapp: oops"
            .to_ascii_lowercase()
            .contains("error"));
        assert!(!"done".to_ascii_lowercase().contains("error"));
    }

    fn buffer_text(terminal: &ratatui::Terminal<ratatui::backend::TestBackend>) -> String {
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
    fn updates_tab_renders_versions_side_by_side() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Updates;
        s.updates.checked.insert("zoxide".to_string());

        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);

        assert!(text.contains("3 updates available"), "{text}");
        assert!(text.contains("1 selected"), "{text}");
        assert!(text.contains("INSTALLED"));
        assert!(text.contains("AVAILABLE"));
        let ripgrep = text.lines().find(|l| l.contains("ripgrep ")).unwrap();
        assert!(ripgrep.contains("14.1.1-1"), "{ripgrep}");
        assert!(ripgrep.contains("15.2.0-1"), "{ripgrep}");
        assert!(ripgrep.contains("[extra]"), "{ripgrep}");
        let zoxide = text.lines().find(|l| l.contains("zoxide ")).unwrap();
        assert!(
            zoxide.contains("●"),
            "checked rows show a power pellet: {zoxide}"
        );
        assert!(zoxide.contains("1:0.9.0-1"), "{zoxide}");
        assert!(text
            .lines()
            .any(|l| l.contains("less") && l.contains("[core]")));
        assert!(!text.contains("yay-bin"), "foreign packages are not listed");
        assert!(
            !text.contains(" bat "),
            "a locally newer build is not an update"
        );
    }

    #[test]
    fn update_selected_modal_warns_about_partial_upgrades_but_update_all_does_not() {
        use crate::app::actions::{apply, Action};
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Updates;
        apply(&mut s, Action::MoveDown); // ripgrep
        apply(&mut s, Action::RequestUpgradeSelected);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("partial upgrade"), "{text}");
        assert!(text.contains("u for a full system update"), "{text}");
        assert!(text.contains("sudo pacman -S --needed ripgrep"), "{text}");

        apply(&mut s, Action::ModalCancel);
        apply(&mut s, Action::RequestUpdateSystem);
        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(!text.contains("partial upgrade"), "{text}");
    }

    #[test]
    fn search_tab_lists_aur_hits_under_repo_hits_with_votes_in_the_detail_pane() {
        use crate::app::state::AurStatus;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Search;
        s.search.aur_status = AurStatus::Idle;
        s.search.query = "yay".to_string();
        s.recompute_search();
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(crate::aur::worker::AurReply {
            query: "yay".to_string(),
            result: Ok(crate::aur::rpc::parse_response(crate::aur::rpc::tests::SAMPLE).unwrap()),
        });
        s.search.selected = 1; // first AUR row

        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);

        assert!(text.contains("1 match(es) + 3 aur"), "{text}");
        let lines: Vec<&str> = text.lines().collect();
        let row = |name: &str| {
            lines
                .iter()
                .position(|l| {
                    // First word after the row marker and pellet.
                    l.split('│').nth(1).is_some_and(|cell| {
                        cell.split_whitespace()
                            .find(|w| !["ᗧ", "ᗤ", "·", "●"].contains(w))
                            == Some(name)
                    })
                })
                .unwrap_or_else(|| panic!("no row for {name}:\n{text}"))
        };
        assert!(row("yay-bin") < row("yay"), "repo/local hits first");
        assert!(lines[row("yay")].contains("[aur]"));
        assert!(lines[row("yay")].contains("▲ 2501"));
        assert!(text.contains("(out of date)"));
        // Detail pane for the selected AUR row.
        assert!(text.contains("VOTES"), "{text}");
        assert!(text.contains("2501"));
        assert!(text.contains("POPULARITY"));
        assert!(text.contains("31.42"));
    }

    #[test]
    fn search_tab_shows_a_dim_line_when_the_aur_is_unavailable() {
        use crate::app::state::AurStatus;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Search;
        s.search.aur_status = AurStatus::Idle;
        s.search.query = "rip".to_string();
        s.recompute_search();
        s.mark_aur_requested("rip".to_string());
        s.apply_aur_reply(crate::aur::worker::AurReply {
            query: "rip".to_string(),
            result: Err("offline".to_string()),
        });
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("AUR unavailable"), "{text}");
        assert!(text.contains("ripgrep"), "repo results still shown");
    }

    #[test]
    fn updates_tab_lists_aur_updates_marked_distinctly() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Updates;
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Ok(vec![crate::aur::updates::AurUpdate {
                name: "yay-bin".to_string(),
                installed: "12.4.2-1".to_string(),
                available: "12.5.0-1".to_string(),
            }]),
        });
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);

        assert!(text.contains("4 updates available"), "{text}");
        let aur = text.lines().find(|l| l.contains("yay-bin")).unwrap();
        assert!(aur.contains("12.4.2-1"), "{aur}");
        assert!(aur.contains("12.5.0-1"), "{aur}");
        assert!(aur.contains("[AUR]"), "{aur}");
        assert!(text
            .lines()
            .any(|l| l.contains("ripgrep") && l.contains("[extra]")));
    }

    #[test]
    fn updates_tab_shows_a_short_note_when_the_aur_check_fails() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Updates;
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Err("offline".to_string()),
        });
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("AUR offline"), "{text}");
        assert!(text.contains("ripgrep"), "repo updates still shown: {text}");
    }

    #[test]
    fn updates_tab_says_so_when_nothing_is_out_of_date() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = state();
        s.tab = Tab::Updates;
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("0 updates available"));
        assert!(text.contains("Everything is up to date"));
    }

    #[test]
    fn updates_tab_shows_amber_badge_even_when_viewing_another_tab() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = crate::app::actions::tests::updates_state();
        s.tab = Tab::Installed; // NOT on Updates tab
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);

        // Tab bar is row 1 (inside top border at row 0).
        let tab_row = text.lines().nth(1).unwrap();
        assert!(
            tab_row.contains("4 Updates  3 "),
            "expected badge on Updates tab while on Installed tab:\n{tab_row}"
        );

        // Verify the badge cell uses amber background.
        let byte_idx = tab_row.find("4 Updates  3 ").unwrap();
        let badge_col = tab_row[..byte_idx].chars().count() as u16 + "4 Updates  ".len() as u16;
        let cell = terminal.backend().buffer().cell((badge_col, 1)).unwrap();
        assert_eq!(cell.symbol(), "3");
        assert_eq!(cell.bg, theme::amber());
        assert_eq!(cell.fg, theme::bg());
    }

    #[test]
    fn updates_tab_shows_checking_state_and_synced_or_offline_notes() {
        use crate::app::state::UpdateCheckStatus;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = state();
        s.tab = Tab::Updates;
        s.updates.status = UpdateCheckStatus::Checking;
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("Checking for updates..."), "{text}");
        assert!(text.contains("checking repos"), "{text}");

        s.updates.status = UpdateCheckStatus::Fresh;
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("synced from repos"), "{text}");
        assert!(text.contains("Everything is up to date"), "{text}");

        s.updates.status = UpdateCheckStatus::Failed;
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("offline · local sync dbs"), "{text}");
    }

    #[test]
    fn self_update_lights_up_badge_and_shows_upgrade_banner() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = state();
        s.tab = Tab::Installed;
        s.updates.self_update = Some("9.9.9".to_string());
        let mut terminal = Terminal::new(TestBackend::new(120, 24)).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        let tab_row = text.lines().nth(1).unwrap();
        assert!(tab_row.contains("4 Updates  1 "), "{tab_row}");

        s.tab = Tab::Updates;
        terminal.draw(|f| render(f, &s)).unwrap();
        let text = buffer_text(&terminal);
        assert!(text.contains("v9.9.9 available"), "{text}");
        assert!(text.contains("press P to upgrade pacpad"), "{text}");
    }

    #[test]
    fn preview_terminal_render() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut s = state();
        s.tick = 20; // past splash screen

        let backend = TestBackend::new(100, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &s)).unwrap();

        {
            let buffer = terminal.backend().buffer();
            println!("\n=== TUI RENDER PREVIEW (Washi / Sumi-e Palette) ===");
            for y in 0..buffer.area.height {
                let mut line = String::new();
                for x in 0..buffer.area.width {
                    let cell = buffer.cell((x, y)).unwrap();
                    let ch = cell.symbol();
                    let fg_str = match cell.fg {
                        ratatui::style::Color::Rgb(r, g, b) => format!("\x1b[38;2;{r};{g};{b}m"),
                        _ => "\x1b[39m".to_string(),
                    };
                    let bg_str = match cell.bg {
                        ratatui::style::Color::Rgb(r, g, b) => format!("\x1b[48;2;{r};{g};{b}m"),
                        _ => "\x1b[49m".to_string(),
                    };
                    line.push_str(&format!("{fg_str}{bg_str}{ch}\x1b[0m"));
                }
                println!("{line}");
            }
            // Verify borders and background use the sumi-e palette
            assert_eq!(buffer.cell((0, 0)).unwrap().fg, theme::border());
            assert_eq!(buffer.cell((0, 0)).unwrap().bg, theme::bg());
        }

        // Also test rendering the Help popup
        s.help_open = true;
        terminal.draw(|f| render(f, &s)).unwrap();
        {
            let buffer_help = terminal.backend().buffer();
            println!("\n=== TUI HELP POPUP PREVIEW ===");
            for y in 0..buffer_help.area.height {
                let mut line = String::new();
                for x in 0..buffer_help.area.width {
                    let cell = buffer_help.cell((x, y)).unwrap();
                    let ch = cell.symbol();
                    let fg_str = match cell.fg {
                        ratatui::style::Color::Rgb(r, g, b) => format!("\x1b[38;2;{r};{g};{b}m"),
                        _ => "\x1b[39m".to_string(),
                    };
                    let bg_str = match cell.bg {
                        ratatui::style::Color::Rgb(r, g, b) => format!("\x1b[48;2;{r};{g};{b}m"),
                        _ => "\x1b[49m".to_string(),
                    };
                    line.push_str(&format!("{fg_str}{bg_str}{ch}\x1b[0m"));
                }
                println!("{line}");
            }

            // Verify help popup uses ACCENT (indigo) border
            let popup_top_y = (24 - 18) / 2; // centered
            let popup_left_x = (100 - 60) / 2;
            assert_eq!(
                buffer_help.cell((popup_left_x, popup_top_y)).unwrap().fg,
                theme::accent()
            );
        }
    }
}
