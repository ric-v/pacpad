//! Reads a transaction's raw pty output as text lines and turns
//! pacman's (and yay's) own status lines into a phase and a progress
//! fraction for the overlay to draw.
//!
//! Two pure pieces, both fed straight from the pty reader thread:
//! - [`LineSplitter`] strips terminal escape sequences and splits the
//!   byte stream into lines. A carriage return ends a *draft* of the
//!   current line (pacman redraws its download bars that way); only a
//!   newline ends a line for good, which is what the log file keeps.
//! - [`ProgressTracker`] watches those lines for the messages pacman
//!   prints at each step (`:: Synchronizing package databases...`,
//!   `(3/7) installing foo`, ...) and keeps the furthest point reached.
//!
//! Matching is on pacman's English messages, which is why the overlay
//! spawns transactions with `LC_MESSAGES=C` by default. In another
//! language nothing here matches, the phase stays "working" and the
//! chomper simply walks back and forth.

/// One piece of text the splitter produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineEvent {
    pub text: String,
    /// `true` when a newline ended it: the line is done and belongs in
    /// the log. `false` for a carriage-return draft that will be
    /// overwritten.
    pub complete: bool,
}

#[derive(Default)]
pub struct LineSplitter {
    buf: Vec<u8>,
    esc: EscState,
    /// A carriage return was just seen: if a newline follows it is a
    /// plain CRLF line end (what a pty turns every `\n` into); anything
    /// else means the line is being redrawn.
    after_cr: bool,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum EscState {
    #[default]
    Text,
    /// Just saw ESC.
    Esc,
    /// Inside `ESC [ ...`, until a final byte in `@`..=`~`.
    Csi,
    /// Inside `ESC ] ...`, until BEL or `ESC \`.
    Osc,
    /// Saw ESC inside an OSC: a `\` ends it.
    OscEsc,
}

impl LineSplitter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<LineEvent> {
        let mut out = Vec::new();
        for &b in bytes {
            if self.after_cr && self.esc == EscState::Text && b != b'\r' {
                self.after_cr = false;
                if b != b'\n' && !self.buf.is_empty() {
                    out.push(self.take(false));
                }
            }
            match self.esc {
                EscState::Text => match b {
                    0x1b => self.esc = EscState::Esc,
                    b'\n' => out.push(self.take(true)),
                    b'\r' => self.after_cr = true,
                    0x08 => {
                        self.buf.pop();
                    }
                    b'\t' => self.buf.push(b' '),
                    b if b < 0x20 || b == 0x7f => {}
                    b => self.buf.push(b),
                },
                EscState::Esc => {
                    self.esc = match b {
                        b'[' => EscState::Csi,
                        b']' => EscState::Osc,
                        _ => EscState::Text,
                    }
                }
                EscState::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        self.esc = EscState::Text;
                    }
                }
                EscState::Osc => match b {
                    0x07 => self.esc = EscState::Text,
                    0x1b => self.esc = EscState::OscEsc,
                    _ => {}
                },
                EscState::OscEsc => self.esc = EscState::Text,
            }
        }
        out
    }

    fn take(&mut self, complete: bool) -> LineEvent {
        let text = String::from_utf8_lossy(&self.buf).trim_end().to_string();
        self.buf.clear();
        LineEvent { text, complete }
    }
}

/// Where the transaction is. Ordered: the tracker never moves backwards
/// except into [`Phase::Building`], which an AUR helper can enter
/// between its own pacman runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Working,
    Syncing,
    Resolving,
    Downloading,
    Checking,
    Applying,
    Hooks,
    Building,
}

/// A copy of the tracker's state for the overlay to draw.
#[derive(Debug, Clone, PartialEq)]
pub struct ProgressSnapshot {
    pub phase: Phase,
    /// Short words for the phase line: "downloading", "installing", ...
    pub label: String,
    /// The package or step the phase is on, if pacman named one.
    pub item: Option<String>,
    /// `(n, m)` from pacman's `(n/m)` counters, for the current phase.
    pub step: Option<(u32, u32)>,
    /// Packages in the transaction, from pacman's `Packages (N)` line.
    pub packages: Option<u32>,
    /// 0.0..=1.0, or `None` while it can't be known (an AUR build).
    pub fraction: Option<f32>,
    /// The newest non-empty line, for a dim "last line" under the scene.
    pub last_line: String,
    /// Lines that start with `error:`.
    pub errors: Vec<String>,
}

pub struct ProgressTracker {
    phase: Phase,
    label: String,
    item: Option<String>,
    step: Option<(u32, u32)>,
    packages: Option<u32>,
    downloads_done: u32,
    downloads_seen: Vec<String>,
    best: f32,
    last_line: String,
    errors: Vec<String>,
}

impl Default for ProgressTracker {
    fn default() -> Self {
        ProgressTracker {
            phase: Phase::Working,
            label: "starting".to_string(),
            item: None,
            step: None,
            packages: None,
            downloads_done: 0,
            downloads_seen: Vec::new(),
            best: 0.0,
            last_line: String::new(),
            errors: Vec::new(),
        }
    }
}

/// Where each phase starts and ends on the 0..1 progress bar.
fn span(phase: Phase) -> (f32, f32) {
    match phase {
        Phase::Working => (0.0, 0.02),
        Phase::Syncing => (0.02, 0.08),
        Phase::Resolving => (0.08, 0.12),
        Phase::Downloading => (0.12, 0.45),
        Phase::Checking => (0.45, 0.55),
        Phase::Applying => (0.55, 0.95),
        Phase::Hooks => (0.95, 1.0),
        Phase::Building => (0.0, 1.0),
    }
}

impl ProgressTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        self.last_line = line.to_string();

        if let Some(rest) = line.strip_prefix("error:") {
            self.errors.push(rest.trim().to_string());
            return;
        }

        // yay / makepkg
        if let Some(rest) = line.strip_prefix("==> Making package:") {
            let name = rest.split_whitespace().next().map(str::to_string);
            self.enter(Phase::Building, "building", name, None);
            return;
        }
        if line.starts_with("==> Starting build()") || line.starts_with("==> Starting package()") {
            self.enter_keep_item(Phase::Building, "building");
            return;
        }
        if line.starts_with("==> Finished making:") {
            self.enter_keep_item(Phase::Building, "packaged");
            return;
        }

        if let Some(n) = packages_count(line) {
            self.packages = Some(n);
            return;
        }

        if line.starts_with(":: Synchronizing package databases") {
            self.enter(Phase::Syncing, "syncing databases", None, None);
            return;
        }
        if line.starts_with(":: Starting full system upgrade")
            || line == "resolving dependencies..."
        {
            self.enter(Phase::Resolving, "resolving dependencies", None, None);
            return;
        }
        if line == "looking for conflicting packages..." {
            self.enter(Phase::Resolving, "looking for conflicts", None, None);
            return;
        }
        if line.starts_with(":: Retrieving packages") || line.starts_with(":: Retrieving") {
            self.enter(Phase::Downloading, "downloading", None, None);
            return;
        }
        if line.starts_with(":: Processing package changes") {
            self.enter(Phase::Applying, "applying changes", None, None);
            return;
        }
        if line.starts_with(":: Running pre-transaction hooks")
            || line.starts_with(":: Running post-transaction hooks")
        {
            self.enter(Phase::Hooks, "running hooks", None, None);
            return;
        }

        if let Some((n, m, rest)) = counter(line) {
            let (phase, label, item) = classify_step(rest);
            match phase {
                Some(Phase::Hooks) if self.phase == Phase::Hooks => {
                    self.label = label.to_string();
                    self.item = item;
                    self.step = Some((n, m));
                    self.bump();
                }
                Some(p) => self.enter(p, label, item, Some((n, m))),
                // A counter line pacman didn't use a known verb for:
                // keep the phase, update the count.
                None => {
                    self.step = Some((n, m));
                    self.bump();
                }
            }
            return;
        }

        // A download progress line: "name  1.2 MiB  3.4 MiB/s 00:01 [###] 42%"
        if self.phase <= Phase::Downloading {
            if let Some((name, pct)) = download_line(line) {
                if self.phase < Phase::Downloading {
                    self.enter(Phase::Downloading, "downloading", None, None);
                }
                self.item = Some(name.clone());
                if pct >= 100 && !self.downloads_seen.contains(&name) {
                    self.downloads_seen.push(name);
                    self.downloads_done += 1;
                }
                self.bump_download(pct);
            }
        }
    }

    fn enter(&mut self, phase: Phase, label: &str, item: Option<String>, step: Option<(u32, u32)>) {
        // Never step back to an earlier phase: a second pacman run
        // inside an AUR helper would otherwise make the bar jump left.
        if phase < self.phase && self.phase != Phase::Building {
            return;
        }
        self.phase = phase;
        self.label = label.to_string();
        self.item = item;
        self.step = step;
        self.bump();
    }

    fn enter_keep_item(&mut self, phase: Phase, label: &str) {
        let item = self.item.clone();
        self.enter(phase, label, item, None);
    }

    fn bump(&mut self) {
        if self.phase == Phase::Building {
            return;
        }
        let (lo, hi) = span(self.phase);
        let within = match self.step {
            Some((n, m)) if m > 0 => n.min(m) as f32 / m as f32,
            _ => 0.0,
        };
        self.best = self.best.max(lo + (hi - lo) * within);
    }

    fn bump_download(&mut self, pct: u32) {
        let (lo, hi) = span(Phase::Downloading);
        let within = match self.packages {
            Some(total) if total > 0 => {
                let done = self.downloads_done.min(total) as f32;
                let partial = if pct < 100 { pct as f32 / 100.0 } else { 0.0 };
                ((done + partial) / total as f32).min(1.0)
            }
            _ => pct.min(100) as f32 / 100.0,
        };
        self.best = self.best.max(lo + (hi - lo) * within);
    }

    /// Marks the run as finished: a successful run always ends with the
    /// bar full, whatever pacman printed.
    pub fn finish(&mut self, success: bool) {
        if success {
            self.best = 1.0;
            self.label = "done".to_string();
            if self.phase == Phase::Building {
                self.phase = Phase::Hooks;
            }
        } else {
            self.label = "failed".to_string();
        }
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            phase: self.phase,
            label: self.label.clone(),
            item: self.item.clone(),
            step: self.step,
            packages: self.packages,
            fraction: (self.phase != Phase::Building).then_some(self.best),
            last_line: self.last_line.clone(),
            errors: self.errors.clone(),
        }
    }
}

/// `Packages (3) a-1 b-2 c-3` or `Package (1) ...` -> 3.
fn packages_count(line: &str) -> Option<u32> {
    let rest = line
        .strip_prefix("Packages (")
        .or_else(|| line.strip_prefix("Package ("))?;
    let end = rest.find(')')?;
    rest[..end].trim().parse().ok()
}

/// `( 3/12) installing foo` -> (3, 12, "installing foo").
fn counter(line: &str) -> Option<(u32, u32, &str)> {
    let rest = line.strip_prefix('(')?;
    let close = rest.find(')')?;
    let (n, m) = rest[..close].split_once('/')?;
    let n = n.trim().parse().ok()?;
    let m = m.trim().parse().ok()?;
    Some((n, m, rest[close + 1..].trim()))
}

fn classify_step(rest: &str) -> (Option<Phase>, &'static str, Option<String>) {
    let mut words = rest.split_whitespace();
    let verb = words.next().unwrap_or("");
    let item = || {
        words
            .clone()
            .next()
            .map(|s| s.trim_end_matches("...").to_string())
    };
    match verb {
        "installing" => (Some(Phase::Applying), "installing", item()),
        "upgrading" => (Some(Phase::Applying), "upgrading", item()),
        "reinstalling" => (Some(Phase::Applying), "reinstalling", item()),
        "downgrading" => (Some(Phase::Applying), "downgrading", item()),
        "removing" => (Some(Phase::Applying), "removing", item()),
        "checking" => {
            let label = if rest.contains("keyring") {
                "checking keys"
            } else if rest.contains("integrity") {
                "checking integrity"
            } else if rest.contains("conflicts") {
                "checking file conflicts"
            } else if rest.contains("disk space") {
                "checking disk space"
            } else {
                "checking"
            };
            (Some(Phase::Checking), label, None)
        }
        "loading" => (Some(Phase::Checking), "loading packages", None),
        _ => {
            // Hook descriptions are free text ("Arming ConditionNeedsUpdate...").
            (
                Some(Phase::Hooks),
                "running hooks",
                Some(rest.trim_end_matches("...").to_string()),
            )
        }
    }
}

/// A pacman download bar line ends in `NN%`; its first word is the file.
fn download_line(line: &str) -> Option<(String, u32)> {
    let last = line.split_whitespace().last()?;
    let pct: u32 = last.strip_suffix('%')?.parse().ok()?;
    let name = line.split_whitespace().next()?.to_string();
    if name.starts_with('(') || name.starts_with("::") {
        return None;
    }
    Some((name, pct))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(t: &mut ProgressTracker, s: &mut LineSplitter, bytes: &[u8]) {
        for ev in s.push(bytes) {
            t.observe(&ev.text);
        }
    }

    #[test]
    fn splitter_strips_colours_and_cursor_moves() {
        let mut s = LineSplitter::new();
        let evs = s.push(b"\x1b[1m\x1b[34m::\x1b[0m Synchronizing\x1b[K\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].text, ":: Synchronizing");
        assert!(evs[0].complete);
    }

    #[test]
    fn splitter_reports_carriage_return_redraws_as_drafts() {
        let mut s = LineSplitter::new();
        let evs = s.push(b" foo  10%\r foo  50%\r foo 100%\n");
        assert_eq!(evs.len(), 3);
        assert!(!evs[0].complete && !evs[1].complete);
        assert_eq!(evs[2].text, " foo 100%");
        assert!(evs[2].complete);
    }

    #[test]
    fn splitter_treats_crlf_as_a_plain_line_end() {
        let mut s = LineSplitter::new();
        let evs = s.push(b"one\r\ntwo\r\n");
        assert_eq!(
            evs,
            vec![
                LineEvent {
                    text: "one".into(),
                    complete: true
                },
                LineEvent {
                    text: "two".into(),
                    complete: true
                },
            ]
        );
    }

    #[test]
    fn splitter_keeps_utf8_split_across_reads() {
        let mut s = LineSplitter::new();
        let bytes = "größe\n".as_bytes();
        assert!(s.push(&bytes[..3]).is_empty());
        let evs = s.push(&bytes[3..]);
        assert_eq!(evs[0].text, "größe");
    }

    #[test]
    fn splitter_drops_osc_titles() {
        let mut s = LineSplitter::new();
        let evs = s.push(b"\x1b]0;yay\x07hello\n");
        assert_eq!(evs[0].text, "hello");
    }

    const INSTALL: &str = "resolving dependencies...\n\
looking for conflicting packages...\n\
\n\
Packages (2) fd-10.2.0-1  ripgrep-15.2.0-1\n\
\n\
Total Download Size:   2.10 MiB\n\
\n\
:: Proceed with installation? [Y/n] y\n\
:: Retrieving packages...\n\
 fd-10.2.0-1-x86_64 downloading...\r fd-10.2.0-1-x86_64   1.2 MiB  2.0 MiB/s 00:01 [######] 100%\n\
 ripgrep-15.2.0-1-x86_64   900 KiB  2.0 MiB/s 00:01 [###---]  50%\r ripgrep-15.2.0-1-x86_64   1.8 MiB  2.0 MiB/s 00:01 [######] 100%\n\
(2/2) checking keys in keyring                     [######] 100%\n\
(2/2) checking package integrity                   [######] 100%\n\
(2/2) loading package files                        [######] 100%\n\
(2/2) checking for file conflicts                  [######] 100%\n\
(2/2) checking available disk space                [######] 100%\n\
:: Processing package changes...\n\
(1/2) installing fd                                [######] 100%\n\
(2/2) installing ripgrep                           [######] 100%\n\
:: Running post-transaction hooks...\n\
(1/1) Arming ConditionNeedsUpdate...\n";

    #[test]
    fn a_full_install_walks_every_phase_and_ends_full() {
        let mut t = ProgressTracker::new();
        let mut s = LineSplitter::new();
        let mut last = 0.0;
        for line in INSTALL.split_inclusive('\n') {
            feed(&mut t, &mut s, line.as_bytes());
            let f = t.snapshot().fraction.unwrap();
            assert!(f >= last, "progress went backwards at {line:?}");
            last = f;
        }
        let snap = t.snapshot();
        assert_eq!(snap.packages, Some(2));
        assert_eq!(snap.phase, Phase::Hooks);
        assert!((snap.fraction.unwrap() - 1.0).abs() < 1e-6);
        assert!(snap.errors.is_empty());
    }

    #[test]
    fn installing_names_the_package_and_counts() {
        let mut t = ProgressTracker::new();
        t.observe(":: Processing package changes...");
        t.observe("(1/3) installing fd                [###] 100%");
        let snap = t.snapshot();
        assert_eq!(snap.phase, Phase::Applying);
        assert_eq!(snap.label, "installing");
        assert_eq!(snap.item.as_deref(), Some("fd"));
        assert_eq!(snap.step, Some((1, 3)));
        let f = snap.fraction.unwrap();
        assert!(f > 0.55 && f < 0.95, "{f}");
    }

    #[test]
    fn removal_counts_through_the_apply_phase() {
        let mut t = ProgressTracker::new();
        t.observe("(1/1) removing cowsay                [###] 100%");
        assert_eq!(t.snapshot().label, "removing");
        assert_eq!(t.snapshot().item.as_deref(), Some("cowsay"));
    }

    #[test]
    fn download_percent_moves_the_bar_within_its_phase() {
        let mut t = ProgressTracker::new();
        t.observe("Packages (1) big-1.0-1");
        t.observe(":: Retrieving packages...");
        t.observe(" big-1.0-1-x86_64  10 MiB  5 MiB/s 00:02 [##----] 30%");
        let f30 = t.snapshot().fraction.unwrap();
        t.observe(" big-1.0-1-x86_64  20 MiB  5 MiB/s 00:01 [####--] 70%");
        let f70 = t.snapshot().fraction.unwrap();
        assert!(f70 > f30);
        assert_eq!(t.snapshot().item.as_deref(), Some("big-1.0-1-x86_64"));
    }

    #[test]
    fn errors_are_collected() {
        let mut t = ProgressTracker::new();
        t.observe("error: target not found: nope");
        assert_eq!(
            t.snapshot().errors,
            vec!["target not found: nope".to_string()]
        );
    }

    #[test]
    fn aur_builds_have_no_known_fraction() {
        let mut t = ProgressTracker::new();
        t.observe("==> Making package: yay 12.4.2-1 (Wed 10 Dec 2026)");
        let snap = t.snapshot();
        assert_eq!(snap.phase, Phase::Building);
        assert_eq!(snap.item.as_deref(), Some("yay"));
        assert_eq!(snap.fraction, None);
        t.observe("==> Starting build()...");
        assert_eq!(t.snapshot().item.as_deref(), Some("yay"));
    }

    #[test]
    fn a_second_pacman_run_after_a_build_starts_counting_again() {
        let mut t = ProgressTracker::new();
        t.observe("==> Making package: yay 12.4.2-1");
        t.observe(":: Processing package changes...");
        assert_eq!(t.snapshot().phase, Phase::Applying);
        assert!(t.snapshot().fraction.is_some());
    }

    #[test]
    fn finish_fills_the_bar_on_success() {
        let mut t = ProgressTracker::new();
        t.observe("resolving dependencies...");
        t.finish(true);
        assert_eq!(t.snapshot().fraction, Some(1.0));
        assert_eq!(t.snapshot().label, "done");
    }

    #[test]
    fn unknown_language_output_stays_in_working() {
        let mut t = ProgressTracker::new();
        t.observe(":: Synchronisation des bases de données de paquets...");
        assert_eq!(t.snapshot().phase, Phase::Working);
    }
}
