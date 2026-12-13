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

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use super::sync::{read_all_sync_dbs, SyncPackage};

#[derive(Debug, Clone)]
pub struct SyncReply {
    pub result: Result<Vec<SyncPackage>, String>,
}

pub struct SyncWorker {
    requests: Sender<()>,
    replies: Receiver<SyncReply>,
}

impl SyncWorker {
    /// Spawns a background worker that syncs into `db_path` using
    /// `pacman_conf` and reads `repos` back as `SyncPackage`s.
    /// Automatically queues an initial check on startup.
    pub fn spawn(pacman_conf: PathBuf, repos: Vec<String>, db_path: PathBuf) -> Self {
        let worker = Self::spawn_with(move || sync_and_read(&pacman_conf, &repos, &db_path));
        worker.refresh();
        worker
    }

    /// Testable constructor taking a custom sync function.
    pub fn spawn_with<F>(sync_fn: F) -> Self
    where
        F: Fn() -> Result<Vec<SyncPackage>, String> + Send + 'static,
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
                let result = sync_fn();
                if rep_tx.send(SyncReply { result }).is_err() {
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
        let w = SyncWorker::spawn_with(|| Ok(Vec::new()));
        w.refresh();
        let reply = wait_for(&w);
        assert!(reply.result.unwrap().is_empty());
    }

    #[test]
    fn worker_propagates_errors_as_err_reply() {
        let w = SyncWorker::spawn_with(|| Err("offline".to_string()));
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
            Ok(Vec::new())
        });
        for _ in 0..5 {
            w.refresh();
        }
        let _ = wait_for(&w);
        // At most 2 runs: one in-flight before the rest arrived, one coalesced.
        assert!(calls.load(Ordering::SeqCst) <= 2);
    }
}
