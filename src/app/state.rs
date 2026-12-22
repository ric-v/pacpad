//! Pure application state: no I/O, no ratatui, no crossterm. Every
//! field here is data a test can construct and assert against without
//! a terminal -- matching herdr's own rule that `AppState` is testable
//! without a real runtime underneath it.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use crate::alpm::index::{Counts, PackageEntry, PackageIndex};
use crate::alpm::search;
use crate::aur::rpc::AurPackage;
use crate::aur::worker::AurReply;
use crate::launcher::entry::ManagedEntry;
use crate::launcher::terminal::WindowStyle;
use crate::launcher::{tuiapp::NewTuiApp, webapp::NewWebapp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Installed,
    Search,
    Apps,
    Updates,
    System,
}

impl Tab {
    pub const ALL: [Tab; 5] = [
        Tab::Installed,
        Tab::Search,
        Tab::Apps,
        Tab::Updates,
        Tab::System,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Installed => "1 Installed",
            Tab::Search => "2 Search",
            Tab::Apps => "3 Apps",
            Tab::Updates => "4 Updates",
            Tab::System => "5 System",
        }
    }

    pub fn next(self) -> Tab {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Tab {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn from_digit(d: char) -> Option<Tab> {
        match d {
            '1' => Some(Tab::Installed),
            '2' => Some(Tab::Search),
            '3' => Some(Tab::Apps),
            '4' => Some(Tab::Updates),
            '5' => Some(Tab::System),
            _ => None,
        }
    }
}

/// Sections inside the `5 System` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SystemSection {
    #[default]
    Doctor,
    Cache,
    Pacnew,
    Bundles,
    Tools,
}

impl SystemSection {
    pub const ALL: [SystemSection; 5] = [
        SystemSection::Doctor,
        SystemSection::Cache,
        SystemSection::Pacnew,
        SystemSection::Bundles,
        SystemSection::Tools,
    ];

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let i = Self::ALL.iter().position(|s| *s == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

/// Non-package I/O actions triggered from `5 System`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAction {
    ExportManifest,
    InitConfig,
    RefreshChecks,
}

/// State for the `5 System` maintenance & advanced tools tab.
#[derive(Debug, Clone, Default)]
pub struct SystemState {
    pub section: SystemSection,
    pub selected: usize,
    pub checks: Vec<crate::diagnostics::CheckResult>,
    pub cached_packages: Vec<crate::alpm::cache::CachedPackage>,
    pub pacnew_files: Vec<crate::alpm::pacnew::PacnewFile>,
    pub pending_action: Option<SystemAction>,
}

impl SystemState {
    pub fn len(&self) -> usize {
        match self.section {
            SystemSection::Doctor => self.checks.len(),
            SystemSection::Cache => self.cached_packages.len(),
            SystemSection::Pacnew => self.pacnew_files.len(),
            SystemSection::Bundles => crate::bundles::all().len(),
            SystemSection::Tools => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledFilter {
    All,
    Explicit,
    Dependency,
    Orphan,
    Foreign,
}

impl InstalledFilter {
    const ALL: [InstalledFilter; 5] = [
        InstalledFilter::All,
        InstalledFilter::Explicit,
        InstalledFilter::Dependency,
        InstalledFilter::Orphan,
        InstalledFilter::Foreign,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InstalledFilter::All => "All",
            InstalledFilter::Explicit => "Explicit",
            InstalledFilter::Dependency => "Dependencies",
            InstalledFilter::Orphan => "Orphans",
            InstalledFilter::Foreign => "Foreign (AUR)",
        }
    }

    pub fn next(self) -> InstalledFilter {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> InstalledFilter {
        let i = Self::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Self::ALL[(i + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    fn matches(self, entry: &PackageEntry, required: &HashSet<String>) -> bool {
        match self {
            InstalledFilter::All => entry.is_installed(),
            InstalledFilter::Explicit => {
                matches!(entry.reason(), Some(crate::alpm::InstallReason::Explicit))
            }
            InstalledFilter::Dependency => {
                matches!(entry.reason(), Some(crate::alpm::InstallReason::Dependency))
            }
            InstalledFilter::Orphan => entry.is_orphan(required),
            InstalledFilter::Foreign => entry.is_foreign(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortKey {
    Name,
    Size,
    InstallDate,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "Name",
            SortKey::Size => "Size",
            SortKey::InstallDate => "Install date",
        }
    }
}

pub struct InstalledState {
    pub filter: InstalledFilter,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub selected: usize,
    /// Indices into `AppState::entries` matching the current filter,
    /// in the current sort order. Recomputed whenever the filter,
    /// sort, or underlying entries change -- never mutated in place.
    pub visible: Vec<usize>,
    pub checked: HashSet<String>,
}

pub struct SearchState {
    pub query: String,
    /// (entry index, matched-on-description) pairs, in ranked order.
    pub results: Vec<(usize, bool)>,
    /// Indexes `results` followed by `aur_hits`: a value past the end
    /// of `results` selects an AUR row.
    pub selected: usize,
    pub checked: HashSet<String>,
    pub aur_status: AurStatus,
    /// AUR-only packages for `aur_query`, listed under the repo hits.
    /// Anything already in the index (installed or in a repo) is left
    /// out, since it's already listed above.
    pub aur_hits: Vec<AurPackage>,
    /// The query `aur_status`/`aur_hits` describe (trimmed).
    pub aur_query: String,
    /// `tick` of the last query edit, for debouncing AUR requests.
    pub query_changed_tick: u64,
}

/// Where the Search tab's AUR lookup stands for the current query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AurStatus {
    /// Disabled (`--no-aur`, `aur_search = false`), or never started,
    /// which is what every test state gets.
    Off,
    /// Enabled, nothing requested for this query yet.
    Idle,
    Loading,
    Ready,
    /// Offline, timed out, or the AUR returned an error.
    Unavailable,
}

/// Ticks (90ms each) a query must sit unchanged before it's sent to
/// the AUR, so typing "ripgrep" costs one request, not seven.
pub const AUR_DEBOUNCE_TICKS: u64 = 4;
/// AUR rows shown at most; a broad query matches thousands.
pub const AUR_MAX_HITS: usize = 50;

/// Where the background repo-sync update check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpdateCheckStatus {
    /// Not started (`--no-check`, `check_updates = false`, or test states).
    #[default]
    LocalOnly,
    /// Background `pacman -Sy` into the private cache db is in flight.
    Checking,
    /// Fresh sync databases were fetched and merged into the index.
    Fresh,
    /// Offline, missing `fakeroot`, or sync failed -- showing local sync dbs.
    Failed,
}

/// Where the background AUR info check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AurUpdateStatus {
    /// Not started (`--no-aur`, `aur_search = false`, or test states).
    #[default]
    Off,
    /// Batched AUR info requests are in flight.
    Checking,
    /// AUR info was fetched and compared against installed versions.
    Ready,
    /// The AUR was unreachable or returned an error; repo updates and
    /// any previously known AUR updates remain usable.
    Failed,
}

/// Where the background Arch News RSS check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NewsStatus {
    /// Disabled (`news_check = false`) or not started in tests.
    #[default]
    Off,
    /// Fetch in flight.
    Loading,
    /// Headlines loaded (from cache or network).
    Ready,
    /// Offline or RSS parse failed.
    Failed,
}

/// The Updates tab: every installed repo package whose sync version
/// is newer by `vercmp`, sorted by name, followed by foreign packages
/// with a newer AUR version. Foreign packages are never reported as
/// repo updates -- the sync databases know nothing about AUR versions.
pub struct UpdatesState {
    /// Indices into `AppState::entries`, sorted by name.
    pub visible: Vec<usize>,
    pub selected: usize,
    pub checked: HashSet<String>,
    pub status: UpdateCheckStatus,
    /// Newer AUR versions for installed foreign packages, sorted by name.
    pub aur_updates: Vec<crate::aur::updates::AurUpdate>,
    pub aur_status: AurUpdateStatus,
    /// Newer pacpad version on GitHub Releases (e.g. `"0.2.2"`), if any.
    pub self_update: Option<String>,
    /// Latest Arch Linux News headlines shown on the Updates landing page.
    pub news: Vec<crate::alpm::news::NewsItem>,
    pub news_status: NewsStatus,
    /// Number of `.pacnew` / `.pacsave` files found under `/etc`.
    pub pacnew_count: usize,
    /// Total and reclaimable bytes in pacman's package cache.
    pub cache_total: u64,
    pub cache_reclaimable: u64,
    pub cache_keep: usize,
}

/// A confirm modal awaiting the user's Enter/Esc -- built by
/// `app::actions` (which calls into `txn::plan`/`txn::guard`, both
/// pure) whenever an action key is pressed. Nothing here does I/O;
/// the actual command only runs once the main loop drains
/// `AppState::execute` after a confirm.
pub struct Modal {
    pub action: crate::txn::Action,
    pub command: crate::txn::PlannedCommand,
    /// (package name, reason) for every target that `txn::guard`
    /// flags -- empty means an ordinary keypress confirms; non-empty
    /// means `typed` must equal [`crate::txn::CONFIRMATION_PHRASE`]
    /// before Enter does anything.
    pub guard_reasons: Vec<(String, &'static str)>,
    pub typed: String,
}

impl Modal {
    pub fn is_guarded(&self) -> bool {
        !self.guard_reasons.is_empty()
    }

    pub fn can_confirm(&self) -> bool {
        !self.is_guarded() || self.typed == crate::txn::CONFIRMATION_PHRASE
    }
}

pub struct AppState {
    pub entries: Vec<PackageEntry>,
    pub required_names: HashSet<String>,
    pub host_label: String,
    /// The distribution shown at the start of `host_label` -- the
    /// `/etc/os-release` ID, or `omarchy <version>` on Omarchy.
    pub distro: String,
    /// Whether this system runs Omarchy: adds Omarchy's own packages
    /// to the removal guard (see `txn::guard`).
    pub omarchy: bool,
    /// When set, "update system" runs this distribution updater
    /// (`omarchy-update` on Omarchy) instead of `pacman`/the AUR
    /// helper's `-Syu`. Decided at startup by the caller, like
    /// `aur_helper`.
    pub distro_update: Option<String>,
    /// Detected once at startup (a plain filesystem PATH scan done by
    /// the caller before `AppState::new` -- kept out of this
    /// constructor so state-building itself stays I/O-free). `None`
    /// means AUR-only packages can be searched but not installed.
    pub aur_helper: Option<String>,
    pub tab: Tab,
    pub installed: InstalledState,
    pub search: SearchState,
    pub updates: UpdatesState,
    pub system: SystemState,
    pub modal: Option<Modal>,
    pub apps: AppsState,
    /// Set by `Action::ModalConfirm`; drained by the main loop, which
    /// is the only place allowed to actually spawn a process.
    pub execute: Option<crate::txn::PlannedCommand>,
    /// Set by an Apps-tab create/update/remove/launch action; drained
    /// by the main loop the same way `execute` is, since writing a
    /// `.desktop` file, fetching an icon, or spawning a launched app
    /// are all I/O this module never performs itself.
    pub apps_action: Option<AppsAction>,
    /// Set by `Action::RefreshUpdates`; drained by the main loop to
    /// kick the background `SyncWorker`.
    pub updates_refresh: bool,
    /// The result of the most recently completed handover, shown
    /// briefly in the footer area -- purely informational.
    pub last_result: Option<String>,
    /// `tick` at the moment `last_result` was last set -- lets the UI
    /// fade the banner out over a few seconds instead of leaving a
    /// stale "done" message on screen forever.
    pub last_result_tick: Option<u64>,
    pub should_quit: bool,

    /// Animation frames since startup, from wall-clock time (see
    /// `set_tick` and `tick_at`) -- the single clock every animation
    /// in `ui::` reads from. Not itself a user action, which is why it's
    /// mutated directly by the main loop rather than through
    /// `Action`/`apply`, the same way `apps.reload` already is.
    pub tick: u64,
    /// While `tick < splash_until_tick`, `ui::render` shows the
    /// startup splash instead of the normal frame. Any keypress ends
    /// it immediately via `Action::DismissSplash` -- it's a treat, not
    /// a gate, so it never costs a impatient user real time.
    ///
    /// Defaults to `0` (no splash) here deliberately: `AppState::new`
    /// is also what every test in this module (and `input.rs`,
    /// `actions.rs`) builds its fixture state from, and none of them
    /// should have their first simulated keypress silently swallowed
    /// as a splash-dismiss. The real interactive run loop opts in
    /// explicitly, right after construction, in `cli::run_tui`.
    pub splash_until_tick: u64,
    /// Toggled by `Action::ToggleHelp` (bound to F1, chosen precisely
    /// because it can never collide with a Search-tab query
    /// character). Owns input the same way an open modal does.
    pub help_open: bool,

    /// A live snapshot of the embedded pty pane (see
    /// `txn::embed::PtySession`), refreshed by the main loop every
    /// iteration while a package transaction is running -- `None`
    /// otherwise. Deliberately plain data with no ratatui or `vt100`
    /// types leaking in (`ui::running` does that conversion), matching
    /// how every other piece of this struct stays UI-agnostic. While
    /// this is `Some`, the main loop forwards raw keystrokes into the
    /// pty instead of calling `app::input::map_key` at all -- there is
    /// no `Action` for "a key happened while a command is running",
    /// because the command, not pacpad, is what should interpret it.
    pub running: Option<crate::txn::RunningView>,
    /// `tick` when the active tab last changed, for the tab bar's
    /// short chomper slide. Set by the main loop after any action.
    pub tab_changed_tick: Option<u64>,
}

/// How long the startup splash runs before yielding to the real UI on
/// its own, in ticks -- see `ui::splash`.
pub const SPLASH_TICKS: u64 = 20;

/// Length of one animation frame. Every animation counts in these.
pub const TICK: Duration = Duration::from_millis(90);

/// The tick a given time since startup falls in.
pub fn tick_at(elapsed: Duration) -> u64 {
    (elapsed.as_millis() / TICK.as_millis()) as u64
}

/// How long until the next tick starts, so the main loop can sleep
/// exactly until the next frame (never 0: a zero poll would spin).
pub fn until_next_tick(elapsed: Duration) -> Duration {
    let tick_ms = TICK.as_millis();
    let into = elapsed.as_millis() % tick_ms;
    Duration::from_millis(((tick_ms - into) as u64).max(1))
}

impl AppState {
    pub fn new(index: PackageIndex, aur_helper: Option<String>) -> Self {
        let counts = index.counts();
        let required_names = index.required_names();
        let distro = distro_id();
        let host_label = build_host_label(&distro, &counts);
        let entries = index.entries;

        let mut state = AppState {
            entries,
            required_names,
            host_label,
            distro,
            omarchy: false,
            distro_update: None,
            aur_helper,
            tab: Tab::Updates,
            installed: InstalledState {
                filter: InstalledFilter::All,
                sort: SortKey::Name,
                sort_desc: false,
                selected: 0,
                visible: Vec::new(),
                checked: HashSet::new(),
            },
            search: SearchState {
                query: String::new(),
                results: Vec::new(),
                selected: 0,
                checked: HashSet::new(),
                aur_status: AurStatus::Off,
                aur_hits: Vec::new(),
                aur_query: String::new(),
                query_changed_tick: 0,
            },
            updates: UpdatesState {
                visible: Vec::new(),
                selected: 0,
                checked: HashSet::new(),
                status: UpdateCheckStatus::LocalOnly,
                aur_updates: Vec::new(),
                aur_status: AurUpdateStatus::Off,
                self_update: None,
                news: Vec::new(),
                news_status: NewsStatus::Off,
                pacnew_count: 0,
                cache_total: 0,
                cache_reclaimable: 0,
                cache_keep: 3,
            },
            system: SystemState::default(),
            modal: None,
            apps: AppsState::default(),
            execute: None,
            apps_action: None,
            updates_refresh: false,
            last_result: None,
            last_result_tick: None,
            should_quit: false,
            tick: 0,
            splash_until_tick: 0,
            help_open: false,
            running: None,
            tab_changed_tick: None,
        };
        state.recompute_installed();
        state.recompute_search();
        state.recompute_updates();
        state
    }

    /// Called once per main-loop iteration, before input is read --
    /// the one piece of state mutation the main loop does directly
    /// rather than through `Action`/`apply`, matching how it already
    /// calls `apps.reload` directly.
    /// Sets the clock from wall time (see `tick_at`). Never moves it
    /// backwards.
    pub fn set_tick(&mut self, tick: u64) {
        self.tick = self.tick.max(tick);
    }

    /// Whether the startup splash should still be shown instead of the
    /// normal frame.
    pub fn splash_active(&self) -> bool {
        self.tick < self.splash_until_tick
    }

    /// Records a just-completed handover's result, timestamped so
    /// `ui::` can fade it out later instead of leaving it on screen
    /// forever.
    pub fn set_last_result(&mut self, message: String) {
        self.last_result = Some(message);
        self.last_result_tick = Some(self.tick);
    }

    /// Replaces the package data in place after a completed
    /// transaction, re-deriving everything computed from it, while
    /// preserving the rest of the UI's state (tab, filter, sort,
    /// search query, ...) -- called by the main loop right after a
    /// handover returns, so the Installed/Search views reflect what
    /// actually changed without restarting the app.
    /// Switches on Omarchy integration: the top bar names Omarchy,
    /// its desktop packages join the removal guard, and, when
    /// `update_program` is given, "update system" delegates to it.
    pub fn set_omarchy(&mut self, label: String, update_program: Option<String>) {
        self.omarchy = true;
        self.distro_update = update_program;
        if let Some((_, counts)) = self.host_label.split_once(" · ") {
            self.host_label = format!("{label} · {counts}");
        }
        self.distro = label;
    }

    pub fn reload(&mut self, index: PackageIndex) {
        let counts = index.counts();
        self.required_names = index.required_names();
        self.host_label = build_host_label(&self.distro, &counts);
        self.entries = index.entries;
        self.installed.checked.clear();
        self.search.checked.clear();
        self.updates.checked.clear();
        self.recompute_installed();
        self.recompute_search();
        self.recompute_updates();
    }

    /// Merges freshly synced repo metadata from the background
    /// `SyncWorker` into the current local package set, preserving
    /// every UI selection and filter while updating the Updates tab
    /// (and badge) with newly discovered upgrades.
    pub fn apply_sync_reply(&mut self, reply: crate::alpm::check::SyncReply) {
        self.updates.self_update = reply.self_update;
        match reply.result {
            Ok(syncs) => {
                let locals: Vec<_> = self
                    .entries
                    .iter()
                    .filter_map(|e| e.local.clone())
                    .collect();
                let index = PackageIndex::build(locals, syncs);
                let counts = index.counts();
                self.required_names = index.required_names();
                self.host_label = build_host_label(&self.distro, &counts);
                self.entries = index.entries;
                self.recompute_installed();
                self.recompute_search();
                self.recompute_updates();
                self.updates.status = UpdateCheckStatus::Fresh;
            }
            Err(_) => {
                self.updates.status = UpdateCheckStatus::Failed;
            }
        }
    }

    /// Installed foreign packages as `(name, version)` pairs, for the
    /// background AUR update check.
    pub fn foreign_installed(&self) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|e| e.is_foreign())
            .filter_map(|e| {
                let local = e.local.as_ref()?;
                Some((e.name.clone(), local.version.clone()))
            })
            .collect()
    }

    /// Merges a background AUR update-check reply. A network failure
    /// leaves repo updates (and any previously known AUR updates)
    /// intact and only records the degraded status.
    pub fn apply_aur_updates_reply(&mut self, reply: crate::aur::worker::UpdateReply) {
        match reply.result {
            Ok(found) => {
                self.updates.aur_updates = found;
                self.updates.aur_status = AurUpdateStatus::Ready;
            }
            Err(_) => {
                self.updates.aur_status = AurUpdateStatus::Failed;
            }
        }
        self.recompute_updates();
    }

    /// Total pending updates shown on the Updates tab badge: repo
    /// package updates, AUR updates, plus a newer pacpad release.
    pub fn total_update_count(&self) -> usize {
        self.updates.visible.len()
            + self.updates.aur_updates.len()
            + usize::from(self.updates.self_update.is_some())
    }

    /// Total rows in the Updates tab: repo rows followed by AUR rows.
    pub fn updates_len(&self) -> usize {
        self.updates.visible.len() + self.updates.aur_updates.len()
    }

    /// The package names an action should target: the multi-selected
    /// set for the active tab if non-empty, otherwise just whatever
    /// row is currently under the cursor.
    pub fn action_targets(&self) -> Vec<String> {
        let (checked, current) = match self.tab {
            Tab::Installed => (&self.installed.checked, self.current_entry()),
            Tab::Search => (&self.search.checked, self.current_entry()),
            Tab::Updates => (&self.updates.checked, self.current_entry()),
            Tab::Apps | Tab::System => return Vec::new(),
        };
        let current = current.map(|e| e.name.clone()).or_else(|| {
            matches!(self.tab, Tab::Search)
                .then(|| self.current_aur().map(|p| p.name.clone()))
                .flatten()
        });
        if !checked.is_empty() {
            // Sorted so the planned argv (and the confirm modal) is
            // stable rather than following HashSet iteration order.
            let mut names: Vec<String> = checked.iter().cloned().collect();
            names.sort();
            names
        } else {
            current.map(|n| vec![n]).unwrap_or_default()
        }
    }

    /// Resolves target names back to their full entries -- needed by
    /// the guard check (package groups) and the AUR-helper-needed
    /// check (repo presence), neither of which a bare name string
    /// carries.
    pub fn resolve<'a>(&'a self, names: &[String]) -> Vec<&'a PackageEntry> {
        names
            .iter()
            .filter_map(|n| self.entries.iter().find(|e| &e.name == n))
            .collect()
    }

    pub fn recompute_installed(&mut self) {
        let filter = self.installed.filter;
        let required = &self.required_names;
        let mut visible: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| filter.matches(e, required))
            .map(|(i, _)| i)
            .collect();

        let entries = &self.entries;
        visible.sort_by(|&a, &b| {
            let (ea, eb) = (&entries[a], &entries[b]);
            let ord = match self.installed.sort {
                SortKey::Name => ea.name.cmp(&eb.name),
                SortKey::Size => installed_size(ea).cmp(&installed_size(eb)),
                SortKey::InstallDate => install_date(ea).cmp(&install_date(eb)),
            };
            if self.installed.sort_desc {
                ord.reverse()
            } else {
                ord
            }
        });

        self.installed.visible = visible;
        if self.installed.selected >= self.installed.visible.len() {
            self.installed.selected = self.installed.visible.len().saturating_sub(1);
        }
    }

    /// `entries` is already sorted by name (see `PackageIndex::build`),
    /// so filtering in order keeps the list name-sorted.
    pub fn recompute_updates(&mut self) {
        self.updates.visible = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.has_update())
            .map(|(i, _)| i)
            .collect();
        let entries = &self.entries;
        self.updates.aur_updates.retain_mut(|u| {
            let Some(entry) = entries.iter().find(|e| e.name == u.name) else {
                return false;
            };
            if !entry.is_foreign() {
                return false;
            }
            let Some(local) = &entry.local else {
                return false;
            };
            u.installed = local.version.clone();
            crate::alpm::vercmp::vercmp(&u.available, &u.installed) == std::cmp::Ordering::Greater
        });
        if self.updates.selected >= self.updates_len() {
            self.updates.selected = self.updates_len().saturating_sub(1);
        }
    }

    pub fn recompute_search(&mut self) {
        let hits = search::search(&self.entries, &self.search.query);
        self.search.results = hits
            .iter()
            .map(|h| (h.index, h.matched_description))
            .collect();

        let trimmed = self.search.query.trim();
        if trimmed != self.search.aur_query {
            self.search.aur_hits.clear();
            self.search.aur_query.clear();
            if self.search.aur_status != AurStatus::Off {
                self.search.aur_status = AurStatus::Idle;
            }
            self.search.query_changed_tick = self.tick;
        } else {
            // After a reload: drop AUR rows for anything now installed.
            let entries = &self.entries;
            self.search
                .aur_hits
                .retain(|h| !entries.iter().any(|e| e.name == h.name));
        }

        let len = self.search_len();
        if self.search.selected >= len {
            self.search.selected = len.saturating_sub(1);
        }
    }

    /// Rows in the Search tab: repo/local hits, then AUR hits.
    pub fn search_len(&self) -> usize {
        self.search.results.len() + self.search.aur_hits.len()
    }

    /// The AUR row under the cursor, when the cursor is past the
    /// repo/local hits.
    pub fn current_aur(&self) -> Option<&AurPackage> {
        self.search
            .selected
            .checked_sub(self.search.results.len())
            .and_then(|i| self.search.aur_hits.get(i))
    }

    /// The query to send to the AUR now, if any: enabled, long enough,
    /// not already requested, and unchanged for the debounce window.
    pub fn aur_request_due(&self) -> Option<String> {
        if self.search.aur_status != AurStatus::Idle {
            return None;
        }
        let q = self.search.query.trim();
        if q.chars().count() < crate::aur::rpc::MIN_QUERY_LEN {
            return None;
        }
        if self.tick.saturating_sub(self.search.query_changed_tick) < AUR_DEBOUNCE_TICKS {
            return None;
        }
        Some(q.to_string())
    }

    pub fn mark_aur_requested(&mut self, query: String) {
        self.search.aur_query = query;
        self.search.aur_status = AurStatus::Loading;
    }

    /// Takes a worker reply, ignoring it if the user has since typed
    /// a different query. Hits are ordered exact name match first,
    /// then name-prefix matches, then by popularity.
    pub fn apply_aur_reply(&mut self, reply: AurReply) {
        if self.search.aur_status == AurStatus::Off || reply.query != self.search.aur_query {
            return;
        }
        match reply.result {
            Err(_) => {
                self.search.aur_hits.clear();
                self.search.aur_status = AurStatus::Unavailable;
            }
            Ok(mut hits) => {
                let q = reply.query.to_lowercase();
                let entries = &self.entries;
                hits.retain(|h| {
                    entries
                        .binary_search_by(|e| e.name.as_str().cmp(h.name.as_str()))
                        .is_err()
                });
                hits.sort_by(|a, b| {
                    let rank = |p: &AurPackage| {
                        let n = p.name.to_lowercase();
                        if n == q {
                            0
                        } else if n.starts_with(&q) {
                            1
                        } else {
                            2
                        }
                    };
                    rank(a)
                        .cmp(&rank(b))
                        .then(b.popularity.total_cmp(&a.popularity))
                        .then(a.name.cmp(&b.name))
                });
                hits.truncate(AUR_MAX_HITS);
                self.search.aur_hits = hits;
                self.search.aur_status = AurStatus::Ready;
            }
        }
    }

    /// The entry currently under the cursor in the active tab's list,
    /// if any.
    pub fn current_entry(&self) -> Option<&PackageEntry> {
        match self.tab {
            Tab::Installed => self
                .installed
                .visible
                .get(self.installed.selected)
                .map(|&i| &self.entries[i]),
            Tab::Search => self
                .search
                .results
                .get(self.search.selected)
                .map(|&(i, _)| &self.entries[i]),
            Tab::Updates => {
                if let Some(&i) = self.updates.visible.get(self.updates.selected) {
                    Some(&self.entries[i])
                } else {
                    let aur = self.updates.aur_updates.get(
                        self.updates
                            .selected
                            .saturating_sub(self.updates.visible.len()),
                    )?;
                    self.entries.iter().find(|e| e.name == aur.name)
                }
            }
            Tab::Apps | Tab::System => None,
        }
    }
}

fn installed_size(e: &PackageEntry) -> u64 {
    e.local.as_ref().map(|l| l.installed_size).unwrap_or(0)
}

fn install_date(e: &PackageEntry) -> i64 {
    e.local.as_ref().and_then(|l| l.install_date).unwrap_or(0)
}

fn build_host_label(distro: &str, counts: &Counts) -> String {
    format!(
        "{} · {} pkgs · {} explicit · {} foreign",
        distro, counts.total, counts.explicit, counts.foreign
    )
}

/// Reads `ID=` out of `/etc/os-release` for the little "cachyos ·"
/// touch in the top bar. Falls back to a generic label rather than
/// failing -- this is decorative, never load-bearing.
fn distro_id() -> String {
    fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("ID=")
                    .map(|v| v.trim_matches('"').to_string())
            })
        })
        .unwrap_or_else(|| "linux".to_string())
}

// ---------------------------------------------------------------- Apps tab

/// A single-line, cursor-aware text buffer for form fields. Cursor
/// position is a *character* index, not a byte index -- editing at an
/// arbitrary point in a UTF-8 string (an app name with an accented
/// letter, say) must never split a multi-byte character.
#[derive(Debug, Clone, Default)]
pub struct TextField {
    pub value: String,
    pub cursor: usize,
}

impl TextField {
    pub fn new(value: impl Into<String>) -> Self {
        let value = value.into();
        let cursor = value.chars().count();
        TextField { value, cursor }
    }

    fn byte_index(&self) -> usize {
        self.value
            .char_indices()
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.value.len())
    }

    pub fn insert(&mut self, c: char) {
        let at = self.byte_index();
        self.value.insert(at, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let end = self.byte_index();
        let start = self.value[..end]
            .char_indices()
            .last()
            .map(|(i, _)| i)
            .unwrap_or(0);
        self.value.replace_range(start..end, "");
        self.cursor -= 1;
    }

    pub fn delete(&mut self) {
        let start = self.byte_index();
        if start >= self.value.len() {
            return;
        }
        let end = self.value[start..]
            .char_indices()
            .nth(1)
            .map(|(i, _)| start + i)
            .unwrap_or(self.value.len());
        self.value.replace_range(start..end, "");
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.value.chars().count());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.value.chars().count();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebappField {
    Name,
    Url,
    Icon,
}

impl WebappField {
    pub fn next(self) -> Self {
        match self {
            WebappField::Name => WebappField::Url,
            WebappField::Url => WebappField::Icon,
            WebappField::Icon => WebappField::Name,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            WebappField::Name => WebappField::Icon,
            WebappField::Url => WebappField::Name,
            WebappField::Icon => WebappField::Url,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WebappForm {
    pub name: TextField,
    pub url: TextField,
    pub icon: TextField,
    pub focus: WebappField,
    /// `Some(path)` when this form is editing an existing entry
    /// in-place rather than creating a new one.
    pub editing: Option<PathBuf>,
    pub error: Option<String>,
}

impl WebappForm {
    pub fn empty() -> Self {
        WebappForm {
            name: TextField::default(),
            url: TextField::default(),
            icon: TextField::default(),
            focus: WebappField::Name,
            editing: None,
            error: None,
        }
    }

    pub fn from_entry(entry: &ManagedEntry) -> Self {
        WebappForm {
            name: TextField::new(entry.name.clone()),
            url: TextField::new(entry.url.clone().unwrap_or_default()),
            icon: TextField::new(
                entry
                    .icon
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            focus: WebappField::Name,
            editing: Some(entry.path.clone()),
            error: None,
        }
    }

    pub fn to_new_webapp(&self) -> Result<NewWebapp, &'static str> {
        let name = self.name.value.trim();
        let url = self.url.value.trim();
        if name.is_empty() || url.is_empty() {
            return Err("Name and URL are required");
        }
        let icon = self.icon.value.trim();
        Ok(NewWebapp {
            name: name.to_string(),
            url: url.to_string(),
            icon: if icon.is_empty() {
                None
            } else {
                Some(icon.to_string())
            },
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuiField {
    Name,
    Command,
    Style,
    Icon,
}

impl TuiField {
    pub fn next(self) -> Self {
        match self {
            TuiField::Name => TuiField::Command,
            TuiField::Command => TuiField::Style,
            TuiField::Style => TuiField::Icon,
            TuiField::Icon => TuiField::Name,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            TuiField::Name => TuiField::Icon,
            TuiField::Command => TuiField::Name,
            TuiField::Style => TuiField::Command,
            TuiField::Icon => TuiField::Style,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TuiForm {
    pub name: TextField,
    pub command: TextField,
    pub style: WindowStyle,
    pub icon: TextField,
    pub focus: TuiField,
    pub editing: Option<PathBuf>,
    pub error: Option<String>,
}

impl TuiForm {
    pub fn empty() -> Self {
        TuiForm {
            name: TextField::default(),
            command: TextField::default(),
            style: WindowStyle::Float,
            icon: TextField::default(),
            focus: TuiField::Name,
            editing: None,
            error: None,
        }
    }

    pub fn from_entry(entry: &ManagedEntry) -> Self {
        let style = if entry.window_class.as_deref() == Some(WindowStyle::Tile.class()) {
            WindowStyle::Tile
        } else {
            WindowStyle::Float
        };
        TuiForm {
            name: TextField::new(entry.name.clone()),
            command: TextField::new(entry.command.clone().unwrap_or_default()),
            style,
            icon: TextField::new(
                entry
                    .icon
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default(),
            ),
            focus: TuiField::Name,
            editing: Some(entry.path.clone()),
            error: None,
        }
    }

    pub fn to_new_tuiapp(&self) -> Result<NewTuiApp, &'static str> {
        let name = self.name.value.trim();
        let command = self.command.value.trim();
        if name.is_empty() || command.is_empty() {
            return Err("Name and Command are required");
        }
        let icon = self.icon.value.trim();
        Ok(NewTuiApp {
            name: name.to_string(),
            command: command.to_string(),
            style: self.style,
            icon: if icon.is_empty() {
                None
            } else {
                Some(icon.to_string())
            },
        })
    }
}

#[derive(Debug, Clone)]
pub enum AppForm {
    Webapp(WebappForm),
    Tui(TuiForm),
}

/// What an Apps-tab action resolved to; drained and executed by the
/// main loop (`cli::run_tui`), the only place allowed to write a
/// `.desktop` file, fetch an icon, or spawn a launched app.
pub enum AppsAction {
    CreateWebapp(NewWebapp),
    UpdateWebapp(PathBuf, NewWebapp),
    CreateTui(NewTuiApp),
    UpdateTui(PathBuf, NewTuiApp),
    RemoveWebapp(PathBuf),
    RemoveTui(PathBuf),
    /// Removes one of Omarchy's own launchers by running Omarchy's
    /// remove script for its kind (see `omarchy::remove_script`).
    RemoveOmarchy(crate::launcher::entry::Kind, PathBuf),
    /// Launching is never gated by `--dry-run` -- opening a window
    /// changes nothing pacpad is responsible for undoing.
    Launch(String),
}

#[derive(Debug, Clone, Default)]
pub struct AppsState {
    pub webapps: Vec<ManagedEntry>,
    pub tuiapps: Vec<ManagedEntry>,
    pub selected: usize,
    pub form: Option<AppForm>,
    /// On Omarchy, also list Omarchy's own web apps and TUIs, after
    /// pacpad's in each section. Set once at startup.
    pub include_omarchy: bool,
}

impl AppsState {
    pub fn len(&self) -> usize {
        self.webapps.len() + self.tuiapps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many listed launchers are Omarchy's rather than pacpad's.
    pub fn omarchy_count(&self) -> usize {
        self.webapps
            .iter()
            .chain(&self.tuiapps)
            .filter(|e| e.source == crate::launcher::entry::Source::Omarchy)
            .count()
    }

    pub fn selected_entry(&self) -> Option<&ManagedEntry> {
        if self.selected < self.webapps.len() {
            self.webapps.get(self.selected)
        } else {
            self.tuiapps.get(self.selected - self.webapps.len())
        }
    }

    /// Re-reads both launcher lists from disk and clamps `selected`
    /// to still be in range -- called by the main loop after startup
    /// and after every completed Apps-tab action.
    pub fn reload(&mut self, apps_dir: &std::path::Path) {
        self.webapps = crate::launcher::webapp::list(apps_dir);
        self.tuiapps = crate::launcher::tuiapp::list(apps_dir);
        if self.include_omarchy {
            let (webapps, tuis) = crate::omarchy::list_launchers(apps_dir);
            self.webapps.extend(webapps);
            self.tuiapps.extend(tuis);
        }
        let len = self.len();
        if self.selected >= len {
            self.selected = len.saturating_sub(1);
        }
    }
}

#[cfg(test)]
mod apps_state_tests {
    use super::*;
    use crate::launcher::entry::Kind as LauncherKind;

    fn entry(name: &str, kind: LauncherKind) -> ManagedEntry {
        ManagedEntry {
            path: PathBuf::from(format!("/tmp/pacpad-{name}.desktop")),
            name: name.to_string(),
            kind,
            exec: "true".to_string(),
            icon: None,
            url: None,
            command: None,
            window_class: None,
            created: None,
            source: Default::default(),
        }
    }

    #[test]
    fn text_field_insert_backspace_delete_move_cursor_correctly() {
        let mut f = TextField::default();
        f.insert('a');
        f.insert('b');
        f.insert('c');
        assert_eq!(f.value, "abc");
        assert_eq!(f.cursor, 3);

        f.left();
        f.left();
        assert_eq!(f.cursor, 1);
        f.insert('X');
        assert_eq!(f.value, "aXbc");
        assert_eq!(f.cursor, 2);

        f.backspace();
        assert_eq!(f.value, "abc");
        assert_eq!(f.cursor, 1);

        f.delete();
        assert_eq!(f.value, "ac");
        assert_eq!(f.cursor, 1);

        f.home();
        assert_eq!(f.cursor, 0);
        f.backspace(); // no-op at start
        assert_eq!(f.value, "ac");

        f.end();
        assert_eq!(f.cursor, 2);
        f.right(); // no-op at end
        assert_eq!(f.cursor, 2);
    }

    #[test]
    fn text_field_editing_is_utf8_safe_at_a_multibyte_boundary() {
        let mut f = TextField::new("café");
        assert_eq!(f.cursor, 4); // 4 chars, not 5 bytes
        f.backspace();
        assert_eq!(f.value, "caf");
        f.insert('é');
        assert_eq!(f.value, "café");
    }

    #[test]
    fn webapp_field_cycles() {
        assert_eq!(WebappField::Name.next(), WebappField::Url);
        assert_eq!(WebappField::Icon.next(), WebappField::Name);
        assert_eq!(WebappField::Name.prev(), WebappField::Icon);
    }

    #[test]
    fn tui_field_cycles() {
        assert_eq!(TuiField::Name.next(), TuiField::Command);
        assert_eq!(TuiField::Icon.next(), TuiField::Name);
        assert_eq!(TuiField::Name.prev(), TuiField::Icon);
    }

    #[test]
    fn webapp_form_validates_required_fields() {
        let mut form = WebappForm::empty();
        assert!(form.to_new_webapp().is_err());
        form.name = TextField::new("Excalidraw");
        assert!(form.to_new_webapp().is_err(), "url still missing");
        form.url = TextField::new("https://excalidraw.com");
        let new = form.to_new_webapp().unwrap();
        assert_eq!(new.name, "Excalidraw");
        assert_eq!(new.url, "https://excalidraw.com");
        assert!(new.icon.is_none());
    }

    #[test]
    fn webapp_form_from_entry_prefills_for_editing() {
        let mut e = entry("Excalidraw", LauncherKind::Webapp);
        e.url = Some("https://excalidraw.com".to_string());
        let form = WebappForm::from_entry(&e);
        assert_eq!(form.name.value, "Excalidraw");
        assert_eq!(form.url.value, "https://excalidraw.com");
        assert_eq!(form.editing, Some(e.path));
    }

    #[test]
    fn tui_form_validates_required_fields_and_preserves_style() {
        let mut form = TuiForm::empty();
        form.style = WindowStyle::Tile;
        assert!(form.to_new_tuiapp().is_err());
        form.name = TextField::new("Btop");
        form.command = TextField::new("btop");
        let new = form.to_new_tuiapp().unwrap();
        assert_eq!(new.name, "Btop");
        assert_eq!(new.command, "btop");
        assert_eq!(new.style, WindowStyle::Tile);
    }

    #[test]
    fn tui_form_from_entry_recovers_style_from_window_class() {
        let mut e = entry("Btop", LauncherKind::Tui);
        e.command = Some("btop".to_string());
        e.window_class = Some(WindowStyle::Tile.class().to_string());
        let form = TuiForm::from_entry(&e);
        assert_eq!(form.command.value, "btop");
        assert_eq!(form.style, WindowStyle::Tile);
    }

    #[test]
    fn apps_state_selected_entry_spans_webapps_then_tuiapps() {
        let mut apps = AppsState {
            webapps: vec![
                entry("A", LauncherKind::Webapp),
                entry("B", LauncherKind::Webapp),
            ],
            tuiapps: vec![entry("C", LauncherKind::Tui)],
            selected: 0,
            form: None,
            include_omarchy: false,
        };
        assert_eq!(apps.selected_entry().unwrap().name, "A");
        apps.selected = 2;
        assert_eq!(apps.selected_entry().unwrap().name, "C");
        apps.selected = 99;
        assert!(apps.selected_entry().is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alpm::{local::read_local_db, sync::read_sync_db};
    use std::path::Path;

    fn index() -> PackageIndex {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let locals = read_local_db(&root.join("local")).unwrap();
        let syncs = read_sync_db(&root.join("sync/extra.db"), "extra").unwrap();
        PackageIndex::build(locals, syncs)
    }

    #[test]
    fn default_filter_shows_all_installed() {
        let state = AppState::new(index(), None);
        // ripgrep, eza, htop are installed; fd is sync-only.
        assert_eq!(state.installed.visible.len(), 3);
    }

    #[test]
    fn filter_to_foreign_shows_only_htop() {
        let mut state = AppState::new(index(), None);
        state.installed.filter = InstalledFilter::Foreign;
        state.recompute_installed();
        let names: Vec<&str> = state
            .installed
            .visible
            .iter()
            .map(|&i| state.entries[i].name.as_str())
            .collect();
        assert_eq!(names, vec!["htop"]);
    }

    #[test]
    fn filter_to_orphan_shows_only_htop() {
        let mut state = AppState::new(index(), None);
        state.installed.filter = InstalledFilter::Orphan;
        state.recompute_installed();
        let names: Vec<&str> = state
            .installed
            .visible
            .iter()
            .map(|&i| state.entries[i].name.as_str())
            .collect();
        assert_eq!(names, vec!["htop"]);
    }

    #[test]
    fn sort_by_name_ascending_by_default() {
        let state = AppState::new(index(), None);
        let names: Vec<&str> = state
            .installed
            .visible
            .iter()
            .map(|&i| state.entries[i].name.as_str())
            .collect();
        assert_eq!(names, vec!["eza", "htop", "ripgrep"]);
    }

    #[test]
    fn sort_by_size_descending() {
        let mut state = AppState::new(index(), None);
        state.installed.sort = SortKey::Size;
        state.installed.sort_desc = true;
        state.recompute_installed();
        let names: Vec<&str> = state
            .installed
            .visible
            .iter()
            .map(|&i| state.entries[i].name.as_str())
            .collect();
        // ripgrep 3742597 > eza 1918514 > htop 1258291
        assert_eq!(names, vec!["ripgrep", "eza", "htop"]);
    }

    #[test]
    fn selection_clamped_when_filter_shrinks_visible_list() {
        let mut state = AppState::new(index(), None);
        state.installed.selected = 2; // last of 3
        state.installed.filter = InstalledFilter::Foreign; // shrinks to 1
        state.recompute_installed();
        assert_eq!(state.installed.selected, 0);
        assert_eq!(state.installed.visible.len(), 1);
    }

    #[test]
    fn search_results_resolve_to_correct_entries() {
        let mut state = AppState::new(index(), None);
        state.search.query = "ripgrep".to_string();
        state.recompute_search();
        assert_eq!(state.search.results.len(), 1);
        let (idx, _) = state.search.results[0];
        assert_eq!(state.entries[idx].name, "ripgrep");
    }

    #[test]
    fn current_entry_follows_active_tab() {
        let mut state = AppState::new(index(), None);
        state.tab = Tab::Installed;
        let installed_pick = state.current_entry().unwrap().name.clone();
        assert_eq!(installed_pick, "eza"); // first alphabetically

        state.tab = Tab::Search;
        state.search.query = "fd".to_string();
        state.recompute_search();
        assert_eq!(state.current_entry().unwrap().name, "fd");
    }

    #[test]
    fn tab_cycling_wraps() {
        assert_eq!(Tab::System.next(), Tab::Installed);
        assert_eq!(Tab::Installed.prev(), Tab::System);
    }

    #[test]
    fn filter_cycling_wraps() {
        assert_eq!(InstalledFilter::Foreign.next(), InstalledFilter::All);
        assert_eq!(InstalledFilter::All.prev(), InstalledFilter::Foreign);
    }

    #[test]
    fn ticks_follow_wall_time_not_loop_passes() {
        assert_eq!(tick_at(Duration::from_millis(0)), 0);
        assert_eq!(tick_at(Duration::from_millis(89)), 0);
        assert_eq!(tick_at(Duration::from_millis(90)), 1);
        assert_eq!(tick_at(Duration::from_millis(905)), 10);
    }

    #[test]
    fn the_loop_sleeps_until_the_next_frame_but_never_zero() {
        assert_eq!(until_next_tick(Duration::from_millis(0)), TICK);
        assert_eq!(
            until_next_tick(Duration::from_millis(30)),
            Duration::from_millis(60)
        );
        assert_eq!(
            until_next_tick(Duration::from_millis(89)),
            Duration::from_millis(1)
        );
    }

    #[test]
    fn set_tick_never_moves_the_clock_backwards() {
        let mut state = AppState::new(index(), None);
        state.set_tick(10);
        state.set_tick(4);
        assert_eq!(state.tick, 10);
    }

    #[test]
    fn reload_appends_omarchy_launchers_only_when_enabled() {
        let dir = std::env::temp_dir().join(format!("pacpad-apps-omarchy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("HEY.desktop"),
            "[Desktop Entry]\nName=HEY\nExec=omarchy-webapp-handler-hey %u\n",
        )
        .unwrap();

        let mut apps = AppsState::default();
        apps.reload(&dir);
        assert!(apps.is_empty());

        apps.include_omarchy = true;
        apps.reload(&dir);
        assert_eq!(apps.webapps.len(), 1);
        assert_eq!(apps.omarchy_count(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }
}
