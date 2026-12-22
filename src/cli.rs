//! Argument parsing and dispatch. With no subcommand, launches the
//! TUI (the default experience); every subcommand is a headless
//! escape hatch so pacpad stays scriptable and `.desktop` files can
//! call it directly -- the launcher subcommands in particular are
//! what let a `pacpad tui add ...` invocation install pacpad's own
//! launcher (see the README/Phase 6 smoke test).

use std::path::{Path, PathBuf};
use std::process::{Command as OsCommand, ExitCode, Stdio};
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use crossterm::event::{self, Event, KeyEventKind};
use serde::Serialize;

use crate::alpm::{self, conf::DEFAULT_CONF_PATH, PacmanConfig};
use crate::app::state::AppsAction;
use crate::app::{self, AppState};
use crate::config::Config;
use crate::launcher::entry::ManagedEntry;
use crate::launcher::terminal::WindowStyle;
use crate::launcher::{tuiapp, webapp};
use crate::term::TerminalGuard;

/// Cache TTL for Arch Linux News RSS feed.
const NEWS_CACHE_TTL: Duration = Duration::from_secs(3600);

#[derive(Parser)]
#[command(name = "pacpad", version, about = "A terminal app manager for Arch")]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// Path to pacman.conf, for testing against a fixture without root.
    #[arg(long, default_value = DEFAULT_CONF_PATH, global = true)]
    pub pacman_conf: PathBuf,

    /// Print the command any write action would run, and run nothing.
    /// This is what makes the write path (`txn`) testable without
    /// root: every install/remove/mark/update prints its argv and
    /// waits for a keypress exactly like a real run, but never
    /// spawns anything. Also gates Apps-tab launcher writes in the
    /// TUI (creating/updating/removing a `.desktop` file) -- launching
    /// an already-created app is never gated, since opening a window
    /// changes nothing pacpad would need to undo.
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Don't query the AUR from the Search tab or Updates tab (also
    /// `aur_search = false` in config.toml).
    #[arg(long, global = true)]
    pub no_aur: bool,

    /// Don't sync repo databases in the background on startup (also
    /// `check_updates = false` in config.toml).
    #[arg(long, global = true)]
    pub no_check: bool,

    /// Freeze every animation and skip the startup splash (also
    /// `animations = false` in config.toml).
    #[arg(long, global = true)]
    pub no_anim: bool,

    /// Show package transactions as the raw terminal instead of the
    /// animated overlay (also `overlay = false` in config.toml).
    #[arg(long, global = true)]
    pub no_overlay: bool,

    /// Emit machine-readable JSON output for supported subcommands.
    #[arg(long, global = true)]
    pub json: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// Search installed + repo packages by name or description.
    Search {
        query: String,
        /// Show every match instead of the top few.
        #[arg(long)]
        all: bool,
    },
    /// List installed packages with a newer version in the repos or AUR.
    ///
    /// One `name old -> new` per line (`[aur]` appended for AUR
    /// updates). Exits 0 when there are updates and 2 when there are
    /// none, for scripts and status bars. Repo versions are only as
    /// fresh as the last `pacman -Sy`, like `pacman -Qu`.
    Updates {
        /// Print only the number of available updates.
        #[arg(long)]
        count: bool,
    },
    /// Show one package's version, repo, description, URL, reason and sizes.
    Info { package: String },
    /// Print installed package names, one per line, for piping.
    List {
        #[command(flatten)]
        filter: ListFilter,
    },
    /// Manage pacpad-created webapp launchers.
    Webapp {
        #[command(subcommand)]
        action: WebappCommand,
    },
    /// Manage pacpad-created TUI-app launchers.
    Tui {
        #[command(subcommand)]
        action: TuiCommand,
    },
    /// Install or remove pacpad's own icon and desktop entry.
    Desktop {
        #[command(subcommand)]
        action: DesktopCommand,
    },
    /// Show recent Arch Linux news items.
    News {
        /// Maximum number of items to show.
        #[arg(long, default_value_t = 5)]
        limit: usize,
    },
    /// Scan /etc for .pacnew and .pacsave configuration files.
    Pacnew,
    /// Inspect or clean the pacman package cache.
    Cache {
        /// Number of recent versions per package to keep.
        #[arg(long, default_value_t = 3)]
        keep: usize,
        /// Remove older versions with `sudo paccache -rk <keep>`.
        #[arg(long)]
        clean: bool,
    },
    /// List or install cached older versions of a package.
    Downgrade {
        package: String,
        /// Install the cached archive matching this exact version.
        #[arg(long)]
        version: Option<String>,
    },
    /// Show which package owns a file (`pacman -Qo <path>`).
    Owns { path: String },
    /// Run read-only system health checks.
    Doctor,
    /// List or install curated starter package bundles.
    Bundle {
        #[command(subcommand)]
        action: BundleCommand,
    },
    /// Export installed packages and pacpad launchers as a TOML manifest.
    Export {
        /// Output file path (writes to stdout if omitted).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Diff and install missing items from a TOML manifest.
    Sync { file: PathBuf },
    /// Manage pacpad configuration files.
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },
}

#[derive(Subcommand)]
pub enum BundleCommand {
    /// List available curated starter bundles.
    List,
    /// Install packages from a curated bundle.
    Install { id: String },
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Write a commented default config.toml.
    Init {
        /// Overwrite an existing config.toml.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
pub enum DesktopCommand {
    /// Write the embedded icon and desktop entry into the XDG data dir.
    Install,
    /// Remove pacpad's icon and desktop entry from the XDG data dir.
    Uninstall,
}

#[derive(clap::Args)]
#[group(multiple = false)]
pub struct ListFilter {
    /// Only explicitly installed packages (pacman -Qe).
    #[arg(long)]
    explicit: bool,
    /// Only packages installed as dependencies (pacman -Qd).
    #[arg(long)]
    deps: bool,
    /// Only packages in no configured repo, e.g. from the AUR (pacman -Qm).
    #[arg(long)]
    foreign: bool,
    /// Only dependencies nothing requires any more (pacman -Qdt).
    #[arg(long)]
    orphans: bool,
}

/// Exit status of `pacpad updates` when nothing is out of date --
/// distinct from 1, which is what any error exits with.
const EXIT_NO_UPDATES: u8 = 2;

#[derive(Subcommand)]
pub enum WebappCommand {
    /// Create a Chrome app-mode launcher.
    Add {
        name: String,
        url: String,
        /// A URL or local path; omit to auto-fetch a favicon.
        #[arg(long)]
        icon: Option<String>,
    },
    Remove {
        name: String,
    },
    List,
}

#[derive(Subcommand)]
pub enum TuiCommand {
    /// Create a terminal launcher running `command`.
    Add {
        name: String,
        command: String,
        /// A URL or local path to an icon file.
        #[arg(long)]
        icon: Option<String>,
        #[arg(long, conflicts_with = "tile")]
        float: bool,
        #[arg(long)]
        tile: bool,
    },
    Remove {
        name: String,
    },
    List,
}

pub fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    match cli.command {
        Some(Command::Updates { count }) => {
            return run_updates(&cli.pacman_conf, count, cli.no_aur, cli.json)
        }
        Some(Command::Info { package }) => run_info(&cli.pacman_conf, &package, cli.json)?,
        Some(Command::List { filter }) => run_list(&cli.pacman_conf, &filter, cli.json)?,
        Some(Command::Search { query, all }) => {
            run_search(&cli.pacman_conf, &query, all, cli.json)?
        }
        Some(Command::Webapp { action }) => run_webapp_command(action, cli.dry_run)?,
        Some(Command::Tui { action }) => run_tui_command(action, cli.dry_run)?,
        Some(Command::Desktop { action }) => run_desktop_command(action, cli.dry_run)?,
        Some(Command::News { limit }) => run_news(limit, cli.json)?,
        Some(Command::Pacnew) => run_pacnew(cli.json)?,
        Some(Command::Cache { keep, clean }) => {
            run_cache(&cli.pacman_conf, keep, clean, cli.dry_run, cli.json)?
        }
        Some(Command::Downgrade { package, version }) => {
            run_downgrade(&cli.pacman_conf, &package, version.as_deref(), cli.dry_run, cli.json)?
        }
        Some(Command::Owns { path }) => return run_owns(&path),
        Some(Command::Doctor) => run_doctor(&cli.pacman_conf, cli.json)?,
        Some(Command::Bundle { action }) => {
            run_bundle(&cli.pacman_conf, action, cli.dry_run, cli.json)?
        }
        Some(Command::Export { output }) => run_export(&cli.pacman_conf, output.as_deref())?,
        Some(Command::Sync { file }) => run_sync(&cli.pacman_conf, &file, cli.dry_run)?,
        Some(Command::Config { action }) => run_config_command(action, cli.dry_run)?,
        None => run_tui(
            &cli.pacman_conf,
            TuiFlags {
                dry_run: cli.dry_run,
                no_aur: cli.no_aur,
                no_check: cli.no_check,
                no_anim: cli.no_anim,
                no_overlay: cli.no_overlay,
            },
        )?,
    }
    Ok(ExitCode::SUCCESS)
}

fn load_index(pacman_conf: &Path) -> anyhow::Result<alpm::PackageIndex> {
    let cfg = PacmanConfig::load(pacman_conf)?;
    alpm::load_cached(&cfg, &cache_dir().join("index.bin"))
}

#[derive(Serialize)]
struct UpdateJson {
    name: String,
    installed: String,
    available: String,
    source: &'static str,
}

fn run_updates(
    pacman_conf: &Path,
    count_only: bool,
    no_aur: bool,
    json: bool,
) -> anyhow::Result<ExitCode> {
    let index = load_index(pacman_conf)?;

    let mut updates: Vec<UpdateJson> = index
        .entries
        .iter()
        .filter(|e| e.has_update())
        .filter_map(|e| {
            let (l, s) = (e.local.as_ref()?, e.sync.as_ref()?);
            Some(UpdateJson {
                name: e.name.clone(),
                installed: l.version.clone(),
                available: s.version.clone(),
                source: "repo",
            })
        })
        .collect();

    if !no_aur {
        let installed: Vec<(String, String)> = index
            .entries
            .iter()
            .filter(|e| e.is_foreign())
            .filter_map(|e| {
                let l = e.local.as_ref()?;
                Some((e.name.clone(), l.version.clone()))
            })
            .collect();
        if !installed.is_empty() {
            let agent = crate::aur::rpc::default_agent();
            let base = crate::aur::rpc::base_url();
            match crate::aur::updates::fetch_updates(&agent, &base, &installed) {
                Ok(found) => {
                    for u in found {
                        updates.push(UpdateJson {
                            name: u.name,
                            installed: u.installed,
                            available: u.available,
                            source: "aur",
                        });
                    }
                }
                Err(e) => eprintln!("warning: AUR update check failed: {e}"),
            }
        }
    }
    updates.sort_by(|a, b| a.name.cmp(&b.name));

    if json {
        if count_only {
            let out = serde_json::json!({ "count": updates.len() });
            println!("{}", serde_json::to_string_pretty(&out)?);
        } else {
            println!("{}", serde_json::to_string_pretty(&updates)?);
        }
    } else if count_only {
        println!("{}", updates.len());
    } else {
        for u in &updates {
            if u.source == "aur" {
                println!("{} {} -> {} [aur]", u.name, u.installed, u.available);
            } else {
                println!("{} {} -> {}", u.name, u.installed, u.available);
            }
        }
    }
    Ok(if updates.is_empty() {
        ExitCode::from(EXIT_NO_UPDATES)
    } else {
        ExitCode::SUCCESS
    })
}

fn run_list(pacman_conf: &Path, filter: &ListFilter, json: bool) -> anyhow::Result<()> {
    use crate::alpm::InstallReason;
    let index = load_index(pacman_conf)?;
    let required = index.required_names();
    let names: Vec<&str> = index
        .entries
        .iter()
        .filter(|e| {
            if filter.explicit {
                e.reason() == Some(InstallReason::Explicit)
            } else if filter.deps {
                e.reason() == Some(InstallReason::Dependency)
            } else if filter.foreign {
                e.is_foreign()
            } else if filter.orphans {
                e.is_orphan(&required)
            } else {
                e.is_installed()
            }
        })
        .map(|e| e.name.as_str())
        .collect();

    if json {
        println!("{}", serde_json::to_string_pretty(&names)?);
    } else {
        for name in names {
            println!("{name}");
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct PackageInfoJson<'a> {
    name: &'a str,
    version: Option<&'a str>,
    update: Option<&'a str>,
    repo: Option<&'a str>,
    description: &'a str,
    url: Option<&'a str>,
    installed: bool,
    foreign: bool,
    orphan: bool,
    install_reason: String,
    installed_size: Option<u64>,
    download_size: Option<u64>,
}

fn run_info(pacman_conf: &Path, package: &str, json: bool) -> anyhow::Result<()> {
    use crate::alpm::InstallReason;
    use crate::ui::format_size;

    let index = load_index(pacman_conf)?;
    let e = index
        .entries
        .iter()
        .find(|e| e.name == package)
        .ok_or_else(|| anyhow::anyhow!("package {package:?} not found"))?;

    let required = index.required_names();
    let orphan = e.is_orphan(&required);
    let reason = match e.reason() {
        None => "not installed".to_string(),
        Some(InstallReason::Explicit) => "explicitly installed".to_string(),
        Some(InstallReason::Dependency) if orphan => {
            "installed as a dependency (orphan: nothing requires it)".to_string()
        }
        Some(InstallReason::Dependency) => "installed as a dependency".to_string(),
    };
    let url = e
        .local
        .as_ref()
        .and_then(|l| l.url.as_deref())
        .or_else(|| e.sync.as_ref().and_then(|s| s.url.as_deref()));
    let update = if e.has_update() {
        e.sync.as_ref().map(|s| s.version.as_str())
    } else {
        None
    };

    if json {
        let payload = PackageInfoJson {
            name: &e.name,
            version: e.version(),
            update,
            repo: e.repo(),
            description: e.description(),
            url,
            installed: e.is_installed(),
            foreign: e.is_foreign(),
            orphan,
            install_reason: reason,
            installed_size: e
                .local
                .as_ref()
                .map(|l| l.installed_size)
                .or_else(|| e.sync.as_ref().map(|s| s.installed_size)),
            download_size: e.sync.as_ref().map(|s| s.download_size),
        };
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    let field = |label: &str, value: &str| println!("{label:<16}: {value}");
    field("Name", &e.name);
    field("Version", e.version().unwrap_or("?"));
    if let Some(new_ver) = update {
        field("Update", &format!("{new_ver} available"));
    }
    field(
        "Repository",
        match e.repo() {
            Some(r) => r,
            None if e.is_foreign() => "foreign (not in any configured repo)",
            None => "-",
        },
    );
    field("Description", e.description());
    field("URL", url.unwrap_or("-"));
    field("Install Reason", &reason);
    if let Some(l) = &e.local {
        field("Installed Size", &format_size(l.installed_size));
    } else if let Some(s) = &e.sync {
        field("Installed Size", &format_size(s.installed_size));
    }
    if let Some(s) = &e.sync {
        field("Download Size", &format_size(s.download_size));
    }
    Ok(())
}

/// Command-line switches that only matter to the interactive TUI.
struct TuiFlags {
    dry_run: bool,
    no_aur: bool,
    no_check: bool,
    no_anim: bool,
    no_overlay: bool,
}

/// Picks the palette: `NO_COLOR` first (it is the person's explicit
/// wish for every program), then a `theme` named in config.toml, then
/// the Omarchy theme when on Omarchy, else washi.
fn choose_palette(
    config: &Config,
    no_color: bool,
    omarchy: Option<crate::ui::theme::Palette>,
) -> Option<crate::ui::theme::Palette> {
    use crate::ui::theme::Palette;
    if no_color {
        return Some(Palette::MONO);
    }
    if let Some(p) = config.theme.as_deref().and_then(Palette::named) {
        return Some(p);
    }
    omarchy
}

/// Opens a fresh log file for one transaction under the cache dir,
/// keeping only the newest few. Best-effort: no log is not a reason to
/// refuse to run.
fn open_transaction_log(label: &str) -> Option<(std::fs::File, PathBuf)> {
    const KEEP: usize = 20;
    let dir = cache_dir().join("logs");
    std::fs::create_dir_all(&dir).ok()?;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut logs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|x| x == "log"))
            .collect();
        logs.sort();
        let excess = (logs.len() + 1).saturating_sub(KEEP);
        for old in logs.into_iter().take(excess) {
            let _ = std::fs::remove_file(old);
        }
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let slug: String = label
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let path = dir.join(format!("{secs}-{slug}.log"));
    let file = std::fs::File::create(&path).ok()?;
    Some((file, path))
}

fn run_tui(pacman_conf: &Path, flags: TuiFlags) -> anyhow::Result<()> {
    let TuiFlags {
        dry_run,
        no_aur,
        no_check,
        no_anim,
        no_overlay,
    } = flags;
    let cfg = PacmanConfig::load(pacman_conf)?;
    let cache_path = cache_dir().join("index.bin");
    let index = alpm::load_cached(&cfg, &cache_path)?;

    // Loaded once and shared: the AUR helper decision and the
    // launcher (browser/terminal) resolution chains all read the same
    // config file, and there's no reason to re-parse it twice a frame
    // apart.
    let launcher_config = Config::load();
    let aur_helper = crate::aur::helper::detect(&launcher_config);
    let mut state = AppState::new(index, aur_helper);
    let mut omarchy_palette = None;
    let omarchy = crate::omarchy::Omarchy::detect();
    if let Some(omarchy) = &omarchy {
        if launcher_config.omarchy_theme != Some(false) {
            omarchy_palette = omarchy
                .theme_colors()
                .and_then(|c| crate::ui::theme::Palette::from_omarchy(&c));
        }
        let updater =
            (launcher_config.omarchy_update != Some(false)).then(|| omarchy.update_program());
        state.set_omarchy(omarchy.label(), updater);
    }
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    if let Some(palette) = choose_palette(&launcher_config, no_color, omarchy_palette) {
        crate::ui::theme::init(palette);
    }
    let animate = !no_anim && launcher_config.animations != Some(false);
    crate::ui::glyphs::set_reduced_motion(!animate);
    crate::ui::glyphs::set_ascii(launcher_config.ascii_glyphs == Some(true));
    let overlay = !no_overlay && launcher_config.overlay != Some(false);
    let overlay_english = launcher_config.overlay_english != Some(false);

    // Only the real interactive run gets the startup splash -- see the
    // doc comment on `AppState::splash_until_tick` for why this isn't
    // the constructor's default. Reduced motion skips it.
    if animate {
        state.splash_until_tick = app::state::SPLASH_TICKS;
    }

    let apps_dir = crate::xdg::applications_dir();
    state.apps.include_omarchy = omarchy.is_some() && launcher_config.omarchy_apps != Some(false);
    state.apps.reload(&apps_dir);

    // AUR search runs on its own thread; the loop below only ever
    // hands it a query and polls for replies, never waits on it.
    let aur_worker = (!no_aur && launcher_config.aur_search != Some(false)).then(|| {
        crate::aur::worker::AurWorker::spawn(crate::aur::rpc::Cache::new(cache_dir().join("aur")))
    });
    if aur_worker.is_some() {
        state.search.aur_status = app::state::AurStatus::Idle;
    }

    // Background repo sync into a private cache db so the Updates tab
    // (and its badge) discovers upgrades on startup without root or
    // touching `/var/lib/pacman/sync/`.
    let sync_worker = (!no_check && launcher_config.check_updates != Some(false)).then(|| {
        crate::alpm::check::SyncWorker::spawn(
            pacman_conf.to_path_buf(),
            cfg.repos.clone(),
            cache_dir().join("sync-db"),
        )
    });
    if sync_worker.is_some() {
        state.updates.status = app::state::UpdateCheckStatus::Checking;
    }

    // Background system-health & Arch News check for the Updates landing page.
    let cache_keep = launcher_config.cache_keep();
    state.updates.cache_keep = cache_keep;
    let news_enabled = launcher_config.news_check != Some(false);
    if news_enabled {
        state.updates.news_status = app::state::NewsStatus::Loading;
    }
    let (sys_tx, sys_rx) = std::sync::mpsc::channel();
    {
        let cache_path = cache_dir().join("news.json");
        let pkg_cache_dir = cfg.cache_dir();
        let db_path = cfg.db_path.clone();
        std::thread::spawn(move || {
            let pacnew_files = alpm::pacnew::scan(Path::new("/etc"));
            let cached = alpm::cache::scan_dir(&pkg_cache_dir);
            let cache_total = alpm::cache::total_bytes(&cached);
            let cache_reclaimable =
                alpm::cache::total_bytes(&alpm::cache::reclaimable(&cached, cache_keep));
            let checks = crate::diagnostics::run_checks(&db_path);
            let news = if news_enabled {
                let ttl = std::time::Duration::from_secs(3600);
                if let Some(items) = alpm::news::load_cached(&cache_path, ttl) {
                    Some(Ok(items))
                } else {
                    match alpm::news::fetch_latest(5) {
                        Ok(items) => {
                            let _ = alpm::news::save_cache(&cache_path, &items);
                            Some(Ok(items))
                        }
                        Err(_) => Some(Err(())),
                    }
                }
            } else {
                None
            };
            let _ = sys_tx.send((
                pacnew_files,
                cached,
                cache_total,
                cache_reclaimable,
                checks,
                news,
            ));
        });
    }

    // Foreign packages are checked against the AUR's info endpoint on
    // its own thread too; a slow or unreachable AUR never delays
    // startup or hides repo updates.
    let aur_updates_worker = (!no_aur && launcher_config.aur_search != Some(false))
        .then(crate::aur::worker::AurUpdatesWorker::spawn);
    if let Some(worker) = &aur_updates_worker {
        let installed = state.foreign_installed();
        if installed.is_empty() {
            state.updates.aur_status = app::state::AurUpdateStatus::Ready;
        } else {
            state.updates.aur_status = app::state::AurUpdateStatus::Checking;
            worker.check(installed);
        }
    }

    let mut guard = TerminalGuard::enter()?;

    // The embedded pty for whatever package transaction is currently
    // running, if any -- see `txn::embed`'s module docs for why this
    // (a live process handle) is owned right here by the main loop
    // rather than inside `AppState`, which only ever holds the plain
    // `RunningView` snapshot taken from it each iteration.
    let mut pty: Option<crate::txn::PtySession> = None;
    let mut pty_self_update = false;

    // Every animation reads `state.tick`, derived from wall-clock time
    // rather than counted per loop pass: the loop also wakes for every
    // key and mouse event, and counting passes made animations sprint
    // whenever the person typed or moved the mouse.
    let clock = Instant::now();

    while !state.should_quit {
        let now = Instant::now();
        state.set_tick(app::state::tick_at(now.duration_since(clock)));

        if let Some(session) = pty.as_mut() {
            session.update(now);
            state.running = Some(session.snapshot());
            if session.should_auto_close(now) {
                finish_pty(
                    &mut pty,
                    &mut state,
                    &cfg,
                    &cache_path,
                    sync_worker.is_some(),
                    aur_updates_worker.is_some(),
                    pty_self_update,
                )?;
                pty_self_update = false;
            }
        }

        let refresh_updates = state.updates_refresh;
        if refresh_updates {
            state.updates_refresh = false;
        }

        if let Ok((pacnew_files, cached, cache_total, cache_reclaimable, checks, news)) =
            sys_rx.try_recv()
        {
            state.updates.pacnew_count = pacnew_files.len();
            state.updates.cache_total = cache_total;
            state.updates.cache_reclaimable = cache_reclaimable;
            state.system.pacnew_files = pacnew_files;
            state.system.cached_packages = cached;
            state.system.checks = checks;
            match news {
                Some(Ok(items)) => {
                    state.updates.news = items;
                    state.updates.news_status = app::state::NewsStatus::Ready;
                }
                Some(Err(())) => {
                    state.updates.news_status = app::state::NewsStatus::Failed;
                }
                None => {}
            }
        }

        if let Some(sys_action) = state.system.pending_action.take() {
            match sys_action {
                app::state::SystemAction::ExportManifest => {
                    let dest = crate::xdg::config_home().join("pacpad/manifest.toml");
                    if dry_run {
                        state.set_last_result(format!(
                            "[dry-run] would export manifest to {}",
                            dest.display()
                        ));
                    } else {
                        match run_export(pacman_conf, Some(&dest)) {
                            Ok(()) => state.set_last_result(format!(
                                "exported manifest to {}",
                                dest.display()
                            )),
                            Err(e) => state.set_last_result(format!("error exporting: {e}")),
                        }
                    }
                }
                app::state::SystemAction::InitConfig => {
                    let dest = crate::xdg::config_home().join("pacpad/config.toml");
                    if dest.exists() {
                        state.set_last_result(format!("{} already exists", dest.display()));
                    } else if dry_run {
                        state.set_last_result(format!(
                            "[dry-run] would write {}",
                            dest.display()
                        ));
                    } else {
                        let res = dest
                            .parent()
                            .map(std::fs::create_dir_all)
                            .transpose()
                            .and_then(|_| {
                                std::fs::write(&dest, crate::manifest::default_config_toml())
                            });
                        match res {
                            Ok(()) => {
                                state.set_last_result(format!("wrote {}", dest.display()))
                            }
                            Err(e) => state.set_last_result(format!("error writing config: {e}")),
                        }
                    }
                }
                app::state::SystemAction::RefreshChecks => {
                    let pacnew_files = alpm::pacnew::scan(Path::new("/etc"));
                    let cached = alpm::cache::scan_dir(&cfg.cache_dir());
                    let cache_total = alpm::cache::total_bytes(&cached);
                    let cache_reclaimable =
                        alpm::cache::total_bytes(&alpm::cache::reclaimable(&cached, cache_keep));
                    let checks = crate::diagnostics::run_checks(&cfg.db_path);
                    state.updates.pacnew_count = pacnew_files.len();
                    state.updates.cache_total = cache_total;
                    state.updates.cache_reclaimable = cache_reclaimable;
                    state.system.pacnew_files = pacnew_files;
                    state.system.cached_packages = cached;
                    state.system.checks = checks;
                    state.set_last_result("refreshed system checks".to_string());
                }
            }
        }

        if let Some(worker) = &sync_worker {
            while let Some(reply) = worker.try_recv() {
                state.apply_sync_reply(reply);
            }
            if refresh_updates {
                worker.refresh();
            }
        } else if refresh_updates {
            state.updates.status = app::state::UpdateCheckStatus::LocalOnly;
        }

        if let Some(worker) = &aur_updates_worker {
            while let Some(reply) = worker.try_recv() {
                state.apply_aur_updates_reply(reply);
            }
            if refresh_updates {
                let installed = state.foreign_installed();
                if installed.is_empty() {
                    state.updates.aur_updates.clear();
                    state.updates.aur_status = app::state::AurUpdateStatus::Ready;
                    state.recompute_updates();
                } else {
                    state.updates.aur_status = app::state::AurUpdateStatus::Checking;
                    worker.check(installed);
                }
            }
        }

        if let Some(worker) = &aur_worker {
            while let Some(reply) = worker.try_recv() {
                state.apply_aur_reply(reply);
            }
            if let Some(query) = state.aur_request_due() {
                worker.request(query.clone());
                state.mark_aur_requested(query);
            }
        }

        guard
            .terminal
            .draw(|frame| crate::ui::render(frame, &state))?;

        // Wake for the next animation frame, or sooner for input.
        let wait = app::state::until_next_tick(clock.elapsed());
        if event::poll(wait)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    if let Some(session) = pty.as_mut() {
                        // A running (or just-finished) command owns
                        // every keystroke, apart from the few the
                        // session keeps for its own overlay, scrollback
                        // and prompt cards (see `PtySession::handle_key`).
                        if session.handle_key(&key) == crate::txn::KeyOutcome::Close {
                            finish_pty(
                                &mut pty,
                                &mut state,
                                &cfg,
                                &cache_path,
                                sync_worker.is_some(),
                                aur_updates_worker.is_some(),
                                pty_self_update,
                            )?;
                            pty_self_update = false;
                        } else {
                            state.running = Some(session.snapshot());
                        }
                    } else if let Some(action) = app::input::map_key(&state, key) {
                        let before = state.tab;
                        app::actions::apply(&mut state, action);
                        if state.tab != before {
                            state.tab_changed_tick = Some(state.tick);
                        }
                    }
                }
                Event::Resize(cols, rows) => {
                    if let Some(session) = pty.as_mut() {
                        let (content_rows, content_cols) =
                            crate::ui::running_content_dims(cols, rows);
                        session.resize(content_rows, content_cols);
                    }
                }
                _ => {}
            }
        }

        // The only I/O in this whole chain outside the pty itself:
        // `apply()` above only ever populates `state.execute`/
        // `state.apps_action` (plain data) when the user confirms a
        // modal, requests a non-destructive package action, or
        // submits/removes/launches an Apps-tab entry; actually running
        // any of it happens here.
        if let Some(command) = state.execute.take() {
            if dry_run {
                state.set_last_result(format!("[dry-run] would run: {}", command.display));
            } else {
                let (cols, rows) = crossterm::terminal::size()?;
                let (content_rows, content_cols) = crate::ui::running_content_dims(cols, rows);
                let label = crate::txn::overlay_label(&command);
                pty_self_update = crate::txn::is_self_update(&command);
                let opts = crate::txn::SpawnOptions {
                    overlay: overlay && crate::txn::wants_overlay(&command),
                    english: overlay_english,
                    log: open_transaction_log(&label),
                    label,
                };
                pty = Some(crate::txn::PtySession::spawn(
                    &command,
                    content_rows,
                    content_cols,
                    opts,
                )?);
            }
        }

        if let Some(action) = state.apps_action.take() {
            let result = run_apps_action(
                action,
                &apps_dir,
                &launcher_config,
                omarchy.as_ref(),
                dry_run,
            );
            state.set_last_result(result);
            state.apps.reload(&apps_dir);
        }
    }

    Ok(())
}

/// Tears down a just-finished pty session: records its outcome in the
/// result banner the same way a completed dry-run or Apps-tab action
/// does, and re-derives the package index (a package transaction is
/// the one thing that can actually change what's installed).
fn finish_pty(
    pty: &mut Option<crate::txn::PtySession>,
    state: &mut AppState,
    cfg: &PacmanConfig,
    cache_path: &Path,
    has_sync_worker: bool,
    has_aur_updates: bool,
    self_update: bool,
) -> anyhow::Result<()> {
    let view = state.running.as_ref();
    let success = view.and_then(|v| v.finished);
    let label = view.map(|v| v.label.clone()).unwrap_or_default();
    let log = view.and_then(|v| v.log_path.clone());
    let mut message = match success {
        Some(false) => match log {
            Some(path) => format!("failed: {label} -- log at {path}"),
            None => format!("failed: {label}"),
        },
        Some(true) => format!("done: {label}"),
        None => format!("stopped: {label}"),
    };
    if success == Some(true) && self_update {
        if let Err(e) = refresh_desktop_after_self_update() {
            message = format!("done: {label} -- desktop entry not refreshed: {e}");
        }
    }
    state.set_last_result(message);
    *pty = None;
    state.running = None;

    // `load_cached` fingerprints every source file's mtime, so a run
    // that changed nothing (a cancelled/failed transaction) costs
    // nothing extra -- it just reuses the warm cache.
    let index = alpm::load_cached(cfg, cache_path)?;
    state.reload(index);
    if has_sync_worker {
        state.updates.status = app::state::UpdateCheckStatus::Checking;
    }
    if has_sync_worker || has_aur_updates {
        state.updates_refresh = true;
    }
    Ok(())
}

/// Executes one Apps-tab action and returns a short status line for
/// `state.last_result`. `--dry-run` short-circuits every branch that
/// would write or delete a `.desktop` file (matching the package write
/// path's own dry-run contract); launching is exempt, per this
/// module's own doc comment on [`Cli::dry_run`].
fn run_apps_action(
    action: AppsAction,
    apps_dir: &Path,
    config: &Config,
    omarchy: Option<&crate::omarchy::Omarchy>,
    dry_run: bool,
) -> String {
    match action {
        AppsAction::CreateWebapp(new) => {
            if dry_run {
                return format!("[dry-run] would create webapp {:?}", new.name);
            }
            match webapp::add(apps_dir, &new, config) {
                Ok(_) => format!("created webapp {:?}", new.name),
                Err(e) => format!("error creating webapp: {e}"),
            }
        }
        AppsAction::UpdateWebapp(path, new) => {
            if dry_run {
                return format!("[dry-run] would update webapp {:?}", new.name);
            }
            match webapp::update(&path, &new, config) {
                Ok(()) => format!("updated webapp {:?}", new.name),
                Err(e) => format!("error updating webapp: {e}"),
            }
        }
        AppsAction::CreateTui(new) => {
            if dry_run {
                return format!("[dry-run] would create tui app {:?}", new.name);
            }
            match tuiapp::add(apps_dir, &new, config) {
                Ok(_) => format!("created tui app {:?}", new.name),
                Err(e) => format!("error creating tui app: {e}"),
            }
        }
        AppsAction::UpdateTui(path, new) => {
            if dry_run {
                return format!("[dry-run] would update tui app {:?}", new.name);
            }
            match tuiapp::update(&path, &new, config) {
                Ok(()) => format!("updated tui app {:?}", new.name),
                Err(e) => format!("error updating tui app: {e}"),
            }
        }
        AppsAction::RemoveWebapp(path) => {
            if dry_run {
                return "[dry-run] would remove webapp".to_string();
            }
            match webapp::remove(&path) {
                Ok(()) => "removed webapp".to_string(),
                Err(e) => format!("error removing webapp: {e}"),
            }
        }
        AppsAction::RemoveTui(path) => {
            if dry_run {
                return "[dry-run] would remove tui app".to_string();
            }
            match tuiapp::remove(&path) {
                Ok(()) => "removed tui app".to_string(),
                Err(e) => format!("error removing tui app: {e}"),
            }
        }
        AppsAction::RemoveOmarchy(kind, path) => {
            let Some(name) = crate::omarchy::launcher_id(&path) else {
                return "error: launcher has no name".to_string();
            };
            let script = crate::omarchy::remove_script(kind);
            if dry_run {
                return format!("[dry-run] would run {script} {name:?}");
            }
            let program = match (crate::which::which(script), omarchy) {
                (Some(_), _) | (None, None) => PathBuf::from(script),
                (None, Some(o)) => o.root.join("bin").join(script),
            };
            // Omarchy's script, not pacpad, decides what to delete:
            // it re-finds the launcher by name and also removes the
            // icon it downloaded. Its desktop notification is
            // redundant with pacpad's own status line.
            match OsCommand::new(&program)
                .arg(&name)
                .env("OMARCHY_REMOVE_NOTIFY", "false")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
            {
                Ok(s) if s.success() => format!("removed {name:?} with {script}"),
                Ok(s) => format!("error: {script} {name:?} failed ({s})"),
                Err(e) => format!("error running {script}: {e}"),
            }
        }
        AppsAction::Launch(exec) => {
            launch_detached(&exec);
            "launched".to_string()
        }
    }
}

/// Spawns `exec` (a shell-line `Exec=` string, exactly as stored)
/// through `sh -c`, fully detached: no wait, stdio redirected to
/// `/dev/null` so the launched app's own output never interleaves
/// with pacpad's live TUI frame. A launch failure is swallowed rather
/// than surfaced as an error -- a bad launcher (moved binary, missing
/// terminal) is discoverable by trying it, not something that should
/// crash or block the TUI.
fn launch_detached(exec: &str) {
    let _ = OsCommand::new("sh")
        .arg("-c")
        .arg(exec)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

#[derive(Serialize)]
struct SearchHitJson<'a> {
    name: &'a str,
    version: Option<&'a str>,
    repo: Option<&'a str>,
    installed: bool,
    foreign: bool,
    description: &'a str,
    matched_description: bool,
}

fn run_search(pacman_conf: &Path, query: &str, all: bool, json: bool) -> anyhow::Result<()> {
    let index = load_index(pacman_conf)?;

    let hits = alpm::search(&index.entries, query);
    let limit = if all { hits.len() } else { 20.min(hits.len()) };

    if json {
        let items: Vec<SearchHitJson<'_>> = hits[..limit]
            .iter()
            .map(|hit| {
                let e = hit.entry;
                SearchHitJson {
                    name: &e.name,
                    version: e.version(),
                    repo: e.repo(),
                    installed: e.is_installed(),
                    foreign: e.is_foreign(),
                    description: e.description(),
                    matched_description: hit.matched_description,
                }
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }

    if hits.is_empty() {
        println!("no matches for {query:?}");
        return Ok(());
    }

    let suffix = if all || hits.len() <= limit {
        String::new()
    } else {
        format!(" (showing {limit})")
    };
    println!("{} match(es){}:", hits.len(), suffix);
    for hit in &hits[..limit] {
        let e = hit.entry;
        let status = if e.is_installed() {
            if e.is_foreign() {
                "installed, foreign"
            } else {
                "installed"
            }
        } else {
            "not installed"
        };
        let repo = e.repo().unwrap_or("-");
        let version = e.version().unwrap_or("?");
        println!("  {:<24} {:<14} [{:<8}] {}", e.name, version, repo, status);
        if hit.matched_description {
            println!("      ↳ {}", e.description());
        }
    }

    let counts = index.counts();
    eprintln!(
        "\n{} installed ({} explicit, {} dependency, {} foreign, {} orphan)",
        counts.total, counts.explicit, counts.dependency, counts.foreign, counts.orphan
    );

    Ok(())
}

fn run_news(limit: usize, json: bool) -> anyhow::Result<()> {
    let cache_path = cache_dir().join("news.json");
    let items = if let Some(mut cached) = alpm::news::load_cached(&cache_path, NEWS_CACHE_TTL) {
        cached.truncate(limit);
        cached
    } else {
        let fetched = alpm::news::fetch_latest(limit)?;
        let _ = alpm::news::save_cache(&cache_path, &fetched);
        fetched
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&items)?);
        return Ok(());
    }

    if items.is_empty() {
        println!("(no news items)");
        return Ok(());
    }
    for item in &items {
        println!("{}", item.title);
        if !item.pub_date.is_empty() {
            println!("  {}", item.pub_date);
        }
        if !item.link.is_empty() {
            println!("  {}", item.link);
        }
        if !item.summary.is_empty() {
            println!("  {}", item.summary);
        }
        println!();
    }
    Ok(())
}

fn run_pacnew(json: bool) -> anyhow::Result<()> {
    let files = alpm::pacnew::scan(Path::new(alpm::pacnew::DEFAULT_ROOT));
    if json {
        println!("{}", serde_json::to_string_pretty(&files)?);
        return Ok(());
    }
    if files.is_empty() {
        println!("no .pacnew or .pacsave files found");
        return Ok(());
    }
    for f in &files {
        let tag = match f.kind {
            alpm::pacnew::PacnewKind::Pacnew => "pacnew",
            alpm::pacnew::PacnewKind::Pacsave => "pacsave",
        };
        println!("[{tag}] {} (original: {})", f.path.display(), f.original.display());
    }
    Ok(())
}

#[derive(Serialize)]
struct CacheReportJson {
    cache_dir: PathBuf,
    total_packages: usize,
    total_bytes: u64,
    keep: usize,
    reclaimable_packages: usize,
    reclaimable_bytes: u64,
}

fn run_cache(
    pacman_conf: &Path,
    keep: usize,
    clean: bool,
    dry_run: bool,
    json: bool,
) -> anyhow::Result<()> {
    let cfg = PacmanConfig::load(pacman_conf)?;
    let dir = cfg.cache_dir();
    let packages = alpm::cache::scan_dir(&dir);
    let total = alpm::cache::total_bytes(&packages);
    let old = alpm::cache::reclaimable(&packages, keep);
    let reclaimable = alpm::cache::total_bytes(&old);

    if json {
        let report = CacheReportJson {
            cache_dir: dir.clone(),
            total_packages: packages.len(),
            total_bytes: total,
            keep,
            reclaimable_packages: old.len(),
            reclaimable_bytes: reclaimable,
        };
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        println!("Cache dir   : {}", dir.display());
        println!(
            "Total       : {} ({} archives)",
            alpm::cache::format_bytes(total),
            packages.len()
        );
        println!(
            "Reclaimable : {} ({} archives, keeping {keep})",
            alpm::cache::format_bytes(reclaimable),
            old.len()
        );
    }

    if clean {
        let keep_str = keep.to_string();
        if dry_run {
            println!("[dry-run] would run: sudo paccache -rk {keep_str}");
        } else {
            let status = OsCommand::new("sudo")
                .args(["paccache", "-rk", &keep_str])
                .status()?;
            if !status.success() {
                anyhow::bail!("paccache exited with {status}");
            }
        }
    }
    Ok(())
}

fn run_downgrade(
    pacman_conf: &Path,
    package: &str,
    version: Option<&str>,
    dry_run: bool,
    json: bool,
) -> anyhow::Result<()> {
    let cfg = PacmanConfig::load(pacman_conf)?;
    let dir = cfg.cache_dir();
    let packages = alpm::cache::scan_dir(&dir);
    let versions = alpm::cache::versions_for(&packages, package);

    if let Some(target_ver) = version {
        let pkg = versions
            .iter()
            .find(|p| p.version == target_ver)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "no cached version {target_ver:?} for {package:?} in {}",
                    dir.display()
                )
            })?;
        if dry_run {
            println!("[dry-run] would run: sudo pacman -U {}", pkg.path.display());
            return Ok(());
        }
        let status = OsCommand::new("sudo")
            .args(["pacman", "-U"])
            .arg(&pkg.path)
            .status()?;
        if !status.success() {
            anyhow::bail!("pacman -U exited with {status}");
        }
        return Ok(());
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&versions)?);
        return Ok(());
    }
    if versions.is_empty() {
        println!("no cached versions for {package:?} in {}", dir.display());
        return Ok(());
    }
    println!("Cached versions for {package}:");
    for p in versions {
        println!(
            "  {:<20} {:>10}  {}",
            p.version,
            alpm::cache::format_bytes(p.size),
            p.path.display()
        );
    }
    Ok(())
}

fn run_owns(path: &str) -> anyhow::Result<ExitCode> {
    let output = OsCommand::new("pacman").args(["-Qo", path]).output()?;
    if !output.stdout.is_empty() {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    if !output.stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&output.stderr));
    }
    let code = output.status.code().unwrap_or(1) as u8;
    Ok(ExitCode::from(code))
}

fn run_doctor(pacman_conf: &Path, json: bool) -> anyhow::Result<()> {
    let cfg = PacmanConfig::load(pacman_conf)?;
    let results = crate::diagnostics::run_checks(&cfg.db_path);
    if json {
        println!("{}", serde_json::to_string_pretty(&results)?);
        return Ok(());
    }
    for r in &results {
        let status = if r.ok { "OK" } else { "WARN" };
        println!("[{status:<4}] {}: {}", r.name, r.detail);
        if let Some(hint) = &r.hint {
            println!("       hint: {hint}");
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct BundleJson {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    packages: &'static [&'static str],
}

fn run_bundle(
    pacman_conf: &Path,
    action: BundleCommand,
    dry_run: bool,
    json: bool,
) -> anyhow::Result<()> {
    match action {
        BundleCommand::List => {
            let bundles = crate::bundles::all();
            if json {
                let payload: Vec<BundleJson> = bundles
                    .iter()
                    .map(|b| BundleJson {
                        id: b.id,
                        name: b.name,
                        description: b.description,
                        packages: b.packages,
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&payload)?);
            } else {
                for b in bundles {
                    println!("{:<18} {} -- {}", b.id, b.name, b.description);
                    println!("                   {}", b.packages.join(" "));
                }
            }
        }
        BundleCommand::Install { id } => {
            let bundle = crate::bundles::find(&id)
                .ok_or_else(|| anyhow::anyhow!("unknown bundle {id:?}"))?;
            let index = load_index(pacman_conf)?;
            let mut available = Vec::new();
            let mut missing = Vec::new();
            for &pkg in bundle.packages {
                if index.entries.iter().any(|e| e.name == pkg && e.sync.is_some()) {
                    available.push(pkg);
                } else {
                    missing.push(pkg);
                }
            }
            if !missing.is_empty() {
                eprintln!(
                    "warning: skipping package(s) not in sync repos: {}",
                    missing.join(", ")
                );
            }
            if available.is_empty() {
                anyhow::bail!("no packages from bundle {id:?} are available in configured repos");
            }
            if dry_run {
                println!(
                    "[dry-run] would run: sudo pacman -S --needed {}",
                    available.join(" ")
                );
                return Ok(());
            }
            let status = OsCommand::new("sudo")
                .args(["pacman", "-S", "--needed"])
                .args(&available)
                .status()?;
            if !status.success() {
                anyhow::bail!("pacman -S exited with {status}");
            }
        }
    }
    Ok(())
}

fn run_export(pacman_conf: &Path, output: Option<&Path>) -> anyhow::Result<()> {
    use crate::alpm::InstallReason;
    use crate::manifest::{Manifest, ManifestTuiApp, ManifestWebapp};

    let index = load_index(pacman_conf)?;
    let mut packages: Vec<String> = index
        .entries
        .iter()
        .filter(|e| e.reason() == Some(InstallReason::Explicit) && !e.is_foreign())
        .map(|e| e.name.clone())
        .collect();
    packages.sort();

    let mut foreign: Vec<String> = index
        .entries
        .iter()
        .filter(|e| e.is_foreign())
        .map(|e| e.name.clone())
        .collect();
    foreign.sort();

    let apps_dir = crate::xdg::applications_dir();
    let webapps = webapp::list(&apps_dir)
        .into_iter()
        .filter_map(|e| {
            Some(ManifestWebapp {
                name: e.name,
                url: e.url?,
                icon: e.icon.map(|p| p.display().to_string()),
            })
        })
        .collect();
    let tuiapps = tuiapp::list(&apps_dir)
        .into_iter()
        .filter_map(|e| {
            Some(ManifestTuiApp {
                name: e.name,
                command: e.command?,
                style: "float".to_string(),
                icon: e.icon.map(|p| p.display().to_string()),
            })
        })
        .collect();

    let manifest = Manifest {
        packages,
        foreign,
        webapps,
        tuiapps,
    };

    if let Some(path) = output {
        manifest.save(path)?;
        println!("exported {}", path.display());
    } else {
        print!("{}", manifest.to_toml()?);
    }
    Ok(())
}

fn run_sync(pacman_conf: &Path, file: &Path, dry_run: bool) -> anyhow::Result<()> {
    let manifest = crate::manifest::Manifest::load(file)?;
    let index = load_index(pacman_conf)?;
    let installed_names: Vec<String> = index
        .entries
        .iter()
        .filter(|e| e.is_installed())
        .map(|e| e.name.clone())
        .collect();
    let apps_dir = crate::xdg::applications_dir();
    let existing_webapps: Vec<String> = webapp::list(&apps_dir)
        .into_iter()
        .map(|e| e.name)
        .collect();
    let existing_tuiapps: Vec<String> = tuiapp::list(&apps_dir)
        .into_iter()
        .map(|e| e.name)
        .collect();

    let diff = crate::manifest::diff(&manifest, &installed_names, &existing_webapps, &existing_tuiapps);
    println!(
        "Missing: {} repo, {} foreign, {} webapp, {} tui app",
        diff.missing_repo.len(),
        diff.missing_foreign.len(),
        diff.missing_webapps.len(),
        diff.missing_tuiapps.len()
    );

    if !diff.missing_repo.is_empty() {
        println!("  repo    : {}", diff.missing_repo.join(" "));
        if dry_run {
            println!(
                "[dry-run] would run: sudo pacman -S --needed {}",
                diff.missing_repo.join(" ")
            );
        } else {
            let status = OsCommand::new("sudo")
                .args(["pacman", "-S", "--needed"])
                .args(&diff.missing_repo)
                .status()?;
            if !status.success() {
                anyhow::bail!("pacman -S exited with {status}");
            }
        }
    }

    if !diff.missing_foreign.is_empty() {
        println!("  foreign : {}", diff.missing_foreign.join(" "));
        let config = Config::load();
        if let Some(helper) = crate::aur::helper::detect(&config) {
            if dry_run {
                println!(
                    "[dry-run] would run: {helper} -S --needed {}",
                    diff.missing_foreign.join(" ")
                );
            } else {
                let status = OsCommand::new(&helper)
                    .args(["-S", "--needed"])
                    .args(&diff.missing_foreign)
                    .status()?;
                if !status.success() {
                    anyhow::bail!("{helper} -S exited with {status}");
                }
            }
        } else {
            eprintln!("warning: no AUR helper detected; skipping foreign packages");
        }
    }

    for app in &diff.missing_webapps {
        println!("  webapp  : {} ({})", app.name, app.url);
    }
    for app in &diff.missing_tuiapps {
        println!("  tui     : {} ({})", app.name, app.command);
    }
    Ok(())
}

fn run_config_command(action: ConfigCommand, dry_run: bool) -> anyhow::Result<()> {
    match action {
        ConfigCommand::Init { force } => {
            let path = crate::xdg::config_home().join("pacpad").join("config.toml");
            if path.exists() && !force {
                anyhow::bail!("{} already exists (pass --force to overwrite)", path.display());
            }
            if dry_run {
                println!("[dry-run] would write {}", path.display());
                return Ok(());
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&path, crate::manifest::default_config_toml())?;
            println!("wrote {}", path.display());
        }
    }
    Ok(())
}

fn run_webapp_command(action: WebappCommand, dry_run: bool) -> anyhow::Result<()> {
    let apps_dir = crate::xdg::applications_dir();
    let config = Config::load();

    match action {
        WebappCommand::Add { name, url, icon } => {
            let new = webapp::NewWebapp {
                name: name.clone(),
                url: url.clone(),
                icon,
            };
            if dry_run {
                println!("[dry-run] would create webapp {name:?} ({url})");
                return Ok(());
            }
            let path = webapp::add(&apps_dir, &new, &config)?;
            println!("created {}", path.display());
        }
        WebappCommand::Remove { name } => {
            let entries = webapp::list(&apps_dir);
            let entry = find_by_name(&entries, &name)
                .ok_or_else(|| anyhow::anyhow!("no pacpad-managed webapp named {name:?}"))?;
            if dry_run {
                println!("[dry-run] would remove {}", entry.path.display());
                return Ok(());
            }
            webapp::remove(&entry.path)?;
            println!("removed {name:?}");
        }
        WebappCommand::List => print_entries(&webapp::list(&apps_dir)),
    }
    Ok(())
}

fn run_tui_command(action: TuiCommand, dry_run: bool) -> anyhow::Result<()> {
    let apps_dir = crate::xdg::applications_dir();
    let config = Config::load();

    match action {
        TuiCommand::Add {
            name,
            command,
            icon,
            float: _,
            tile,
        } => {
            let style = if tile {
                WindowStyle::Tile
            } else {
                WindowStyle::Float
            };
            let new = tuiapp::NewTuiApp {
                name: name.clone(),
                command: command.clone(),
                style,
                icon,
            };
            if dry_run {
                println!("[dry-run] would create tui app {name:?} ({command})");
                return Ok(());
            }
            let path = tuiapp::add(&apps_dir, &new, &config)?;
            println!("created {}", path.display());
        }
        TuiCommand::Remove { name } => {
            let entries = tuiapp::list(&apps_dir);
            let entry = find_by_name(&entries, &name)
                .ok_or_else(|| anyhow::anyhow!("no pacpad-managed tui app named {name:?}"))?;
            if dry_run {
                println!("[dry-run] would remove {}", entry.path.display());
                return Ok(());
            }
            tuiapp::remove(&entry.path)?;
            println!("removed {name:?}");
        }
        TuiCommand::List => print_entries(&tuiapp::list(&apps_dir)),
    }
    Ok(())
}

fn find_by_name<'a>(entries: &'a [ManagedEntry], name: &str) -> Option<&'a ManagedEntry> {
    entries.iter().find(|e| e.name == name)
}

fn run_desktop_command(action: DesktopCommand, dry_run: bool) -> anyhow::Result<()> {
    let data_home = crate::xdg::data_home();
    let icon = crate::desktop::icon_path_in(&data_home);
    let desktop = crate::desktop::desktop_path_in(&data_home);
    match action {
        DesktopCommand::Install => {
            if dry_run {
                println!("[dry-run] would install {}", icon.display());
                println!("[dry-run] would install {}", desktop.display());
                return Ok(());
            }
            crate::desktop::install_in(&data_home)?;
            println!("installed {}", icon.display());
            println!("installed {}", desktop.display());
        }
        DesktopCommand::Uninstall => {
            if dry_run {
                println!("[dry-run] would remove {}", icon.display());
                println!("[dry-run] would remove {}", desktop.display());
                return Ok(());
            }
            crate::desktop::uninstall_in(&data_home)?;
            println!("removed {}", icon.display());
            println!("removed {}", desktop.display());
        }
    }
    Ok(())
}

/// Chooses which binary should run `desktop install` after a successful
/// self-update: the freshly installed `pacpad` on `$PATH` first, else
/// this process's executable -- stripping Linux's `" (deleted)"`
/// suffix, which the kernel appends after the replaced executable is
/// unlinked.
fn desktop_install_binary(
    on_path: Option<PathBuf>,
    current_exe: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(path) = on_path {
        return Some(path);
    }
    current_exe.map(|path| {
        let lossy = path.to_string_lossy();
        if let Some(stripped) = lossy.strip_suffix(" (deleted)") {
            PathBuf::from(stripped)
        } else {
            path
        }
    })
}

/// Runs the newly installed binary's `desktop install` so the refreshed
/// icon/desktop entry come from the new release, not this old process's
/// embedded copies. Only falls back in-process when that cannot spawn.
fn refresh_desktop_after_self_update() -> anyhow::Result<()> {
    let binary =
        desktop_install_binary(crate::which::which("pacpad"), std::env::current_exe().ok());
    if let Some(binary) = binary {
        match OsCommand::new(&binary)
            .args(["desktop", "install"])
            .status()
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(status) => {
                anyhow::bail!("{} desktop install exited with {status}", binary.display());
            }
            Err(_) => {}
        }
    }
    crate::desktop::install()
}

fn print_entries(entries: &[ManagedEntry]) {
    if entries.is_empty() {
        println!("(none)");
        return;
    }
    for e in entries {
        let target = e.url.as_deref().or(e.command.as_deref()).unwrap_or("");
        println!("  {:<24} {}", e.name, target);
    }
}

fn cache_dir() -> PathBuf {
    crate::xdg::cache_home().join("pacpad")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_update_refresh_prefers_pacpad_on_path() {
        assert_eq!(
            desktop_install_binary(
                Some(PathBuf::from("/usr/bin/pacpad")),
                Some(PathBuf::from("/old/pacpad")),
            ),
            Some(PathBuf::from("/usr/bin/pacpad"))
        );
    }

    #[test]
    fn self_update_refresh_falls_back_to_current_exe_and_strips_deleted_suffix() {
        assert_eq!(
            desktop_install_binary(None, Some(PathBuf::from("/usr/bin/pacpad"))),
            Some(PathBuf::from("/usr/bin/pacpad"))
        );
        assert_eq!(
            desktop_install_binary(None, Some(PathBuf::from("/usr/bin/pacpad (deleted)"))),
            Some(PathBuf::from("/usr/bin/pacpad"))
        );
        assert_eq!(desktop_install_binary(None, None), None);
    }
}
