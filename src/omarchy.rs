//! Omarchy (<https://omarchy.org>) detection and integration.
//!
//! Omarchy is an opinionated Arch + Hyprland setup. Pacpad already
//! works there as on any Arch system; this module covers the three
//! places where doing the plain-Arch thing would be wrong:
//!
//! - **System updates.** `omarchy-update` takes a snapshot, refreshes
//!   the keyring, runs `pacman -Syu`, then runs Omarchy's migrations
//!   and updates AUR packages. A bare `pacman -Syu`/`yay -Syu` skips
//!   the migrations that the freshly installed Omarchy packages expect,
//!   so on Omarchy the "update system" action delegates to it.
//! - **Theme.** Omarchy writes the current theme's palette to a
//!   `colors.toml`; pacpad reads it so it switches theme along with the
//!   rest of the desktop (see `ui::theme::Palette::from_omarchy`).
//! - **Protected packages.** Removing `omarchy`, its settings, its
//!   keyring or Hyprland breaks the desktop, so those get the same
//!   typed confirmation as `glibc`.
//!
//! Two layouts are recognised:
//!
//! - Omarchy 4 ships as a package: code in `/usr/share/omarchy`,
//!   current theme in `~/.local/state/omarchy/current/theme`.
//! - Omarchy 3 is a git checkout in `~/.local/share/omarchy`, current
//!   theme in `~/.config/omarchy/current/theme`.
//!
//! Both export `$OMARCHY_PATH` in the user's shell, which wins when set.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Packages whose removal breaks an Omarchy desktop -- guarded like
/// `glibc` by `txn::guard` when Omarchy is detected.
pub const PROTECTED_PACKAGES: &[&str] = &[
    "omarchy",
    "omarchy-dev",
    "omarchy-settings",
    "omarchy-settings-dev",
    "omarchy-keyring",
    "hyprland",
];

/// The binary that runs Omarchy's full update. Present in both the
/// 3.x checkout and the 4.x package.
pub const UPDATE_COMMAND: &str = "omarchy-update";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Omarchy {
    /// The Omarchy install root (`$OMARCHY_PATH`).
    pub root: PathBuf,
    /// Contents of `$root/version`, e.g. `3.2.0` or `4.0.0.alpha`.
    pub version: Option<String>,
    /// `~`, kept so theme lookup can be tested against a temp dir.
    home: PathBuf,
}

impl Omarchy {
    /// Detects Omarchy on this machine, or `None` on any other Arch.
    pub fn detect() -> Option<Self> {
        Self::detect_in(
            std::env::var_os("OMARCHY_PATH").map(PathBuf::from),
            &crate::xdg::home_dir(),
            Path::new("/usr/share/omarchy"),
        )
    }

    /// Detection against explicit locations, for tests. A candidate
    /// root only counts if it holds Omarchy's `bin/` -- a stray empty
    /// directory (or a leftover `$OMARCHY_PATH` from an uninstalled
    /// copy) must not switch pacpad's update command to something that
    /// isn't there.
    pub fn detect_in(env_path: Option<PathBuf>, home: &Path, system_root: &Path) -> Option<Self> {
        let candidates = env_path
            .into_iter()
            .chain([system_root.to_path_buf(), home.join(".local/share/omarchy")]);
        let root = candidates
            .into_iter()
            .find(|dir| dir.join("bin").join(UPDATE_COMMAND).is_file())?;
        let version = std::fs::read_to_string(root.join("version"))
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Some(Omarchy {
            root,
            version,
            home: home.to_path_buf(),
        })
    }

    /// The program for a full system update: `omarchy-update` from
    /// `$PATH` when it's there (so it runs exactly as Omarchy's own
    /// menu runs it), otherwise by full path inside the install root.
    pub fn update_program(&self) -> String {
        if crate::which::which(UPDATE_COMMAND).is_some() {
            UPDATE_COMMAND.to_string()
        } else {
            self.root
                .join("bin")
                .join(UPDATE_COMMAND)
                .to_string_lossy()
                .into_owned()
        }
    }

    /// Short label for the top bar, e.g. `omarchy 4.0.0`.
    pub fn label(&self) -> String {
        match &self.version {
            Some(v) => format!("omarchy {v}"),
            None => "omarchy".to_string(),
        }
    }

    /// The current theme's `colors.toml`, checking the 4.x location
    /// before the 3.x one.
    pub fn colors_file(&self) -> Option<PathBuf> {
        [
            ".local/state/omarchy/current/theme/colors.toml",
            ".config/omarchy/current/theme/colors.toml",
        ]
        .iter()
        .map(|rel| self.home.join(rel))
        .find(|p| p.is_file())
    }

    /// The current theme's colors, resolved, or `None` if there's no
    /// readable `colors.toml` (an older theme, or theming not set up).
    pub fn theme_colors(&self) -> Option<ThemeColors> {
        let text = std::fs::read_to_string(self.colors_file()?).ok()?;
        Some(ThemeColors::parse(&text))
    }
}

/// An Omarchy `colors.toml`, resolved the way `omarchy-theme-color`
/// resolves it: the semantic names (`background`, `accent`, `muted`,
/// ...) first, falling back to the legacy ANSI `colorN` names older
/// themes use. Only `#rrggbb` values are kept.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThemeColors {
    values: HashMap<String, (u8, u8, u8)>,
}

impl ThemeColors {
    /// A line-based parse rather than a full TOML one: real theme
    /// files are flat `key = "#hex"` lines, and Omarchy's own parser
    /// is line-based too, so a file it accepts is one this accepts.
    pub fn parse(text: &str) -> Self {
        let mut values = HashMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with('[') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim().trim_matches(|c| c == '"' || c == '\'');
            let value = value.trim();
            let value = match value.chars().next() {
                Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or(""),
                _ => value.split_whitespace().next().unwrap_or(""),
            };
            if let Some(rgb) = parse_hex(value) {
                values.insert(key.to_string(), rgb);
            }
        }
        ThemeColors { values }
    }

    /// The first of `keys` the theme defines.
    pub fn get(&self, keys: &[&str]) -> Option<(u8, u8, u8)> {
        keys.iter().find_map(|k| self.values.get(*k).copied())
    }

    pub fn background(&self) -> Option<(u8, u8, u8)> {
        self.get(&["background", "bg", "color0"])
    }

    pub fn foreground(&self) -> Option<(u8, u8, u8)> {
        self.get(&["foreground", "fg", "color7"])
    }
}

fn parse_hex(value: &str) -> Option<(u8, u8, u8)> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

/// Mixes `a` toward `b` by `amount` (0.0 = all `a`, 1.0 = all `b`),
/// the same blend `omarchy-theme-color` uses for derived shades.
pub fn mix(a: (u8, u8, u8), b: (u8, u8, u8), amount: f32) -> (u8, u8, u8) {
    let t = amount.clamp(0.0, 1.0);
    let ch = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    (ch(a.0, b.0), ch(a.1, b.1), ch(a.2, b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pacpad-omarchy-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_install(root: &Path, version: &str) {
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("bin").join(UPDATE_COMMAND), "#!/bin/bash\n").unwrap();
        std::fs::write(root.join("version"), format!("{version}\n")).unwrap();
    }

    #[test]
    fn not_detected_on_plain_arch() {
        let home = temp_dir("plain");
        assert_eq!(
            Omarchy::detect_in(None, &home, &home.join("usr-share-omarchy")),
            None
        );
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn detects_the_packaged_4x_layout() {
        let home = temp_dir("v4");
        let system = home.join("usr-share-omarchy");
        fake_install(&system, "4.0.0");
        let o = Omarchy::detect_in(None, &home, &system).unwrap();
        assert_eq!(o.root, system);
        assert_eq!(o.version.as_deref(), Some("4.0.0"));
        assert_eq!(o.label(), "omarchy 4.0.0");
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn detects_the_3x_checkout_in_home() {
        let home = temp_dir("v3");
        let checkout = home.join(".local/share/omarchy");
        fake_install(&checkout, "3.2.3");
        let o = Omarchy::detect_in(None, &home, &home.join("nope")).unwrap();
        assert_eq!(o.root, checkout);
        assert_eq!(o.version.as_deref(), Some("3.2.3"));
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn omarchy_path_env_wins_but_only_if_it_is_a_real_install() {
        let home = temp_dir("env");
        let custom = home.join("src/omarchy");
        let system = home.join("usr-share-omarchy");
        fake_install(&custom, "4.1.0");
        fake_install(&system, "4.0.0");
        let o = Omarchy::detect_in(Some(custom.clone()), &home, &system).unwrap();
        assert_eq!(o.root, custom);

        // A stale $OMARCHY_PATH pointing nowhere falls through.
        let o = Omarchy::detect_in(Some(home.join("gone")), &home, &system).unwrap();
        assert_eq!(o.root, system);
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn colors_file_prefers_the_4x_state_dir() {
        let home = temp_dir("colors");
        let system = home.join("usr-share-omarchy");
        fake_install(&system, "4.0.0");
        let o = Omarchy::detect_in(None, &home, &system).unwrap();
        assert_eq!(o.colors_file(), None);

        let v3 = home.join(".config/omarchy/current/theme");
        std::fs::create_dir_all(&v3).unwrap();
        std::fs::write(v3.join("colors.toml"), "background = \"#000000\"\n").unwrap();
        assert_eq!(o.colors_file(), Some(v3.join("colors.toml")));

        let v4 = home.join(".local/state/omarchy/current/theme");
        std::fs::create_dir_all(&v4).unwrap();
        std::fs::write(v4.join("colors.toml"), "background = \"#ffffff\"\n").unwrap();
        assert_eq!(o.colors_file(), Some(v4.join("colors.toml")));
        assert_eq!(
            o.theme_colors().unwrap().background(),
            Some((255, 255, 255))
        );
        std::fs::remove_dir_all(&home).ok();
    }

    #[test]
    fn parses_a_real_theme_file() {
        // Omarchy's kanagawa theme, verbatim.
        let c = ThemeColors::parse(
            r##"mode = "dark"

accent = "#dcd7ba"
selection = "#363646"
muted = "#54546D"

background = "#1f1f28"
foreground = "#dcd7ba"
red = "#c34043" # inline comment
green = '#76946a'
"##,
        );
        assert_eq!(c.background(), Some((0x1f, 0x1f, 0x28)));
        assert_eq!(c.get(&["muted"]), Some((0x54, 0x54, 0x6d)));
        assert_eq!(c.get(&["red"]), Some((0xc3, 0x40, 0x43)));
        assert_eq!(c.get(&["green"]), Some((0x76, 0x94, 0x6a)));
        assert_eq!(c.get(&["mode"]), None);
    }

    #[test]
    fn falls_back_to_legacy_ansi_names() {
        let c = ThemeColors::parse("color0 = \"#101010\"\ncolor7 = \"#e0e0e0\"\n");
        assert_eq!(c.background(), Some((0x10, 0x10, 0x10)));
        assert_eq!(c.foreground(), Some((0xe0, 0xe0, 0xe0)));
    }

    #[test]
    fn rejects_malformed_values() {
        let c = ThemeColors::parse("background = \"#12345\"\nforeground = \"red\"\nbroken\n");
        assert_eq!(c.background(), None);
        assert_eq!(c.foreground(), None);
    }

    #[test]
    fn mix_matches_the_endpoints() {
        assert_eq!(mix((0, 0, 0), (255, 255, 255), 0.0), (0, 0, 0));
        assert_eq!(mix((0, 0, 0), (255, 255, 255), 1.0), (255, 255, 255));
        assert_eq!(mix((0, 0, 0), (200, 100, 50), 0.5), (100, 50, 25));
    }
}
