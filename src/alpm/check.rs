//! Refreshes pacman sync databases into a private, unprivileged cache
//! directory on a background thread -- the same safe technique
//! `checkupdates` uses (`fakeroot -- pacman -Sy --dbpath <private>`),
//! without needing root and without mutating `/var/lib/pacman/sync/`
//! (which would create a partial-upgrade hazard if left out of sync
//! with installed packages).
//!
//! Because `<private>/sync/*.db` persists across runs under the cache
//! directory, pacman uses HTTP `If-Modified-Since` and skips
//! re-downloading unchanged repos.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use super::sync::{read_all_sync_dbs, SyncPackage};
use super::vercmp::vercmp;

const LATEST_RELEASE_URL: &str = "https://github.com/ric-v/pacpad/releases/latest";

#[derive(Debug, Clone)]
pub struct SyncReply {
    pub result: Result<Vec<SyncPackage>, String>,
    /// Newer pacpad version available on GitHub Releases (e.g. `"0.2.2"`),
    /// if strictly newer than `CARGO_PKG_VERSION`.
    pub self_update: Option<String>,
}

pub struct SyncWorker {
    requests: Sender<()>,
    replies: Receiver<SyncReply>,
}

impl SyncWorker {
    /// Spawns a background worker that syncs into `db_path` using
    /// `pacman_conf` and reads `repos` back as `SyncPackage`s, and also
    /// checks GitHub Releases for a newer pacpad version.
    /// Automatically queues an initial check on startup.
    pub fn spawn(pacman_conf: PathBuf, repos: Vec<String>, db_path: PathBuf) -> Self {
        let worker = Self::spawn_with(move || SyncReply {
            result: sync_and_read(&pacman_conf, &repos, &db_path),
            self_update: check_self_update(env!("CARGO_PKG_VERSION")),
        });
        worker.refresh();
        worker
    }

    /// Testable constructor taking a custom sync function.
    pub fn spawn_with<F>(sync_fn: F) -> Self
    where
        F: Fn() -> SyncReply + Send + 'static,
    {
        let (req_tx, req_rx) = mpsc::channel::<()>();
        let (rep_tx, rep_rx) = mpsc::channel::<SyncReply>();
        thread::spawn(move || {
            while req_rx.recv().is_ok() {
                // Coalesce multiple queued refresh requests into one run.
                loop {
                    match req_rx.try_recv() {
                        Ok(()) => continue,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let reply = sync_fn();
                if rep_tx.send(reply).is_err() {
                    return;
                }
            }
        });
        SyncWorker {
            requests: req_tx,
            replies: rep_rx,
        }
    }

    pub fn refresh(&self) {
        let _ = self.requests.send(());
    }

    pub fn try_recv(&self) -> Option<SyncReply> {
        self.replies.try_recv().ok()
    }
}

/// Runs `fakeroot -- pacman -Sy` into a private `db_path`, then parses
/// the resulting `.db` files with pacpad's own sync-db reader.
fn sync_and_read(
    pacman_conf: &Path,
    repos: &[String],
    db_path: &Path,
) -> Result<Vec<SyncPackage>, String> {
    let sync_dir = db_path.join("sync");
    fs::create_dir_all(&sync_dir).map_err(|e| format!("creating {}: {e}", sync_dir.display()))?;

    // Clear a stale lock left behind if a previous pacpad was killed mid-sync.
    let lock = db_path.join("db.lck");
    let _ = fs::remove_file(&lock);

    let status = Command::new("fakeroot")
        .arg("--")
        .arg("pacman")
        .arg("-Sy")
        .arg("--disable-sandbox-filesystem")
        .arg("--dbpath")
        .arg(db_path)
        .arg("--config")
        .arg(pacman_conf)
        .arg("--logfile")
        .arg("/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|e| format!("running fakeroot pacman -Sy: {e}"))?;

    let _ = fs::remove_file(&lock);

    if !status.success() {
        return Err(format!("pacman -Sy exited with {status}"));
    }

    Ok(read_all_sync_dbs(&sync_dir, repos))
}

/// Checks GitHub's `/releases/latest` 302 redirect (no API token or
/// rate limit) and returns the latest version if strictly newer than
/// `current`. Best-effort: returns `None` if offline or unreachable.
fn check_self_update(current: &str) -> Option<String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .into();
    let resp = agent.head(LATEST_RELEASE_URL).call().ok()?;
    let location = resp.headers().get("location")?.to_str().ok()?;
    newer_release_from_location(location, current)
}

/// Extracts `X.Y.Z` from a GitHub `/releases/tag/vX.Y.Z` redirect URL
/// and returns it only if strictly newer than `current` by `vercmp`.
pub(crate) fn newer_release_from_location(location: &str, current: &str) -> Option<String> {
    let tag = location.rsplit_once("/releases/tag/")?.1;
    let tag = tag.split(['?', '#']).next().unwrap_or(tag);
    let version = tag.strip_prefix('v')?;
    if version.is_empty() {
        return None;
    }
    (vercmp(version, current) == Ordering::Greater).then(|| version.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn wait_for(worker: &SyncWorker) -> SyncReply {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(r) = worker.try_recv() {
                return r;
            }
            assert!(Instant::now() < deadline, "sync worker never replied");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn worker_delivers_sync_reply_asynchronously() {
        let w = SyncWorker::spawn_with(|| SyncReply {
            result: Ok(Vec::new()),
            self_update: Some("9.9.9".to_string()),
        });
        w.refresh();
        let reply = wait_for(&w);
        assert!(reply.result.unwrap().is_empty());
        assert_eq!(reply.self_update.as_deref(), Some("9.9.9"));
    }

    #[test]
    fn worker_propagates_errors_as_err_reply() {
        let w = SyncWorker::spawn_with(|| SyncReply {
            result: Err("offline".to_string()),
            self_update: None,
        });
        w.refresh();
        let reply = wait_for(&w);
        assert_eq!(reply.result.unwrap_err(), "offline");
    }

    #[test]
    fn worker_coalesces_burst_of_refresh_requests() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&calls);
        let w = SyncWorker::spawn_with(move || {
            calls_clone.fetch_add(1, Ordering::SeqCst);
            thread::sleep(Duration::from_millis(50));
            SyncReply {
                result: Ok(Vec::new()),
                self_update: None,
            }
        });
        for _ in 0..5 {
            w.refresh();
        }
        let _ = wait_for(&w);
        // At most 2 runs: one in-flight before the rest arrived, one coalesced.
        assert!(calls.load(Ordering::SeqCst) <= 2);
    }

    #[test]
    fn newer_release_from_location_parses_tag_and_compares_versions() {
        assert_eq!(
            newer_release_from_location(
                "https://github.com/ric-v/pacpad/releases/tag/v0.2.2",
                "0.2.1"
            ),
            Some("0.2.2".to_string())
        );
        assert_eq!(
            newer_release_from_location(
                "https://github.com/ric-v/pacpad/releases/tag/v0.2.1",
                "0.2.1"
            ),
            None
        );
        assert_eq!(
            newer_release_from_location(
                "https://github.com/ric-v/pacpad/releases/tag/v0.1.0",
                "0.2.1"
            ),
            None
        );
        assert_eq!(
            newer_release_from_location("https://github.com/ric-v/pacpad/releases", "0.2.1"),
            None
        );
    }
}
