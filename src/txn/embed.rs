//! The embedded terminal: runs a package-transaction command on a
//! pseudo-terminal pacpad itself owns, instead of leaving pacpad's own
//! screen the way an earlier version of this project did.
//!
//! This is what makes `sudo`'s password prompt, pacman's provider/
//! conflict/`.pacnew` prompts, and yay's PKGBUILD-review prompt all
//! keep working correctly: the child gets a *real* pty (not a pipe),
//! so it never knows it isn't talking to a real terminal -- pacpad
//! just relays raw keystrokes into it (see `encode_key`) and parses
//! its output (via the `vt100` crate) into a plain grid snapshot
//! (`RunningView`) for `ui::running` to render inside pacpad's own
//! frame.
//!
//! Reading happens on a dedicated background thread (a pty read blocks
//! until output arrives, which the main render loop can't afford to
//! do) that feeds bytes straight into a shared, mutex-guarded
//! `vt100::Parser`; the main loop only ever takes a cheap read lock to
//! copy out a snapshot once per frame. Writing (forwarding the user's
//! keystrokes) happens directly on the main thread, since a pty write
//! is never expected to block for meaningfully long.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

use super::plan::PlannedCommand;
use super::progress::{self, LineSplitter, ProgressSnapshot, ProgressTracker};
use super::prompt::{self, Prompt};

/// How long the child may sit silent, cursor parked after some text,
/// before the overlay assumes it is waiting for the person and shows
/// the real terminal. Download bars redraw several times a second, so
/// a healthy transaction never trips it.
pub const STALL_AFTER: Duration = Duration::from_millis(1500);

/// How long a finished, successful run stays on its last overlay frame
/// before pacpad returns to the lists on its own.
pub const SUCCESS_LINGER: Duration = Duration::from_millis(2200);

/// Like `STALL_AFTER`, for a child that has hidden the cursor (a picker
/// drawn by `gum` or `fzf`). Longer, since a hidden cursor alone says
/// less about whether it's waiting.
pub const STALL_HIDDEN: Duration = Duration::from_millis(4000);

/// How long after the person's last keypress in the terminal view the
/// overlay may come back on its own.
pub const RETURN_AFTER: Duration = Duration::from_millis(1500);

/// Lines of history kept for the terminal view's scrollback.
const SCROLLBACK: usize = 5000;

/// What the running pane shows: the animated overlay, or the real
/// terminal grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Overlay,
    Terminal,
}

/// A plain-data snapshot of the embedded terminal -- deliberately as
/// ratatui-agnostic as every other piece of `AppState` (see
/// `app/state.rs`'s own module docs): `ui::running` is the only place
/// that turns this into styled `Line`s.
pub struct RunningView {
    pub title: String,
    /// What the overlay calls the run: "Installing 2 packages".
    pub label: String,
    pub rows: Vec<Vec<TermCell>>,
    /// `(row, col)` within the grid, or `None` while the child has
    /// hidden the cursor (as `less` does, for instance) or the view is
    /// scrolled back.
    pub cursor: Option<(u16, u16)>,
    /// `None` while still running; `Some(true)` / `Some(false)` once
    /// the child has exited, for success/failure.
    pub finished: Option<bool>,
    pub mode: ViewMode,
    /// Whether this run can show the overlay at all (`F2` toggles back
    /// to it from the terminal).
    pub overlay_available: bool,
    pub progress: ProgressSnapshot,
    /// What the child is waiting for, if anything.
    pub prompt: Option<Prompt>,
    /// Characters typed into the native password card so far (only the
    /// count is kept; the characters themselves go straight to the pty).
    pub password_len: usize,
    /// Highlighted row in the native provider picker.
    pub choice_index: usize,
    /// Lines scrolled back in the terminal view; 0 = live.
    pub scroll: usize,
    pub log_path: Option<String>,
    /// How long ago the run finished, for the finish animation.
    pub finished_for: Option<Duration>,
}

#[derive(Clone)]
pub struct TermCell {
    pub ch: char,
    pub fg: CellColor,
    pub bg: CellColor,
    pub bold: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl TermCell {
    fn blank() -> Self {
        TermCell {
            ch: ' ',
            fg: CellColor::Default,
            bg: CellColor::Default,
            bold: false,
            underline: false,
            inverse: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CellColor {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

fn convert_color(c: vt100::Color) -> CellColor {
    match c {
        vt100::Color::Default => CellColor::Default,
        vt100::Color::Idx(i) => CellColor::Indexed(i),
        vt100::Color::Rgb(r, g, b) => CellColor::Rgb(r, g, b),
    }
}

/// How a run is spawned and shown.
#[derive(Default)]
pub struct SpawnOptions {
    /// Start on the animated overlay instead of the raw terminal.
    pub overlay: bool,
    /// Run with `LC_MESSAGES=C` so pacman's prompts and progress lines
    /// are recognisable. Only applied together with `overlay`.
    pub english: bool,
    /// What the overlay calls the run; empty = the command line.
    pub label: String,
    /// Where finished output lines are written, already opened.
    pub log: Option<(File, PathBuf)>,
}

/// What the main loop should do after a key went to the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOutcome {
    Handled,
    /// The run is over and the person is done looking: close the pane.
    Close,
}

/// Everything the reader thread writes and the main loop reads.
struct Shared {
    parser: vt100::Parser,
    splitter: LineSplitter,
    progress: ProgressTracker,
    log: Option<File>,
    last_output: Instant,
    bytes: u64,
}

pub struct PtySession {
    child: Box<dyn Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    shared: Arc<Mutex<Shared>>,
    title: String,
    label: String,
    log_path: Option<PathBuf>,
    /// Cached once observed: some backends only report a `Child`'s
    /// exit status once, so a later `poll_exit` must keep returning
    /// the same answer rather than asking again.
    finished: Option<bool>,
    finished_at: Option<Instant>,
    /// The child's exit, once seen, before `finished` is declared.
    exit_status: Option<(bool, Instant)>,
    mode: ViewMode,
    overlay_available: bool,
    prompt: Option<Prompt>,
    password_len: usize,
    choice_index: usize,
    scroll: usize,
    /// Output byte count when the person last chose the overlay over
    /// the terminal: no automatic switch back to the terminal until
    /// something new is printed, so the two never fight.
    dismissed_at: Option<u64>,
    /// Output byte count when the overlay stepped aside on its own, so
    /// it can come back once there's new output.
    auto_terminal_at: Option<u64>,
    /// The person pressed `l`: leave them on the terminal.
    user_chose_terminal: bool,
    last_key_at: Option<Instant>,
    failure_shown: bool,
    success_shown: bool,
    // Never read again after spawn -- kept only so the thread isn't
    // detached (and thus doesn't outlive `PtySession` in spirit, even
    // though it exits on its own once the child closes its end of the
    // pty).
    _reader_thread: std::thread::JoinHandle<()>,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    match shared.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    }
}

impl PtySession {
    /// Spawns `cmd` on a fresh pty sized `rows` x `cols` -- callers
    /// size this to match the pane they're about to render it into,
    /// so the child never wraps output at the wrong width.
    pub fn spawn(
        cmd: &PlannedCommand,
        rows: u16,
        cols: u16,
        opts: SpawnOptions,
    ) -> anyhow::Result<Self> {
        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let mut builder = CommandBuilder::new(&cmd.program);
        builder.args(&cmd.args);
        // Recognisable in any language, and inherited by the sudo calls
        // an AUR helper makes on its own.
        builder.env("SUDO_PROMPT", prompt::SUDO_PROMPT);
        if opts.overlay && opts.english {
            builder.env("LC_MESSAGES", "C");
        }

        let child = pair.slave.spawn_command(builder)?;
        // The child now holds its own copy of the slave fd; dropping
        // ours is what lets the master's reader see EOF when the
        // child exits, instead of the pty staying open forever
        // because pacpad itself still has the slave open too.
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;

        let (log, log_path) = match opts.log {
            Some((mut file, path)) => {
                let _ = writeln!(file, "$ {}", cmd.display);
                (Some(file), Some(path))
            }
            None => (None, None),
        };

        let shared = Arc::new(Mutex::new(Shared {
            parser: vt100::Parser::new(rows, cols, SCROLLBACK),
            splitter: LineSplitter::new(),
            progress: ProgressTracker::new(),
            log,
            last_output: Instant::now(),
            bytes: 0,
        }));

        let reader_shared = Arc::clone(&shared);
        let reader_thread = std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        let Ok(mut guard) = reader_shared.lock() else {
                            break;
                        };
                        let sh = &mut *guard;
                        sh.parser.process(&buf[..n]);
                        sh.last_output = Instant::now();
                        sh.bytes += n as u64;
                        for line in sh.splitter.push(&buf[..n]) {
                            sh.progress.observe(&line.text);
                            if line.complete {
                                if let Some(log) = sh.log.as_mut() {
                                    let _ = writeln!(log, "{}", line.text);
                                }
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        });

        let label = if opts.label.is_empty() {
            cmd.display.clone()
        } else {
            opts.label
        };

        Ok(PtySession {
            child,
            writer,
            master: pair.master,
            shared,
            title: cmd.display.clone(),
            label,
            log_path,
            finished: None,
            finished_at: None,
            exit_status: None,
            mode: if opts.overlay {
                ViewMode::Overlay
            } else {
                ViewMode::Terminal
            },
            overlay_available: opts.overlay,
            prompt: None,
            password_len: 0,
            choice_index: 0,
            scroll: 0,
            dismissed_at: None,
            auto_terminal_at: None,
            user_chose_terminal: false,
            last_key_at: None,
            failure_shown: false,
            success_shown: false,
            _reader_thread: reader_thread,
        })
    }

    /// Non-blocking. Returns the child's outcome once it has actually
    /// exited; `None` while still running.
    pub fn poll_exit(&mut self) -> Option<bool> {
        if self.finished.is_none() {
            if self.exit_status.is_none() {
                if let Ok(Some(status)) = self.child.try_wait() {
                    self.exit_status = Some((status.success(), Instant::now()));
                }
            }
            // The child can exit before the reader thread has drained
            // its last output. Wait for the reader to see EOF, or a
            // short grace period in case something the child started
            // still holds the pty open.
            if let Some((ok, at)) = self.exit_status {
                let drained =
                    self._reader_thread.is_finished() || at.elapsed() >= Duration::from_millis(500);
                if drained {
                    self.finished = Some(ok);
                    self.finished_at = Some(Instant::now());
                    let mut sh = lock(&self.shared);
                    sh.progress.finish(ok);
                    if let Some(log) = sh.log.as_mut() {
                        let _ = writeln!(log, "-- {}", if ok { "finished" } else { "failed" });
                    }
                }
            }
        }
        self.finished
    }

    /// Once per frame: notices the exit, reads what the child is
    /// waiting for, and steps the overlay aside when it has to.
    pub fn update(&mut self, now: Instant) {
        self.poll_exit();

        let (lines, cursor, alt_screen, last_output, bytes) = {
            let mut guard = lock(&self.shared);
            let sh = &mut *guard;
            let screen = sh.parser.screen();
            let (_, cols) = screen.size();
            let lines: Vec<String> = screen.rows(0, cols).collect();
            let cursor = (!screen.hide_cursor()).then(|| screen.cursor_position());
            let alt = screen.alternate_screen();
            // pacman redraws its download bars in place, several lines
            // at once, so its `Total (n/m)` line is read off the screen
            // as it stands rather than from the byte stream.
            if let Some(total) = lines.iter().rev().find_map(|l| progress::parse_total(l)) {
                sh.progress.observe_total(&total);
            }
            (lines, cursor, alt, sh.last_output, sh.bytes)
        };

        let detected = if self.finished.is_none() {
            prompt::detect(&lines, cursor)
        } else {
            None
        };
        if detected != self.prompt {
            self.password_len = 0;
            self.choice_index = match &detected {
                Some(Prompt::Choice {
                    options, default, ..
                }) => options.iter().position(|(n, _)| n == default).unwrap_or(0),
                _ => 0,
            };
            self.prompt = detected;
        }

        match self.finished {
            Some(false) if !self.failure_shown => {
                self.failure_shown = true;
                self.mode = ViewMode::Terminal;
            }
            // A success always ends on the overlay's finish, wherever
            // the run was being watched from.
            Some(true) if self.overlay_available && !self.success_shown => {
                self.success_shown = true;
                self.mode = ViewMode::Overlay;
                self.scroll = 0;
            }
            _ => {}
        }
        if self.finished.is_some() {
            return;
        }

        let silent_for = now.saturating_duration_since(last_output);
        match self.mode {
            ViewMode::Overlay => {
                let suppressed = self.dismissed_at == Some(bytes);
                let parked = matches!(cursor, Some((_, c)) if c > 0);
                let needs_terminal = alt_screen
                    || match &self.prompt {
                        Some(p) => !p.is_native(),
                        None => {
                            (silent_for >= STALL_AFTER && parked)
                                || (silent_for >= STALL_HIDDEN && cursor.is_none())
                        }
                    };
                if needs_terminal && !suppressed {
                    self.mode = ViewMode::Terminal;
                    self.auto_terminal_at = Some(bytes);
                }
            }
            ViewMode::Terminal => {
                // Handed over for a prompt: once it's answered and the
                // child is printing again, go back to the animation.
                // Never while a full-screen program (an editor, a pager)
                // is up, or while the person is still typing.
                let typing = self
                    .last_key_at
                    .is_some_and(|t| now.saturating_duration_since(t) < RETURN_AFTER);
                let flowing = silent_for < Duration::from_millis(300);
                let moved_on = self.auto_terminal_at.is_some_and(|b| bytes > b);
                if moved_on && flowing && !typing && !alt_screen && self.prompt.is_none() {
                    self.mode = ViewMode::Overlay;
                    self.auto_terminal_at = None;
                    self.scroll = 0;
                }
            }
        }
    }

    /// A successful run closes itself after its finish has played,
    /// unless the person chose to watch the terminal.
    pub fn should_auto_close(&self, now: Instant) -> bool {
        self.finished == Some(true)
            && self.mode == ViewMode::Overlay
            && !self.user_chose_terminal
            && self
                .finished_at
                .is_some_and(|t| now.saturating_duration_since(t) >= SUCCESS_LINGER)
    }

    #[cfg(test)]
    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    /// Routes one key press: to pacpad's own controls (the view
    /// toggle, scrolling, a native prompt card) or on to the child.
    pub fn handle_key(&mut self, key: &KeyEvent) -> KeyOutcome {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // Scrolling and the view toggle work the same while running
        // and after the run, so a failure's log can be read in full.
        if self.mode == ViewMode::Terminal {
            match key.code {
                KeyCode::PageUp if shift => {
                    self.scroll = self.scroll.saturating_add(10);
                    return KeyOutcome::Handled;
                }
                KeyCode::PageDown if shift => {
                    self.scroll = self.scroll.saturating_sub(10);
                    return KeyOutcome::Handled;
                }
                KeyCode::F(2) if self.overlay_available => {
                    self.mode = ViewMode::Overlay;
                    self.scroll = 0;
                    self.dismissed_at = Some(lock(&self.shared).bytes);
                    self.user_chose_terminal = false;
                    self.auto_terminal_at = None;
                    return KeyOutcome::Handled;
                }
                _ => {}
            }
        } else if matches!(key.code, KeyCode::Char('l') | KeyCode::Char('L'))
            && !ctrl
            && !matches!(self.prompt, Some(Prompt::Password { .. }))
        {
            self.mode = ViewMode::Terminal;
            self.user_chose_terminal = true;
            self.auto_terminal_at = None;
            return KeyOutcome::Handled;
        }

        if self.finished.is_some() {
            return KeyOutcome::Close;
        }

        if self.mode == ViewMode::Terminal {
            self.scroll = 0;
            self.last_key_at = Some(Instant::now());
            self.write_input(&encode_key(key));
            return KeyOutcome::Handled;
        }

        // The overlay.
        if ctrl && key.code == KeyCode::Char('c') {
            self.write_input(&[0x03]);
            return KeyOutcome::Handled;
        }
        match self.prompt.clone() {
            Some(Prompt::Password { .. }) => match key.code {
                KeyCode::Esc => self.show_terminal_by_choice(),
                KeyCode::Enter => {
                    self.password_len = 0;
                    self.write_input(b"\r");
                }
                KeyCode::Backspace => {
                    self.password_len = self.password_len.saturating_sub(1);
                    self.write_input(&[0x7f]);
                }
                KeyCode::Char(c) if !ctrl => {
                    self.password_len += 1;
                    self.write_input(c.to_string().as_bytes());
                }
                _ => {}
            },
            // A gum picker acts on the bare key; a pacman question
            // reads a line.
            Some(Prompt::Confirm { keys_only, .. }) => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.write_input(if keys_only { b"y" } else { b"y\r" })
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.write_input(if keys_only { b"n" } else { b"n\r" })
                }
                KeyCode::Enter => self.write_input(b"\r"),
                KeyCode::Esc => self.show_terminal_by_choice(),
                _ => {}
            },
            Some(Prompt::Choice { options, .. }) => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.choice_index = self.choice_index.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if self.choice_index + 1 < options.len() {
                        self.choice_index += 1;
                    }
                }
                KeyCode::Char(c) if c.is_ascii_digit() => {
                    let n = c.to_digit(10).unwrap_or(0);
                    if let Some(i) = options.iter().position(|(o, _)| *o == n) {
                        self.choice_index = i;
                    }
                }
                KeyCode::Enter => {
                    if let Some((n, _)) = options.get(self.choice_index) {
                        self.write_input(format!("{n}\r").as_bytes());
                    }
                }
                KeyCode::Esc => self.show_terminal_by_choice(),
                _ => {}
            },
            Some(Prompt::Other { .. }) | None => {}
        }
        KeyOutcome::Handled
    }

    fn show_terminal_by_choice(&mut self) {
        self.mode = ViewMode::Terminal;
        self.user_chose_terminal = true;
        self.auto_terminal_at = None;
    }

    /// Forwards raw bytes to the child's stdin -- see `encode_key` for
    /// how a keypress becomes these bytes. Best-effort: a write
    /// failing (e.g. the child already closed its end) isn't a reason
    /// to error the whole session out from under the render loop.
    pub fn write_input(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    /// Propagates a real terminal resize to both the pty (so the
    /// child's own `SIGWINCH` handling sees it) and the parser (so
    /// snapshots immediately reflect the new dimensions rather than
    /// waiting for the child to redraw).
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        lock(&self.shared).parser.screen_mut().set_size(rows, cols);
    }

    /// A cheap, self-contained copy of the current state -- see the
    /// module docs for why this (and not the `vt100::Parser` itself)
    /// is what `AppState` holds.
    pub fn snapshot(&mut self) -> RunningView {
        let mut guard = lock(&self.shared);
        let sh = &mut *guard;
        let progress = sh.progress.snapshot();

        sh.parser.screen_mut().set_scrollback(self.scroll);
        // The parser clamps to the history it actually has.
        self.scroll = sh.parser.screen().scrollback();
        let screen = sh.parser.screen();
        let (rows, cols) = screen.size();

        let mut grid = Vec::with_capacity(rows as usize);
        for r in 0..rows {
            let mut row = Vec::with_capacity(cols as usize);
            for c in 0..cols {
                row.push(match screen.cell(r, c) {
                    Some(cell) => TermCell {
                        ch: cell.contents().chars().next().unwrap_or(' '),
                        fg: convert_color(cell.fgcolor()),
                        bg: convert_color(cell.bgcolor()),
                        bold: cell.bold(),
                        underline: cell.underline(),
                        inverse: cell.inverse(),
                    },
                    None => TermCell::blank(),
                });
            }
            grid.push(row);
        }

        let cursor = (self.scroll == 0 && !screen.hide_cursor()).then(|| screen.cursor_position());
        sh.parser.screen_mut().set_scrollback(0);

        RunningView {
            title: self.title.clone(),
            label: self.label.clone(),
            rows: grid,
            cursor,
            finished: self.finished,
            mode: self.mode,
            overlay_available: self.overlay_available,
            progress,
            prompt: self.prompt.clone(),
            password_len: self.password_len,
            choice_index: self.choice_index,
            scroll: self.scroll,
            log_path: self.log_path.as_deref().map(display_path),
            finished_for: self.finished_at.map(|t| t.elapsed()),
        }
    }
}

/// A path for showing on screen, with the home directory as `~`.
fn display_path(path: &std::path::Path) -> String {
    let shown = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && shown.starts_with(&home) => {
            format!("~{}", &shown[home.len()..])
        }
        _ => shown,
    }
}

/// Encodes a key event back into the raw bytes a real terminal would
/// have sent -- the inverse of what crossterm's own key-event decoding
/// does, needed because the embedded child (sudo, pacman, yay, less)
/// reads raw bytes, not `KeyEvent`s. Covers the subset those programs
/// actually rely on: printable text, line editing (Enter/Backspace/
/// Tab/Esc), arrow/navigation keys (for `less` and shell line editing),
/// and Ctrl+letter control codes (Ctrl+C to interrupt the child,
/// Ctrl+D for EOF, ...). Anything outside that returns an empty vec
/// rather than guessing.
pub fn encode_key(key: &KeyEvent) -> Vec<u8> {
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        if let KeyCode::Char(c) = key.code {
            let lower = c.to_ascii_lowercase();
            if lower.is_ascii_lowercase() {
                return vec![(lower as u8) - b'a' + 1];
            }
        }
    }

    match key.code {
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => b"\x1b[A".to_vec(),
        KeyCode::Down => b"\x1b[B".to_vec(),
        KeyCode::Right => b"\x1b[C".to_vec(),
        KeyCode::Left => b"\x1b[D".to_vec(),
        KeyCode::Home => b"\x1b[H".to_vec(),
        KeyCode::End => b"\x1b[F".to_vec(),
        KeyCode::PageUp => b"\x1b[5~".to_vec(),
        KeyCode::PageDown => b"\x1b[6~".to_vec(),
        KeyCode::Delete => b"\x1b[3~".to_vec(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn key_mod(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn printable_chars_encode_as_their_own_utf8_bytes() {
        assert_eq!(encode_key(&key(KeyCode::Char('a'))), b"a");
        assert_eq!(encode_key(&key(KeyCode::Char('Z'))), b"Z");
        assert_eq!(encode_key(&key(KeyCode::Char('é'))), "é".as_bytes());
    }

    #[test]
    fn control_letters_encode_as_the_matching_control_code() {
        assert_eq!(
            encode_key(&key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            vec![0x03],
            "Ctrl+C must reach the child so it can interrupt itself"
        );
        assert_eq!(
            encode_key(&key_mod(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            vec![0x04]
        );
        assert_eq!(
            encode_key(&key_mod(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            vec![0x01]
        );
    }

    #[test]
    fn editing_and_navigation_keys_use_their_standard_escape_sequences() {
        assert_eq!(encode_key(&key(KeyCode::Enter)), vec![b'\r']);
        assert_eq!(encode_key(&key(KeyCode::Backspace)), vec![0x7f]);
        assert_eq!(encode_key(&key(KeyCode::Tab)), vec![b'\t']);
        assert_eq!(encode_key(&key(KeyCode::Esc)), vec![0x1b]);
        assert_eq!(encode_key(&key(KeyCode::Up)), b"\x1b[A");
        assert_eq!(encode_key(&key(KeyCode::Down)), b"\x1b[B");
        assert_eq!(encode_key(&key(KeyCode::Left)), b"\x1b[D");
        assert_eq!(encode_key(&key(KeyCode::Right)), b"\x1b[C");
    }

    #[test]
    fn unmapped_keys_produce_nothing_rather_than_a_guess() {
        assert!(encode_key(&key(KeyCode::F(5))).is_empty());
    }

    fn trivial(program: &str, args: &[&str]) -> PlannedCommand {
        PlannedCommand {
            program: program.to_string(),
            args: args.iter().map(|s| s.to_string()).collect(),
            display: format!("{program} {}", args.join(" ")),
        }
    }

    /// Polls `f` until it returns `Some`, or panics after a generous
    /// timeout -- the reader thread updates the shared parser
    /// asynchronously, so a snapshot immediately after spawn can
    /// legitimately still be empty.
    fn wait_for<T>(mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out waiting for condition");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_real_child_s_output_shows_up_in_the_snapshot() {
        let mut session = PtySession::spawn(
            &trivial("/bin/sh", &["-c", "printf hello"]),
            24,
            80,
            SpawnOptions::default(),
        )
        .expect("spawn");

        wait_for(|| {
            let view = session.snapshot();
            let text: String = view.rows[0].iter().map(|c| c.ch).collect();
            text.contains("hello").then_some(())
        });

        wait_for(|| session.poll_exit());
        assert_eq!(session.snapshot().finished, Some(true));
    }

    #[test]
    fn a_nonzero_exit_is_reported_as_a_failure() {
        let mut session = PtySession::spawn(
            &trivial("/bin/sh", &["-c", "exit 7"]),
            24,
            80,
            SpawnOptions::default(),
        )
        .expect("spawn");
        let outcome = wait_for(|| session.poll_exit());
        assert!(!outcome);
    }

    #[test]
    fn keystrokes_written_in_reach_the_child_s_stdin() {
        // `cat` echoes stdin back to stdout; feeding it a line proves
        // `write_input` actually reaches the child rather than being
        // silently dropped.
        let mut session =
            PtySession::spawn(&trivial("/bin/cat", &[]), 24, 80, SpawnOptions::default())
                .expect("spawn");
        session.write_input(b"marco\r");

        wait_for(|| {
            let view = session.snapshot();
            let text: String = view
                .rows
                .iter()
                .flat_map(|r| r.iter().map(|c| c.ch))
                .collect();
            text.contains("marco").then_some(())
        });

        // `cat` only exits on EOF (Ctrl+D), not after one line.
        session.write_input(&[0x04]);
        wait_for(|| session.poll_exit());
    }

    fn overlay() -> SpawnOptions {
        SpawnOptions {
            overlay: true,
            english: true,
            label: "Testing".to_string(),
            log: None,
        }
    }

    /// Calls `update` until `f` holds, for prompts that appear once the
    /// child has printed them.
    fn settle(session: &mut PtySession, mut f: impl FnMut(&PtySession) -> bool) {
        wait_for(|| {
            session.update(Instant::now());
            f(session).then_some(())
        });
    }

    fn screen_text(session: &mut PtySession) -> String {
        session
            .snapshot()
            .rows
            .iter()
            .flat_map(|r| r.iter().map(|c| c.ch).chain(std::iter::once('\n')))
            .collect()
    }

    #[test]
    fn a_sudo_style_prompt_gets_the_native_password_card() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "printf '[pacpad] password for me: '; read x; echo \"got $x\"",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| {
            matches!(s.prompt, Some(Prompt::Password { .. }))
        });
        assert_eq!(session.mode(), ViewMode::Overlay);

        for c in ['a', 'b'] {
            session.handle_key(&key(KeyCode::Char(c)));
        }
        assert_eq!(session.snapshot().password_len, 2);
        session.handle_key(&key(KeyCode::Enter));
        wait_for(|| screen_text(&mut session).contains("got ab").then_some(()));
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn proceed_with_installation_is_answered_from_the_card() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "printf 'Packages (1) fd-1\\n\\n:: Proceed with installation? [Y/n] '; read a; echo \"ans=$a\"",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| {
            matches!(s.prompt, Some(Prompt::Confirm { .. }))
        });
        if let Some(Prompt::Confirm { summary, .. }) = &session.prompt {
            assert_eq!(summary[0], "Packages (1) fd-1");
        }
        session.handle_key(&key(KeyCode::Char('y')));
        wait_for(|| screen_text(&mut session).contains("ans=y").then_some(()));
        settle(&mut session, |s| s.finished == Some(true));
        assert_eq!(session.mode(), ViewMode::Overlay);
        assert_eq!(session.snapshot().progress.fraction, Some(1.0));
    }

    #[test]
    fn an_unknown_question_hands_over_the_terminal() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &["-c", "printf ':: Replace a with b? [Y/n] '; read a"],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| s.mode() == ViewMode::Terminal);
        session.write_input(b"n\r");
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn a_silent_child_waiting_after_text_falls_back_to_the_terminal() {
        let mut session = PtySession::spawn(
            &trivial("/bin/sh", &["-c", "printf 'something odd> '; read a"]),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        wait_for(|| screen_text(&mut session).contains("odd>").then_some(()));
        session.update(Instant::now());
        assert_eq!(session.mode(), ViewMode::Overlay, "not stalled yet");
        session.update(Instant::now() + STALL_AFTER * 2);
        assert_eq!(session.mode(), ViewMode::Terminal);

        // F2 brings the overlay back, and it stays until new output.
        session.handle_key(&key(KeyCode::F(2)));
        session.update(Instant::now() + STALL_AFTER * 2);
        assert_eq!(session.mode(), ViewMode::Overlay);

        session.write_input(b"x\r");
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn l_shows_the_terminal_and_a_failure_switches_to_it() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "sleep 0.3; echo 'error: target not found: nope'; exit 1",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        session.handle_key(&key(KeyCode::Char('l')));
        assert_eq!(session.mode(), ViewMode::Terminal);
        session.handle_key(&key(KeyCode::F(2)));
        assert_eq!(session.mode(), ViewMode::Overlay);

        settle(&mut session, |s| s.finished == Some(false));
        assert_eq!(session.mode(), ViewMode::Terminal);
        let view = session.snapshot();
        assert_eq!(
            view.progress.errors,
            vec!["target not found: nope".to_string()]
        );
        // Scrolling is still ours after the run; any other key closes.
        assert_eq!(
            session.handle_key(&key_mod(KeyCode::PageUp, KeyModifiers::SHIFT)),
            KeyOutcome::Handled
        );
        assert_eq!(
            session.handle_key(&key(KeyCode::Char('q'))),
            KeyOutcome::Close
        );
    }

    #[test]
    fn finished_lines_are_written_to_the_log() {
        let dir = std::env::temp_dir().join(format!("pacpad-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("run.log");
        let file = File::create(&path).unwrap();
        let mut session = PtySession::spawn(
            &trivial("/bin/sh", &["-c", "printf '\\033[1mbold\\033[0m line\\n'"]),
            24,
            80,
            SpawnOptions {
                log: Some((file, path.clone())),
                ..overlay()
            },
        )
        .expect("spawn");
        settle(&mut session, |s| s.finished.is_some());
        drop(session);
        let log = std::fs::read_to_string(&path).unwrap();
        assert!(log.contains("bold line"), "{log}");
        assert!(log.contains("-- finished"), "{log}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn success_on_the_overlay_closes_itself_after_a_beat() {
        let mut session =
            PtySession::spawn(&trivial("/bin/sh", &["-c", "true"]), 24, 80, overlay())
                .expect("spawn");
        settle(&mut session, |s| s.finished == Some(true));
        assert!(!session.should_auto_close(Instant::now()));
        assert!(session.should_auto_close(Instant::now() + SUCCESS_LINGER * 2));
    }

    #[test]
    fn a_gum_style_yes_no_is_answered_with_a_bare_key() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "stty -icanon -echo; printf '\\033[?25lReboot now?\\n\\n  Yes    No  '; \
                     c=$(dd bs=1 count=1 2>/dev/null); printf '\\033[?25h\\ngot=%s\\n' \"$c\"",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| {
            matches!(
                s.prompt,
                Some(Prompt::Confirm {
                    keys_only: true,
                    ..
                })
            )
        });
        session.handle_key(&key(KeyCode::Char('n')));
        wait_for(|| screen_text(&mut session).contains("got=n").then_some(()));
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn the_overlay_returns_once_a_handed_over_prompt_is_answered() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "printf ':: Replace a with b? [Y/n] '; read a; i=0; \
                     while [ $i -lt 60 ]; do echo line $i; i=$((i+1)); sleep 0.05; done",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| s.mode() == ViewMode::Terminal);
        session.write_input(b"y\r");
        settle(&mut session, |s| s.mode() == ViewMode::Overlay);
        session.write_input(&[0x03]);
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn a_full_screen_program_gets_the_terminal_and_keeps_it() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &["-c", "printf '\\033[?1049h'; i=0; while [ $i -lt 20 ]; do echo x; i=$((i+1)); sleep 0.05; done; sleep 1"],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| s.mode() == ViewMode::Terminal);
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(50));
            session.update(Instant::now());
            assert_eq!(session.mode(), ViewMode::Terminal);
        }
        session.write_input(&[0x03]);
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn pacmans_total_line_is_read_off_the_screen() {
        let mut session = PtySession::spawn(
            &trivial(
                "/bin/sh",
                &[
                    "-c",
                    "echo ':: Retrieving packages...'; \
                     printf 'Total (3/8)  10.0 MiB  1.0 MiB/s 00:10 [--c o o] 40%%\\n'; sleep 1",
                ],
            ),
            24,
            80,
            overlay(),
        )
        .expect("spawn");
        settle(&mut session, |s| {
            lock(&s.shared)
                .progress
                .snapshot()
                .stats
                .is_some_and(|st| st.contains("3/8 files"))
        });
        wait_for(|| session.poll_exit());
    }

    #[test]
    fn a_success_watched_on_the_terminal_ends_on_the_overlay_but_stays_open() {
        let mut session =
            PtySession::spawn(&trivial("/bin/sh", &["-c", "sleep 0.3"]), 24, 80, overlay())
                .expect("spawn");
        session.handle_key(&key(KeyCode::Char('l')));
        assert_eq!(session.mode(), ViewMode::Terminal);
        settle(&mut session, |s| s.finished == Some(true));
        assert_eq!(session.mode(), ViewMode::Overlay);
        assert!(!session.should_auto_close(Instant::now() + SUCCESS_LINGER * 2));
    }
}
