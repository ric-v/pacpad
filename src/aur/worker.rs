//! Runs AUR searches on a background thread so the TUI never waits on
//! the network. The main loop sends query strings in and drains
//! replies with `try_recv` once per frame; if several queries queue up
//! while a request is in flight, only the newest is fetched.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

use super::rpc::{self, AurPackage, Cache};
use super::updates::AurUpdate;

#[derive(Debug, Clone, PartialEq)]
pub struct AurReply {
    /// The query this reply answers -- the UI drops replies for a
    /// query the user has already typed past.
    pub query: String,
    pub result: Result<Vec<AurPackage>, String>,
}

pub struct AurWorker {
    requests: Sender<String>,
    replies: Receiver<AurReply>,
}

impl AurWorker {
    /// Spawns the worker against the real AUR with the default agent
    /// (5 second timeout, environment proxy).
    pub fn spawn(cache: Cache) -> Self {
        Self::spawn_with(rpc::default_agent(), rpc::base_url(), cache)
    }

    pub fn spawn_with(agent: ureq::Agent, base: String, cache: Cache) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<String>();
        let (rep_tx, rep_rx) = mpsc::channel::<AurReply>();
        thread::spawn(move || {
            while let Ok(mut query) = req_rx.recv() {
                // Collapse a burst of keystrokes to the latest query.
                loop {
                    match req_rx.try_recv() {
                        Ok(newer) => query = newer,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let result =
                    rpc::search_cached(&agent, &base, &cache, &query).map_err(|e| e.to_string());
                if rep_tx.send(AurReply { query, result }).is_err() {
                    return;
                }
            }
        });
        AurWorker {
            requests: req_tx,
            replies: rep_rx,
        }
    }

    pub fn request(&self, query: String) {
        let _ = self.requests.send(query);
    }

    pub fn try_recv(&self) -> Option<AurReply> {
        self.replies.try_recv().ok()
    }
}

/// Reply from [`AurUpdatesWorker`]: the newer AUR versions found for
/// the installed foreign packages, or a single error string when the
/// AUR was unreachable.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateReply {
    pub result: Result<Vec<AurUpdate>, String>,
}

/// Checks installed foreign packages against the AUR's info endpoint
/// on a background thread. Like [`AurWorker`], requests are sent from
/// the main loop and replies drained with `try_recv` once per frame.
pub struct AurUpdatesWorker {
    requests: Sender<Vec<(String, String)>>,
    replies: Receiver<UpdateReply>,
}

impl AurUpdatesWorker {
    pub fn spawn() -> Self {
        Self::spawn_with(rpc::default_agent(), rpc::base_url())
    }

    pub fn spawn_with(agent: ureq::Agent, base: String) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<Vec<(String, String)>>();
        let (rep_tx, rep_rx) = mpsc::channel::<UpdateReply>();
        thread::spawn(move || {
            while let Ok(mut installed) = req_rx.recv() {
                loop {
                    match req_rx.try_recv() {
                        Ok(newer) => installed = newer,
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let result = super::updates::fetch_updates(&agent, &base, &installed)
                    .map_err(|e| e.to_string());
                if rep_tx.send(UpdateReply { result }).is_err() {
                    return;
                }
            }
        });
        AurUpdatesWorker {
            requests: req_tx,
            replies: rep_rx,
        }
    }

    pub fn check(&self, installed: Vec<(String, String)>) {
        let _ = self.requests.send(installed);
    }

    pub fn try_recv(&self) -> Option<UpdateReply> {
        self.replies.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aur::rpc::tests::{stub, temp_cache, test_agent, INFO_SAMPLE, SAMPLE};
    use std::time::{Duration, Instant};

    fn wait_for(worker: &AurWorker) -> AurReply {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(r) = worker.try_recv() {
                return r;
            }
            assert!(Instant::now() < deadline, "worker never replied");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn request_returns_immediately_and_the_reply_arrives_later() {
        let s = stub(200, SAMPLE, Duration::from_millis(300));
        let cache = temp_cache("worker");
        let w = AurWorker::spawn_with(test_agent(Duration::from_secs(5)), s.base.clone(), cache);

        let started = Instant::now();
        w.request("yay".to_string());
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(w.try_recv().is_none(), "nothing yet: the stub is slow");

        let reply = wait_for(&w);
        assert_eq!(reply.query, "yay");
        assert_eq!(reply.result.unwrap().len(), 4);
    }

    #[test]
    fn failures_come_back_as_error_replies() {
        let s = stub(500, "boom", Duration::ZERO);
        let w = AurWorker::spawn_with(
            test_agent(Duration::from_secs(5)),
            s.base.clone(),
            temp_cache("worker-err"),
        );
        w.request("yay".to_string());
        let reply = wait_for(&w);
        assert!(reply.result.is_err());
    }

    fn wait_for_updates(worker: &AurUpdatesWorker) -> UpdateReply {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(r) = worker.try_recv() {
                return r;
            }
            assert!(Instant::now() < deadline, "update worker never replied");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn update_worker_delivers_newer_aur_versions_asynchronously() {
        let s = stub(200, INFO_SAMPLE, Duration::from_millis(200));
        let w = AurUpdatesWorker::spawn_with(test_agent(Duration::from_secs(5)), s.base.clone());
        let started = Instant::now();
        w.check(vec![("yay-bin".to_string(), "12.4.2-1".to_string())]);
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(w.try_recv().is_none());

        let reply = wait_for_updates(&w);
        let updates = reply.result.unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].name, "yay-bin");
        assert_eq!(updates[0].available, "12.5.0-1");
    }

    #[test]
    fn update_worker_reports_network_failures_as_error_replies() {
        let s = stub(503, "unavailable", Duration::ZERO);
        let w = AurUpdatesWorker::spawn_with(test_agent(Duration::from_secs(5)), s.base.clone());
        w.check(vec![("yay-bin".to_string(), "12.4.2-1".to_string())]);
        let reply = wait_for_updates(&w);
        assert!(reply.result.is_err());
    }
}
