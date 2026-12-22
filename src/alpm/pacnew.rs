//! Scanner for `*.pacnew` and `*.pacsave` configuration files.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Default directory scanned for `.pacnew` / `.pacsave` files.
pub const DEFAULT_ROOT: &str = "/etc";

/// Maximum directory recursion depth below `root`.
const MAX_DEPTH: usize = 8;

/// Kind of pacman configuration backup file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum PacnewKind {
    Pacnew,
    Pacsave,
}

/// A discovered `.pacnew` or `.pacsave` file and its corresponding original path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PacnewFile {
    pub path: PathBuf,
    pub original: PathBuf,
    pub kind: PacnewKind,
}

/// Recursively scans `root` for `*.pacnew` and `*.pacsave` files.
///
/// Gracefully skips unreadable directories and permission errors, bounds
/// recursion depth to avoid runaway traversals, does not follow directory
/// symlinks, and returns results sorted by `path`.
pub fn scan(root: &Path) -> Vec<PacnewFile> {
    let mut found = Vec::new();
    scan_dir(root, 0, &mut found);
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<PacnewFile>) {
    if depth > MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            scan_dir(&path, depth + 1, out);
        } else if file_type.is_file() {
            if let Some(record) = classify(&path) {
                out.push(record);
            }
        }
    }
}

fn classify(path: &Path) -> Option<PacnewFile> {
    let file_name = path.file_name()?.to_str()?;
    let (original_name, kind) = if let Some(stem) = file_name.strip_suffix(".pacnew") {
        (stem, PacnewKind::Pacnew)
    } else if let Some(stem) = file_name.strip_suffix(".pacsave") {
        (stem, PacnewKind::Pacsave)
    } else {
        return None;
    };

    if original_name.is_empty() {
        return None;
    }

    let original = path.with_file_name(original_name);
    Some(PacnewFile {
        path: path.to_path_buf(),
        original,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pacpad-pacnew-test-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_pacnew_and_pacsave_sorted() {
        let root = make_temp_dir("basic");
        std::fs::create_dir_all(root.join("sub/nested")).unwrap();

        std::fs::write(root.join("pacman.conf.pacnew"), "new").unwrap();
        std::fs::write(root.join("pacman.conf"), "orig").unwrap();
        std::fs::write(root.join("sub/mirrorlist.pacsave"), "old").unwrap();
        std::fs::write(root.join("sub/nested/app.cfg.pacnew"), "nested").unwrap();
        std::fs::write(root.join("unrelated.conf"), "ignore").unwrap();

        let results = scan(&root);
        assert_eq!(results.len(), 3);

        assert_eq!(results[0].path, root.join("pacman.conf.pacnew"));
        assert_eq!(results[0].original, root.join("pacman.conf"));
        assert_eq!(results[0].kind, PacnewKind::Pacnew);

        assert_eq!(results[1].path, root.join("sub/mirrorlist.pacsave"));
        assert_eq!(results[1].original, root.join("sub/mirrorlist"));
        assert_eq!(results[1].kind, PacnewKind::Pacsave);

        assert_eq!(results[2].path, root.join("sub/nested/app.cfg.pacnew"));
        assert_eq!(results[2].original, root.join("sub/nested/app.cfg"));
        assert_eq!(results[2].kind, PacnewKind::Pacnew);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn skips_missing_root_and_respects_depth_limit() {
        let missing = std::env::temp_dir().join("pacpad-does-not-exist-pacnew-test");
        assert!(scan(&missing).is_empty());

        let root = make_temp_dir("depth");
        let mut deep = root.clone();
        for i in 0..=MAX_DEPTH + 2 {
            deep = deep.join(format!("d{i}"));
        }
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("too-deep.pacnew"), "x").unwrap();
        assert!(scan(&root).is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
