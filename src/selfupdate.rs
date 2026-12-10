//! pacpad's own update check: on launch, at most once a day, ask
//! GitHub for the latest release of pacpad, and when it is newer than
//! this build, offer to install it with one keypress (`U`).
//!
//! Only installs that `scripts/install.sh` made can update this way:
//! the `pacpad-bin` package (its default) and the `--local` binary in
//! `~/.local/bin`. The update runs that same script, bundled into the
//! binary, through the confirm modal and the overlay like any other
//! transaction, so the person sees the exact command first and the
//! release's sha256 is still checked. The `pacpad` and `pacpad-git`
//! packages, and any other build (cargo, a checkout), are left alone:
//! whatever built them is what should update them.
//!
//! The network call runs on its own thread (see [`spawn_check`]); a
//! slow or offline GitHub never delays startup, and every failure just
//! means no notice.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime};

use serde::Deserialize;

use crate::txn::PlannedCommand;

pub const REPO: &str = "ric-v/pacpad";
pub const DEFAULT_API_BASE: &str = "https://api.github.com";
/// How long a check's answer is reused before GitHub is asked again.
/// GitHub allows 60 unauthenticated API calls an hour per address, so
/// this also keeps pacpad well clear of that.
pub const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// This build's version.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// `scripts/install.sh`, run with `bash -c` to perform the update.
pub const INSTALL_SCRIPT: &str = include_str!("../scripts/install.sh");
/// `$0` for the bundled script, and how the overlay recognises the run.
pub const SCRIPT_NAME: &str = "pacpad-self-update";
/// What the overlay and the result banner call the run.
pub const LABEL: &str = "Updating pacpad";
const MAX_BODY_BYTES: u64 = 1024 * 1024;

/// How this copy of pacpad was installed, which decides whether it
/// can update itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Install {
    /// The `pacpad-bin` package (install.sh's default, or the AUR's).
    BinPackage,
    /// A binary install.sh put in `<prefix>/bin` with `--local`.
    Local { prefix: PathBuf },
    /// The `pacpad` or `pacpad-git` package: built from source, so
    /// its own PKGBUILD (or an AUR helper) updates it.
    SourcePackage(String),
    /// Anything else: `cargo install`, a checkout's `target/`, a
    /// distro package under another name. No update check.
    Other,
}

impl Install {
    /// Whether pacpad should check for, and offer, updates.
    pub fn can_self_update(&self) -> bool {
        matches!(self, Install::BinPackage | Install::Local { .. })
    }
}

/// Works out the install from the running binary's path and the
/// installed package names. `home` is `$HOME`, for the `--local`
/// default of `~/.local/bin`.
pub fn detect_install(exe: &Path, installed: impl Fn(&str) -> bool, home: &Path) -> Install {
    if exe == Path::new("/usr/bin/pacpad") {
        if installed("pacpad-bin") {
            return Install::BinPackage;
        }
        for name in ["pacpad-git", "pacpad"] {
            if installed(name) {
                return Install::SourcePackage(name.to_string());
            }
        }
        return Install::Other;
    }
    let local = home.join(".local");
    if exe == local.join("bin").join("pacpad") {
        return Install::Local { prefix: local };
    }
    Install::Other
}

/// The command that installs release `tag` over this install: the
/// bundled install.sh with `--version`, plus `--local --prefix` for a
/// local binary. Shown in the confirm modal as the script's options,
/// not the script's whole text.
pub fn plan_command(tag: &str, local_prefix: Option<&str>) -> PlannedCommand {
    let mut opts = vec!["--version".to_string(), tag.to_string()];
    if let Some(prefix) = local_prefix {
        opts.extend([
            "--local".to_string(),
            "--prefix".to_string(),
            prefix.to_string(),
        ]);
    }
    let mut args = vec![
        "-c".to_string(),
        INSTALL_SCRIPT.to_string(),
        SCRIPT_NAME.to_string(),
    ];
    args.extend(opts.iter().cloned());
    PlannedCommand {
        program: "bash".to_string(),
        args,
        display: format!("install.sh {} (bundled with pacpad)", opts.join(" ")),
    }
}

/// Whether a planned command is a pacpad self-update.
pub fn is_self_update(cmd: &PlannedCommand) -> bool {
    cmd.program == "bash" && cmd.args.get(2).is_some_and(|a| a == SCRIPT_NAME)
}

#[derive(Deserialize)]
struct LatestRelease {
    tag_name: String,
}

/// The tag of `/repos/{repo}/releases/latest`, which GitHub already
/// limits to published, non-prerelease releases.
pub fn parse_latest(body: &str) -> anyhow::Result<String> {
    let r: LatestRelease = serde_json::from_str(body)
        .map_err(|e| anyhow::anyhow!("malformed GitHub response: {e}"))?;
    if !r.tag_name.starts_with('v') || r.tag_name.len() < 2 {
        anyhow::bail!("unexpected release tag {:?}", r.tag_name);
    }
    Ok(r.tag_name)
}

/// Whether release `tag` (`v1.2.3`) is newer than version `current`,
/// compared the way pacman compares package versions.
pub fn is_newer(tag: &str, current: &str) -> bool {
    let latest = tag.trim_start_matches('v');
    crate::alpm::vercmp::vercmp(latest, current) == std::cmp::Ordering::Greater
}

pub fn latest_url(api_base: &str) -> String {
    format!(
        "{}/repos/{REPO}/releases/latest",
        api_base.trim_end_matches('/')
    )
}

/// An agent with a short timeout, as for the AUR.
pub fn default_agent() -> ureq::Agent {
    crate::aur::rpc::default_agent()
}

fn fetch_latest(agent: &ureq::Agent, api_base: &str) -> anyhow::Result<String> {
    let mut resp = agent
        .get(&latest_url(api_base))
        .header("Accept", "application/vnd.github+json")
        .header("User-Agent", &format!("pacpad/{CURRENT}"))
        .call()
        .map_err(|e| anyhow::anyhow!("GitHub request failed: {e}"))?;
    let mut body = String::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_BODY_BYTES)
        .read_to_string(&mut body)
        .map_err(|e| anyhow::anyhow!("reading GitHub response: {e}"))?;
    parse_latest(&body)
}

/// The latest release tag, from `cache` if it was written less than
/// [`CHECK_INTERVAL`] ago, otherwise from GitHub. A failed request is
/// cached too (as an empty file), so an offline machine asks once a
/// day rather than on every launch. `None` means "don't know".
pub fn latest_cached(
    agent: &ureq::Agent,
    api_base: &str,
    cache: &Path,
    now: SystemTime,
) -> Option<String> {
    let fresh = std::fs::metadata(cache)
        .and_then(|m| m.modified())
        .ok()
        .is_some_and(|written| cache_is_fresh(written, now));
    if fresh {
        let tag = std::fs::read_to_string(cache).ok()?;
        let tag = tag.trim();
        return (!tag.is_empty()).then(|| tag.to_string());
    }
    let result = fetch_latest(agent, api_base).ok();
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(cache, result.as_deref().unwrap_or(""));
    result
}

/// Whether a cache written at `written` still answers at `now`. A
/// write slightly after `now` (the clock moved on, or `now` was taken
/// first) is fresh; one far in the future, from a wrong clock, is not,
/// so a bad mtime can't silence the check forever.
fn cache_is_fresh(written: SystemTime, now: SystemTime) -> bool {
    match now.duration_since(written) {
        Ok(age) => age < CHECK_INTERVAL,
        Err(ahead) => ahead.duration() < CHECK_INTERVAL,
    }
}

/// Checks on a background thread. The receiver yields one message:
/// the newer release's tag, or `None` when there is nothing to offer.
pub fn spawn_check(
    agent: ureq::Agent,
    api_base: String,
    cache: PathBuf,
) -> Receiver<Option<String>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let newer = latest_cached(&agent, &api_base, &cache, SystemTime::now())
            .filter(|tag| is_newer(tag, CURRENT));
        let _ = tx.send(newer);
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aur::rpc::tests::{stub, test_agent};
    use std::sync::atomic::Ordering;

    const LATEST: &str =
        r#"{"tag_name":"v0.2.0","name":"v0.2.0","draft":false,"prerelease":false}"#;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pacpad-selfupdate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("latest-release")
    }

    #[test]
    fn cache_freshness_tolerates_a_write_just_after_now() {
        let now = SystemTime::now();
        assert!(cache_is_fresh(now, now));
        assert!(cache_is_fresh(now + Duration::from_millis(5), now));
        assert!(cache_is_fresh(now - Duration::from_secs(3600), now));
        assert!(!cache_is_fresh(
            now - CHECK_INTERVAL - Duration::from_secs(1),
            now
        ));
        assert!(!cache_is_fresh(now + CHECK_INTERVAL * 2, now));
    }

    #[test]
    fn newer_compares_like_pacman() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("v0.10.0", "0.9.0"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.2.0"));
    }

    #[test]
    fn parses_the_latest_release_tag() {
        assert_eq!(parse_latest(LATEST).unwrap(), "v0.2.0");
        assert!(parse_latest("{}").is_err());
        assert!(parse_latest(r#"{"tag_name":"nightly"}"#).is_err());
    }

    #[test]
    fn detects_how_pacpad_was_installed() {
        let home = Path::new("/home/me");
        let usr = Path::new("/usr/bin/pacpad");
        assert_eq!(
            detect_install(usr, |n| n == "pacpad-bin", home),
            Install::BinPackage
        );
        assert_eq!(
            detect_install(usr, |n| n == "pacpad-git", home),
            Install::SourcePackage("pacpad-git".into())
        );
        assert_eq!(
            detect_install(usr, |n| n == "pacpad", home),
            Install::SourcePackage("pacpad".into())
        );
        assert_eq!(detect_install(usr, |_| false, home), Install::Other);
        assert_eq!(
            detect_install(Path::new("/home/me/.local/bin/pacpad"), |_| false, home),
            Install::Local {
                prefix: PathBuf::from("/home/me/.local")
            }
        );
        let cargo = Path::new("/home/me/.cargo/bin/pacpad");
        assert_eq!(detect_install(cargo, |_| true, home), Install::Other);
        let dev = Path::new("/home/me/pacpad/target/release/pacpad");
        assert_eq!(detect_install(dev, |_| true, home), Install::Other);

        assert!(Install::BinPackage.can_self_update());
        assert!(!Install::SourcePackage("pacpad".into()).can_self_update());
        assert!(!Install::Other.can_self_update());
    }

    #[test]
    fn the_update_runs_the_bundled_install_script() {
        let cmd = plan_command("v0.2.0", None);
        assert_eq!(cmd.program, "bash");
        assert_eq!(cmd.args[0], "-c");
        assert!(cmd.args[1].contains("makepkg -si"));
        assert_eq!(
            &cmd.args[2..],
            ["pacpad-self-update", "--version", "v0.2.0"]
        );
        assert_eq!(
            cmd.display,
            "install.sh --version v0.2.0 (bundled with pacpad)"
        );
        assert!(is_self_update(&cmd));

        let local = plan_command("v0.2.0", Some("/home/me/.local"));
        assert_eq!(
            &local.args[3..],
            [
                "--version",
                "v0.2.0",
                "--local",
                "--prefix",
                "/home/me/.local"
            ]
        );
        assert!(local.display.contains("--local --prefix /home/me/.local"));
    }

    #[test]
    fn asks_github_once_then_reuses_the_answer() {
        let s = stub(200, LATEST, Duration::ZERO);
        let cache = temp("fresh");
        let agent = test_agent(Duration::from_secs(5));
        let now = SystemTime::now();
        assert_eq!(
            latest_cached(&agent, &s.base, &cache, now).as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            latest_cached(&agent, &s.base, &cache, now).as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(s.hits.load(Ordering::SeqCst), 1);
        assert!(s
            .last_request
            .lock()
            .unwrap()
            .starts_with("GET /repos/ric-v/pacpad/releases/latest"));

        // A day later it asks again.
        let later = now + CHECK_INTERVAL + Duration::from_secs(1);
        latest_cached(&agent, &s.base, &cache, later);
        assert_eq!(s.hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failed_check_is_quiet_and_not_retried_until_tomorrow() {
        let s = stub(404, r#"{"message":"Not Found"}"#, Duration::ZERO);
        let cache = temp("fail");
        let agent = test_agent(Duration::from_secs(5));
        let now = SystemTime::now();
        assert_eq!(latest_cached(&agent, &s.base, &cache, now), None);
        assert_eq!(latest_cached(&agent, &s.base, &cache, now), None);
        assert_eq!(s.hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_background_check_only_reports_a_newer_release() {
        let s = stub(200, LATEST, Duration::ZERO);
        let rx = spawn_check(
            test_agent(Duration::from_secs(5)),
            s.base.clone(),
            temp("spawn"),
        );
        let got = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        // CURRENT is this crate's version; the stub's v0.2.0 is newer
        // only while the crate is older than that.
        assert_eq!(got.is_some(), is_newer("v0.2.0", CURRENT));

        let same = format!(r#"{{"tag_name":"v{CURRENT}"}}"#);
        let s = stub(200, Box::leak(same.into_boxed_str()), Duration::ZERO);
        let rx = spawn_check(
            test_agent(Duration::from_secs(5)),
            s.base.clone(),
            temp("same"),
        );
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), None);
    }
}
