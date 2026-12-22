//! Pacman package cache (`/var/cache/pacman/pkg/`) scanner and helpers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::alpm::vercmp::vercmp;

/// Default pacman package cache directory.
#[allow(dead_code)]
pub const DEFAULT_CACHE_DIR: &str = "/var/cache/pacman/pkg";

/// Supported pacman package archive suffixes.
const ARCHIVE_SUFFIXES: &[&str] = &[".pkg.tar.zst", ".pkg.tar.xz", ".pkg.tar.gz"];

/// Metadata for a single cached package archive on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CachedPackage {
    pub path: PathBuf,
    pub name: String,
    pub version: String,
    pub arch: String,
    pub size: u64,
}

/// Parses a pacman package archive filename into `(name, version, arch)`.
///
/// Accepts `*.pkg.tar.zst`, `*.pkg.tar.xz`, and `*.pkg.tar.gz`, and skips
/// detached signature files (`*.sig`) or anything that does not match
/// `<name>-<pkgver>-<pkgrel>-<arch>.pkg.tar.<ext>`.
pub fn parse_filename(filename: &str) -> Option<(String, String, String)> {
    if filename.ends_with(".sig") {
        return None;
    }
    let stem = ARCHIVE_SUFFIXES
        .iter()
        .find_map(|suffix| filename.strip_suffix(suffix))?;

    let (rest, arch) = stem.rsplit_once('-')?;
    let (rest, pkgrel) = rest.rsplit_once('-')?;
    let (name, pkgver) = rest.rsplit_once('-')?;

    if name.is_empty() || pkgver.is_empty() || pkgrel.is_empty() || arch.is_empty() {
        return None;
    }

    Some((name.to_string(), format!("{pkgver}-{pkgrel}"), arch.to_string()))
}

/// Scans `dir` for cached pacman package archives, sorted by `name` then `path`.
///
/// Missing or unreadable directories return an empty `Vec`.
pub fn scan_dir(dir: &Path) -> Vec<CachedPackage> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut packages = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        let path = entry.path();
        let Some(filename) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some((name, version, arch)) = parse_filename(filename) else {
            continue;
        };
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        packages.push(CachedPackage {
            path,
            name,
            version,
            arch,
            size,
        });
    }

    packages.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    packages
}

/// Returns older cached packages beyond the newest `keep` versions per package name.
///
/// Versions are ordered using pacman's [`vercmp`] so `1.10-1` sorts newer than `1.2-1`.
pub fn reclaimable(packages: &[CachedPackage], keep: usize) -> Vec<CachedPackage> {
    let mut grouped: HashMap<&str, Vec<&CachedPackage>> = HashMap::new();
    for pkg in packages {
        grouped.entry(pkg.name.as_str()).or_default().push(pkg);
    }

    let mut out = Vec::new();
    for mut group in grouped.into_values() {
        group.sort_by(|a, b| {
            vercmp(&b.version, &a.version).then_with(|| b.path.cmp(&a.path))
        });
        for pkg in group.into_iter().skip(keep) {
            out.push(pkg.clone());
        }
    }

    out.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.path.cmp(&b.path)));
    out
}

/// Returns all cached versions for `name`, ordered newest first by [`vercmp`].
pub fn versions_for<'a>(packages: &'a [CachedPackage], name: &str) -> Vec<&'a CachedPackage> {
    let mut matches: Vec<&CachedPackage> = packages.iter().filter(|p| p.name == name).collect();
    matches.sort_by(|a, b| vercmp(&b.version, &a.version).then_with(|| b.path.cmp(&a.path)));
    matches
}

/// Sums the on-disk sizes of `packages`.
pub fn total_bytes(packages: &[CachedPackage]) -> u64 {
    packages.iter().map(|p| p.size).sum()
}

/// Formats a byte count into a human-readable binary unit string.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pacpad-cache-test-{}-{}-{}",
            std::process::id(),
            label,
            id
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pkg(name: &str, version: &str, size: u64) -> CachedPackage {
        CachedPackage {
            path: PathBuf::from(format!("/var/cache/pacman/pkg/{name}-{version}-x86_64.pkg.tar.zst")),
            name: name.to_string(),
            version: version.to_string(),
            arch: "x86_64".to_string(),
            size,
        }
    }

    #[test]
    fn parses_valid_and_rejects_invalid_filenames() {
        assert_eq!(
            parse_filename("ripgrep-14.1.0-1-x86_64.pkg.tar.zst"),
            Some(("ripgrep".into(), "14.1.0-1".into(), "x86_64".into()))
        );
        assert_eq!(
            parse_filename("lib32-mesa-1:24.0.2-2-x86_64.pkg.tar.xz"),
            Some(("lib32-mesa".into(), "1:24.0.2-2".into(), "x86_64".into()))
        );
        assert_eq!(
            parse_filename("bash-5.2.026-1-x86_64.pkg.tar.gz"),
            Some(("bash".into(), "5.2.026-1".into(), "x86_64".into()))
        );

        assert_eq!(parse_filename("ripgrep-14.1.0-1-x86_64.pkg.tar.zst.sig"), None);
        assert_eq!(parse_filename("not-a-package.txt"), None);
        assert_eq!(parse_filename("too-short.pkg.tar.zst"), None);
    }

    #[test]
    fn calculates_reclaimable_and_versions_for() {
        let packages = vec![
            pkg("ripgrep", "1.2-1", 100),
            pkg("ripgrep", "1.10-1", 200),
            pkg("ripgrep", "1.9-1", 150),
            pkg("fd", "9.0.0-1", 50),
        ];

        let drop_list = reclaimable(&packages, 1);
        let dropped_versions: Vec<&str> = drop_list.iter().map(|p| p.version.as_str()).collect();
        assert_eq!(dropped_versions, vec!["1.2-1", "1.9-1"]);
        assert_eq!(total_bytes(&drop_list), 250);

        let drop_all = reclaimable(&packages, 0);
        assert_eq!(drop_all.len(), 4);

        let rg_versions: Vec<&str> = versions_for(&packages, "ripgrep")
            .into_iter()
            .map(|p| p.version.as_str())
            .collect();
        assert_eq!(rg_versions, vec!["1.10-1", "1.9-1", "1.2-1"]);
        assert!(versions_for(&packages, "missing").is_empty());
    }

    #[test]
    fn scans_temp_dir_and_formats_bytes() {
        let dir = make_temp_dir("scan");
        std::fs::write(dir.join("zlib-1:1.3.1-1-x86_64.pkg.tar.zst"), vec![0u8; 1024]).unwrap();
        std::fs::write(dir.join("zlib-1:1.3.1-1-x86_64.pkg.tar.zst.sig"), b"sig").unwrap();
        std::fs::write(dir.join("acl-2.3.2-1-x86_64.pkg.tar.xz"), b"abc").unwrap();
        std::fs::write(dir.join("README"), b"ignore").unwrap();

        let scanned = scan_dir(&dir);
        assert_eq!(scanned.len(), 2);
        assert_eq!(scanned[0].name, "acl");
        assert_eq!(scanned[0].size, 3);
        assert_eq!(scanned[1].name, "zlib");
        assert_eq!(scanned[1].size, 1024);

        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KiB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MiB");
        assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.0 GiB");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
