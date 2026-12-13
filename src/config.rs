//! `~/.config/pacpad/config.toml` -- entirely optional; every field
//! has a sensible auto-detected fallback (see `launcher::browser` and
//! `launcher::terminal`). A missing or malformed file is never fatal:
//! this is user convenience, not something pacpad depends on to run.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    /// Overrides browser auto-detection -- a binary name (looked up on
    /// `$PATH`) or an absolute path.
    pub browser: Option<String>,
    /// Overrides terminal auto-detection -- must be one of the known
    /// binaries in `launcher::terminal`'s table to have any effect.
    pub terminal: Option<String>,
    /// Overrides AUR helper auto-detection (see `aur::helper`) -- a
    /// binary name looked up on `$PATH`. Ignored (falls through to
    /// detection) if it doesn't resolve to something installed.
    pub aur_helper: Option<String>,
    /// `false` turns off the Search tab's AUR lookups (same as
    /// `--no-aur`). On by default.
    pub aur_search: Option<bool>,
    /// `false` turns off the automatic background repo sync on startup
    /// (same as `--no-check`). On by default.
    pub check_updates: Option<bool>,
    /// On Omarchy, `false` makes "update system" run the plain
    /// `pacman`/AUR-helper `-Syu` instead of `omarchy-update`. On by
    /// default. Ignored elsewhere.
    pub omarchy_update: Option<bool>,
    /// On Omarchy, `false` keeps pacpad's own washi palette instead of
    /// following the current Omarchy theme. On by default. Ignored
    /// elsewhere.
    pub omarchy_theme: Option<bool>,
    /// On Omarchy, `false` hides Omarchy's own web apps and TUIs from
    /// the Apps tab, leaving only pacpad's. On by default. Ignored
    /// elsewhere.
    pub omarchy_apps: Option<bool>,
    /// A built-in palette: `"washi"` (default), `"arcade"` or
    /// `"mono"`. Wins over the Omarchy theme; `NO_COLOR` wins over
    /// both.
    pub theme: Option<String>,
    /// `false` freezes every animation on its resting frame and skips
    /// the startup splash (same as `--no-anim`). On by default.
    pub animations: Option<bool>,
    /// `true` draws the mascot with plain ASCII (`C`, `&`, `o`) for
    /// fonts that lack the `ᗧ ᗣ` glyphs. Off by default.
    pub ascii_glyphs: Option<bool>,
    /// `false` shows package transactions as the raw terminal from the
    /// start, instead of the animated overlay. On by default.
    pub overlay: Option<bool>,
    /// `false` keeps the system language for pacman's messages while
    /// the overlay is on. By default pacpad runs transactions with
    /// `LC_MESSAGES=C` so it can recognise pacman's prompts.
    pub overlay_english: Option<bool>,
}

impl Config {
    pub fn load() -> Self {
        Self::load_from(&default_path())
    }

    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }
}

fn default_path() -> PathBuf {
    crate::xdg::config_home().join("pacpad").join("config.toml")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_yields_defaults() {
        let cfg = Config::load_from(Path::new("/nonexistent/pacpad-config-test.toml"));
        assert!(cfg.browser.is_none());
        assert!(cfg.terminal.is_none());
    }

    #[test]
    fn malformed_toml_yields_defaults_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "this is not valid toml {{{").unwrap();

        let cfg = Config::load_from(&path);
        assert!(cfg.browser.is_none());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_both_overrides() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "browser = \"brave\"\nterminal = \"wezterm\"\n").unwrap();

        let cfg = Config::load_from(&path);
        assert_eq!(cfg.browser.as_deref(), Some("brave"));
        assert_eq!(cfg.terminal.as_deref(), Some("wezterm"));
        assert_eq!(cfg.aur_search, None);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_aur_search_off() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-aur-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "aur_search = false\n").unwrap();
        assert_eq!(Config::load_from(&path).aur_search, Some(false));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_check_updates_off() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "check_updates = false\n").unwrap();
        assert_eq!(Config::load_from(&path).check_updates, Some(false));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_look_and_overlay_settings() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "theme = \"arcade\"\nanimations = false\nascii_glyphs = true\noverlay = false\noverlay_english = false\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.theme.as_deref(), Some("arcade"));
        assert_eq!(cfg.animations, Some(false));
        assert_eq!(cfg.ascii_glyphs, Some(true));
        assert_eq!(cfg.overlay, Some(false));
        assert_eq!(cfg.overlay_english, Some(false));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn parses_omarchy_opt_outs() {
        let dir = std::env::temp_dir().join(format!("pacpad-cfg-omarchy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "omarchy_update = false\nomarchy_theme = false\nomarchy_apps = false\n",
        )
        .unwrap();
        let cfg = Config::load_from(&path);
        assert_eq!(cfg.omarchy_update, Some(false));
        assert_eq!(cfg.omarchy_theme, Some(false));
        assert_eq!(cfg.omarchy_apps, Some(false));
        std::fs::remove_dir_all(&dir).ok();
    }
}
