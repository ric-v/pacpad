//! Read-only system health diagnostics for Arch Linux and pacpad.

use std::path::Path;

use serde::Serialize;

/// Outcome of a single read-only diagnostic check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckResult {
    pub name: &'static str,
    pub ok: bool,
    pub detail: String,
    pub hint: Option<String>,
}

/// Checks whether the pacman database lock file (`db.lck`) is absent.
pub fn check_lock_file(db_path: &Path) -> CheckResult {
    let lock_path = db_path.join("db.lck");
    if lock_path.exists() {
        CheckResult {
            name: "pacman lock file",
            ok: false,
            detail: format!("lock file present at {}", lock_path.display()),
            hint: Some(format!(
                "Ensure no pacman process is running, then remove {}",
                lock_path.display()
            )),
        }
    } else {
        CheckResult {
            name: "pacman lock file",
            ok: true,
            detail: "no lock file present".into(),
            hint: None,
        }
    }
}

fn check_paccache() -> CheckResult {
    if let Some(path) = crate::which::which("paccache") {
        CheckResult {
            name: "paccache",
            ok: true,
            detail: format!("found at {}", path.display()),
            hint: None,
        }
    } else {
        CheckResult {
            name: "paccache",
            ok: false,
            detail: "paccache not found on $PATH".into(),
            hint: Some("Install pacman-contrib for cache cleanup tooling".into()),
        }
    }
}

fn check_mirror_ranker() -> CheckResult {
    if let Some(path) = crate::which::which("reflector") {
        CheckResult {
            name: "mirror ranker",
            ok: true,
            detail: format!("reflector found at {}", path.display()),
            hint: None,
        }
    } else if let Some(path) = crate::which::which("rate-mirrors") {
        CheckResult {
            name: "mirror ranker",
            ok: true,
            detail: format!("rate-mirrors found at {}", path.display()),
            hint: None,
        }
    } else {
        CheckResult {
            name: "mirror ranker",
            ok: false,
            detail: "neither reflector nor rate-mirrors found on $PATH".into(),
            hint: Some("Install reflector or rate-mirrors to rank pacman mirrors".into()),
        }
    }
}

fn check_keyring(db_path: &Path) -> CheckResult {
    let local_dir = db_path.join("local");
    let entries = match std::fs::read_dir(&local_dir) {
        Ok(entries) => entries,
        Err(err) => {
            return CheckResult {
                name: "archlinux-keyring",
                ok: false,
                detail: format!("cannot read {}: {err}", local_dir.display()),
                hint: Some("Verify pacman db_path and archlinux-keyring installation".into()),
            };
        }
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        if let Some(name) = name.to_str() {
            if name.starts_with("archlinux-keyring-") {
                return CheckResult {
                    name: "archlinux-keyring",
                    ok: true,
                    detail: format!("installed ({name})"),
                    hint: None,
                };
            }
        }
    }

    CheckResult {
        name: "archlinux-keyring",
        ok: false,
        detail: format!("not found in {}", local_dir.display()),
        hint: Some("Install archlinux-keyring and run `pacman-key --populate archlinux`".into()),
    }
}

/// Runs all read-only health checks against the given pacman `db_path`.
pub fn run_checks(db_path: &Path) -> Vec<CheckResult> {
    vec![
        check_lock_file(db_path),
        check_paccache(),
        check_mirror_ranker(),
        check_keyring(db_path),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pacpad-diag-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn check_lock_file_passes_when_absent() {
        let dir = temp_dir("lock-absent");
        let res = check_lock_file(&dir);
        assert!(res.ok);
        assert_eq!(res.name, "pacman lock file");
        assert!(res.hint.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn check_lock_file_fails_when_present() {
        let dir = temp_dir("lock-present");
        let lock = dir.join("db.lck");
        std::fs::write(&lock, "").unwrap();

        let res = check_lock_file(&dir);
        assert!(!res.ok);
        assert!(res.detail.contains("db.lck"));
        assert!(res.hint.is_some());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_checks_reports_healthy_db_dir() {
        let dir = temp_dir("run-healthy");
        std::fs::create_dir_all(dir.join("local").join("archlinux-keyring-20260101-1")).unwrap();

        let results = run_checks(&dir);
        assert_eq!(results.len(), 4);

        let lock = results
            .iter()
            .find(|r| r.name == "pacman lock file")
            .unwrap();
        assert!(lock.ok);

        let keyring = results
            .iter()
            .find(|r| r.name == "archlinux-keyring")
            .unwrap();
        assert!(keyring.ok);
        assert!(keyring.detail.contains("archlinux-keyring-20260101-1"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn run_checks_reports_lock_and_missing_keyring() {
        let dir = temp_dir("run-unhealthy");
        std::fs::write(dir.join("db.lck"), "").unwrap();
        std::fs::create_dir_all(dir.join("local")).unwrap();

        let results = run_checks(&dir);
        assert_eq!(results.len(), 4);

        let lock = results
            .iter()
            .find(|r| r.name == "pacman lock file")
            .unwrap();
        assert!(!lock.ok);

        let keyring = results
            .iter()
            .find(|r| r.name == "archlinux-keyring")
            .unwrap();
        assert!(!keyring.ok);
        assert!(keyring.hint.is_some());

        std::fs::remove_dir_all(&dir).ok();
    }
}
