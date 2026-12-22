//! Parser for `/etc/pacman.conf`.
//!
//! We only need three things out of it: `DBPath` (where the local and
//! sync databases live), `RootDir`, and the list of configured repos
//! (every `[section]` other than `[options]`, in file order). Mirror
//! server lists, signature levels, and every other `[options]`/`Server`
//! key are irrelevant to a tool that only ever reads local `.db` files
//! and shells out to pacman/yay for writes -- so they're parsed far
//! enough to skip over, never stored.
//!
//! `Include = <path>` is expanded recursively and inline, exactly as
//! pacman's own parser treats it: on a real Arch/CachyOS install it
//! almost always points at a mirrorlist (`Server = ...` lines) sitting
//! inside a repo section, but the directive itself is generic -- an
//! included file's own `[section]` headers register as repos too. A
//! missing or unreadable include is skipped silently rather than
//! failing the whole parse: mirrorlists are written by `pacman -Sy`
//! and may simply not exist yet.

use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONF_PATH: &str = "/etc/pacman.conf";
const DEFAULT_DB_PATH: &str = "/var/lib/pacman/";
const DEFAULT_ROOT_DIR: &str = "/";
const DEFAULT_CACHE_DIR: &str = "/var/cache/pacman/pkg/";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PacmanConfig {
    pub db_path: PathBuf,
    pub root_dir: PathBuf,
    /// Repo names in the order they appear in the config (Include
    /// expansions included), deduplicated by first occurrence.
    pub repos: Vec<String>,
    pub ignore_pkg: Vec<String>,
    pub ignore_group: Vec<String>,
    pub cache_dirs: Vec<PathBuf>,
}

impl Default for PacmanConfig {
    fn default() -> Self {
        PacmanConfig {
            db_path: PathBuf::from(DEFAULT_DB_PATH),
            root_dir: PathBuf::from(DEFAULT_ROOT_DIR),
            repos: Vec::new(),
            ignore_pkg: Vec::new(),
            ignore_group: Vec::new(),
            cache_dirs: Vec::new(),
        }
    }
}

impl PacmanConfig {
    pub fn local_db_dir(&self) -> PathBuf {
        self.db_path.join("local")
    }

    pub fn sync_db_dir(&self) -> PathBuf {
        self.db_path.join("sync")
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.cache_dirs
            .first()
            .cloned()
            .unwrap_or_else(|| PathBuf::from(DEFAULT_CACHE_DIR))
    }

    /// Returns `true` if `name` matches any `IgnorePkg` pattern or any
    /// group in `groups` matches any `IgnoreGroup` pattern. Supports
    /// exact matches and `*` wildcards.
    #[allow(dead_code)]
    pub fn is_ignored(&self, name: &str, groups: &[String]) -> bool {
        if self.ignore_pkg.iter().any(|p| glob_match(p, name)) {
            return true;
        }
        groups
            .iter()
            .any(|g| self.ignore_group.iter().any(|p| glob_match(p, g)))
    }

    /// Reads and parses the config at `path`, following `Include`
    /// directives. Missing includes are skipped; a missing top-level
    /// file is an error (there is no reasonable default to fall back
    /// to if `/etc/pacman.conf` itself is gone).
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", path.display()))?;
        Ok(Self::parse(&text))
    }

    pub fn parse(text: &str) -> Self {
        let mut db_path = None;
        let mut root_dir = None;
        let mut repos: Vec<String> = Vec::new();
        let mut ignore_pkg: Vec<String> = Vec::new();
        let mut ignore_group: Vec<String> = Vec::new();
        let mut cache_dirs: Vec<PathBuf> = Vec::new();
        let mut in_options = true;

        parse_into(
            text,
            &mut in_options,
            &mut db_path,
            &mut root_dir,
            &mut repos,
            &mut ignore_pkg,
            &mut ignore_group,
            &mut cache_dirs,
            0,
        );

        PacmanConfig {
            db_path: db_path.unwrap_or_else(|| PathBuf::from(DEFAULT_DB_PATH)),
            root_dir: root_dir.unwrap_or_else(|| PathBuf::from(DEFAULT_ROOT_DIR)),
            repos,
            ignore_pkg,
            ignore_group,
            cache_dirs,
        }
    }
}

/// Recursion guard: a config that includes itself, directly or through
/// a chain, must not hang the parser.
const MAX_INCLUDE_DEPTH: u8 = 8;

#[allow(clippy::too_many_arguments)]
fn parse_into(
    text: &str,
    in_options: &mut bool,
    db_path: &mut Option<PathBuf>,
    root_dir: &mut Option<PathBuf>,
    repos: &mut Vec<String>,
    ignore_pkg: &mut Vec<String>,
    ignore_group: &mut Vec<String>,
    cache_dirs: &mut Vec<PathBuf>,
    depth: u8,
) {
    for raw_line in text.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }

        if let Some(section) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            *in_options = section == "options";
            if !*in_options && !repos.iter().any(|r| r == section) {
                repos.push(section.to_string());
            }
            continue;
        }

        let Some((key, value)) = split_key_value(line) else {
            continue; // bare flag (Color, ILoveCandy, ...) -- nothing we track
        };

        match key {
            "DBPath" if *in_options => *db_path = Some(PathBuf::from(value)),
            "RootDir" if *in_options => *root_dir = Some(PathBuf::from(value)),
            "IgnorePkg" if *in_options => {
                ignore_pkg.extend(value.split_whitespace().map(str::to_string));
            }
            "IgnoreGroup" if *in_options => {
                ignore_group.extend(value.split_whitespace().map(str::to_string));
            }
            "CacheDir" if *in_options => {
                cache_dirs.extend(value.split_whitespace().map(PathBuf::from));
            }
            "Include" => {
                if depth >= MAX_INCLUDE_DEPTH {
                    continue;
                }
                if let Ok(included) = fs::read_to_string(value) {
                    parse_into(
                        &included,
                        in_options,
                        db_path,
                        root_dir,
                        repos,
                        ignore_pkg,
                        ignore_group,
                        cache_dirs,
                        depth + 1,
                    );
                }
                // Unreadable include (mirrorlist not yet fetched, path
                // doesn't exist): silently skipped, matching pacman's
                // own tolerance for a missing mirrorlist at parse time.
            }
            _ => {}
        }
    }
}

#[allow(dead_code)]
fn glob_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }

    let mut rest = text;
    let first = parts[0];
    let last = parts[parts.len() - 1];

    if let Some(after_first) = rest.strip_prefix(first) {
        rest = after_first;
    } else {
        return false;
    }

    if let Some(before_last) = rest.strip_suffix(last) {
        rest = before_last;
    } else {
        return false;
    }

    for part in &parts[1..parts.len() - 1] {
        if part.is_empty() {
            continue;
        }
        let Some(pos) = rest.find(part) else {
            return false;
        };
        rest = &rest[pos + part.len()..];
    }

    true
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(i) => &line[..i],
        None => line,
    }
}

fn split_key_value(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;

    fn fixture(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/conf")
            .join(name);
        fs::read_to_string(path).expect("fixture should exist")
    }

    #[test]
    fn vanilla_arch_repos_and_defaults() {
        let cfg = PacmanConfig::parse(&fixture("vanilla.conf"));
        assert_eq!(cfg.repos, vec!["core", "extra", "multilib"]);
        assert_eq!(cfg.db_path, PathBuf::from(DEFAULT_DB_PATH));
        assert_eq!(cfg.root_dir, PathBuf::from(DEFAULT_ROOT_DIR));
    }

    #[test]
    fn cachyos_multi_repo_order_preserved() {
        let cfg = PacmanConfig::parse(&fixture("cachyos.conf"));
        assert_eq!(
            cfg.repos,
            vec![
                "cachyos-v3",
                "cachyos-extra-v3",
                "cachyos-core-v3",
                "cachyos",
                "core",
                "extra",
                "multilib",
            ]
        );
    }

    #[test]
    fn custom_dbpath_rootdir_and_missing_include_is_harmless() {
        let cfg = PacmanConfig::parse(&fixture("with-glob-include.conf"));
        assert_eq!(cfg.db_path, PathBuf::from("/custom/lib/pacman/"));
        assert_eq!(cfg.root_dir, PathBuf::from("/custom/root/"));
        // The dangling `Include = /etc/pacman.d/local-repos.conf` must not
        // panic and must not fabricate a repo.
        assert_eq!(cfg.repos, vec!["core", "extra"]);
    }

    #[test]
    fn include_directive_recursively_registers_repos() {
        // Real pacman treats Include as literal inlining, so a file
        // included at top level can itself carry [section] headers.
        // Build two real temp files to exercise the actual filesystem
        // read path (not just string concatenation).
        let dir = env::temp_dir().join(format!("pacpad-conf-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sub_path = dir.join("chaotic.conf");
        fs::write(
            &sub_path,
            "[chaotic-aur]\nInclude = /etc/pacman.d/chaotic-mirrorlist\n",
        )
        .unwrap();

        let main_text = format!(
            "[options]\nArchitecture = auto\n\n[core]\nInclude = /etc/pacman.d/mirrorlist\n\nInclude = {}\n",
            sub_path.display()
        );

        let cfg = PacmanConfig::parse(&main_text);
        assert_eq!(cfg.repos, vec!["core", "chaotic-aur"]);

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn deeply_nested_self_include_does_not_hang() {
        let dir = env::temp_dir().join(format!("pacpad-conf-cycle-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cycle.conf");
        fs::write(&path, format!("[options]\nInclude = {}\n", path.display())).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        // Must terminate (the assertion is just "we got here").
        let cfg = PacmanConfig::parse(&text);
        assert!(cfg.repos.is_empty());

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_ignore_pkg_ignore_group_and_cache_dir() {
        let text = "\
[options]
IgnorePkg = linux linux-headers
IgnorePkg = nvidia-*
IgnoreGroup = base-devel
IgnoreGroup = kde-* xorg
CacheDir = /mnt/cache/pkg/ /var/cache/pacman/pkg/
CacheDir = /opt/pkg-cache/

[core]
IgnorePkg = should-be-ignored-outside-options
IgnoreGroup = also-ignored
CacheDir = /nope/
";
        let cfg = PacmanConfig::parse(text);
        assert_eq!(cfg.ignore_pkg, vec!["linux", "linux-headers", "nvidia-*"]);
        assert_eq!(cfg.ignore_group, vec!["base-devel", "kde-*", "xorg"]);
        assert_eq!(
            cfg.cache_dirs,
            vec![
                PathBuf::from("/mnt/cache/pkg/"),
                PathBuf::from("/var/cache/pacman/pkg/"),
                PathBuf::from("/opt/pkg-cache/"),
            ]
        );
        assert_eq!(cfg.cache_dir(), PathBuf::from("/mnt/cache/pkg/"));
    }

    #[test]
    fn cache_dir_defaults_when_unset() {
        let cfg = PacmanConfig::default();
        assert!(cfg.cache_dirs.is_empty());
        assert_eq!(cfg.cache_dir(), PathBuf::from(DEFAULT_CACHE_DIR));
    }

    #[test]
    fn is_ignored_supports_exact_and_glob_matches() {
        let cfg = PacmanConfig::parse(
            "[options]\nIgnorePkg = linux nvidia-* *-git lib*foo\nIgnoreGroup = base-devel kde-*\n",
        );

        assert!(cfg.is_ignored("linux", &[]));
        assert!(!cfg.is_ignored("linux-lts", &[]));
        assert!(cfg.is_ignored("nvidia-utils", &[]));
        assert!(cfg.is_ignored("nvidia-", &[]));
        assert!(cfg.is_ignored("pacpad-git", &[]));
        assert!(cfg.is_ignored("lib32-foo", &[]));
        assert!(cfg.is_ignored("libfoo", &[]));
        assert!(!cfg.is_ignored("libbar", &[]));

        assert!(cfg.is_ignored("gcc", &["base-devel".to_string()]));
        assert!(cfg.is_ignored("dolphin", &["other".to_string(), "kde-apps".to_string()]));
        assert!(!cfg.is_ignored("ripgrep", &["utils".to_string()]));
    }
}
