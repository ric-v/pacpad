//! Reproducible export/import manifest for pacpad, plus a commented
//! default `~/.config/pacpad/config.toml` template.

use std::collections::HashSet;
use std::path::Path;

use anyhow::Context;
use serde::{Deserialize, Serialize};

/// A snapshot of installed packages (repo and foreign/AUR) alongside
/// pacpad-managed web apps and TUI launchers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub packages: Vec<String>,
    #[serde(default)]
    pub foreign: Vec<String>,
    #[serde(default)]
    pub webapps: Vec<ManifestWebapp>,
    #[serde(default)]
    pub tuiapps: Vec<ManifestTuiApp>,
}

/// A portable web app entry stored inside a [`Manifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestWebapp {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// A portable TUI launcher entry stored inside a [`Manifest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestTuiApp {
    pub name: String,
    pub command: String,
    pub style: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Items present in a [`Manifest`] that are missing on the current system.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ManifestDiff {
    pub missing_repo: Vec<String>,
    pub missing_foreign: Vec<String>,
    pub missing_webapps: Vec<ManifestWebapp>,
    pub missing_tuiapps: Vec<ManifestTuiApp>,
}

impl Manifest {
    /// Serializes this manifest to pretty-printed TOML.
    pub fn to_toml(&self) -> anyhow::Result<String> {
        toml::to_string_pretty(self).context("serialize manifest to TOML")
    }

    /// Parses a manifest from TOML text.
    pub fn from_toml(text: &str) -> anyhow::Result<Self> {
        toml::from_str(text).context("parse manifest TOML")
    }

    /// Writes this manifest to `path`, creating parent directories if needed.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = self.to_toml()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create directory {}", parent.display()))?;
            }
        }
        std::fs::write(path, text).with_context(|| format!("write manifest {}", path.display()))
    }

    /// Reads and parses a manifest from `path`.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("read manifest {}", path.display()))?;
        Self::from_toml(&text)
    }
}

/// Computes which packages, web apps, and TUI apps from `manifest` are
/// not yet present on the system, preserving manifest order.
pub fn diff(
    manifest: &Manifest,
    installed_names: &[String],
    existing_webapps: &[String],
    existing_tuiapps: &[String],
) -> ManifestDiff {
    let installed: HashSet<&str> = installed_names.iter().map(String::as_str).collect();
    let webapps: HashSet<&str> = existing_webapps.iter().map(String::as_str).collect();
    let tuiapps: HashSet<&str> = existing_tuiapps.iter().map(String::as_str).collect();

    let missing_repo = manifest
        .packages
        .iter()
        .filter(|pkg| !installed.contains(pkg.as_str()))
        .cloned()
        .collect();
    let missing_foreign = manifest
        .foreign
        .iter()
        .filter(|pkg| !installed.contains(pkg.as_str()))
        .cloned()
        .collect();
    let missing_webapps = manifest
        .webapps
        .iter()
        .filter(|app| !webapps.contains(app.name.as_str()))
        .cloned()
        .collect();
    let missing_tuiapps = manifest
        .tuiapps
        .iter()
        .filter(|app| !tuiapps.contains(app.name.as_str()))
        .cloned()
        .collect();

    ManifestDiff {
        missing_repo,
        missing_foreign,
        missing_webapps,
        missing_tuiapps,
    }
}

/// Returns a commented default `~/.config/pacpad/config.toml` template
/// covering every supported configuration key.
pub fn default_config_toml() -> &'static str {
    r#"# pacpad configuration (~/.config/pacpad/config.toml)
# Every option is optional; uncomment to override auto-detected defaults.

# Browser binary name (on $PATH) or absolute path for launching web apps.
# browser = "chromium"

# Terminal binary name for launching TUI apps (must be a supported terminal).
# terminal = "alacritty"

# AUR helper binary name (on $PATH), e.g. "paru" or "yay".
# aur_helper = "paru"

# Search the AUR in the Search tab (same as --no-aur when false).
# aur_search = true

# Automatically sync repo metadata in the background on startup (same as --no-check when false).
# check_updates = true

# On Omarchy, run `omarchy-update` for system updates instead of plain pacman/AUR -Syu.
# omarchy_update = true

# On Omarchy, follow the current Omarchy theme instead of pacpad's built-in palette.
# omarchy_theme = true

# On Omarchy, show Omarchy's own web apps and TUI launchers in the Apps tab.
# omarchy_apps = true

# Built-in theme palette: "washi" (default), "arcade", or "mono".
# Wins over the Omarchy theme; NO_COLOR wins over both.
# theme = "washi"

# Enable animations and the startup splash (same as --no-anim when false).
# animations = true

# Draw the mascot with plain ASCII glyphs (C, &, o) for fonts missing Unicode glyphs.
# ascii_glyphs = false

# Show package transactions inside the animated overlay instead of the raw terminal.
# overlay = true

# Run pacman with LC_MESSAGES=C while the overlay is active so prompts are recognised.
# overlay_english = true
"#
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_manifest() -> Manifest {
        Manifest {
            packages: vec!["git".into(), "neovim".into(), "ripgrep".into()],
            foreign: vec!["yay-bin".into(), "zen-browser-bin".into()],
            webapps: vec![
                ManifestWebapp {
                    name: "Linear".into(),
                    url: "https://linear.app".into(),
                    icon: Some("linear".into()),
                },
                ManifestWebapp {
                    name: "Docs".into(),
                    url: "https://docs.rs".into(),
                    icon: None,
                },
            ],
            tuiapps: vec![
                ManifestTuiApp {
                    name: "btop".into(),
                    command: "btop".into(),
                    style: "tile".into(),
                    icon: None,
                },
                ManifestTuiApp {
                    name: "lazygit".into(),
                    command: "lazygit".into(),
                    style: "float".into(),
                    icon: Some("git".into()),
                },
            ],
        }
    }

    #[test]
    fn toml_roundtrip_preserves_all_fields() {
        let original = sample_manifest();
        let text = original.to_toml().expect("serialize manifest");
        let parsed = Manifest::from_toml(&text).expect("deserialize manifest");
        assert_eq!(parsed, original);
    }

    #[test]
    fn empty_toml_parses_to_default_manifest() {
        let parsed = Manifest::from_toml("").expect("parse empty TOML");
        assert_eq!(parsed, Manifest::default());
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pacpad-manifest-{}", std::process::id()));
        let path = dir.join("nested").join("pacpad.toml");
        let original = sample_manifest();

        original.save(&path).expect("save manifest");
        let loaded = Manifest::load(&path).expect("load manifest");
        assert_eq!(loaded, original);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn diff_reports_only_missing_entries_in_manifest_order() {
        let manifest = sample_manifest();
        let installed = vec!["neovim".into(), "yay-bin".into()];
        let existing_webapps = vec!["Docs".into()];
        let existing_tuiapps = vec!["btop".into()];

        let result = diff(&manifest, &installed, &existing_webapps, &existing_tuiapps);
        assert_eq!(result.missing_repo, vec!["git", "ripgrep"]);
        assert_eq!(result.missing_foreign, vec!["zen-browser-bin"]);
        assert_eq!(result.missing_webapps.len(), 1);
        assert_eq!(result.missing_webapps[0].name, "Linear");
        assert_eq!(result.missing_tuiapps.len(), 1);
        assert_eq!(result.missing_tuiapps[0].name, "lazygit");
    }

    #[test]
    fn diff_is_empty_when_everything_is_present() {
        let manifest = sample_manifest();
        let installed = vec![
            "git".into(),
            "neovim".into(),
            "ripgrep".into(),
            "yay-bin".into(),
            "zen-browser-bin".into(),
        ];
        let existing_webapps = vec!["Linear".into(), "Docs".into()];
        let existing_tuiapps = vec!["btop".into(), "lazygit".into()];

        let result = diff(&manifest, &installed, &existing_webapps, &existing_tuiapps);
        assert_eq!(result, ManifestDiff::default());
    }

    #[test]
    fn default_config_toml_parses_cleanly() {
        let template = default_config_toml();
        let cfg: crate::config::Config =
            toml::from_str(template).expect("default config template should be valid TOML");
        assert!(cfg.browser.is_none());
        assert!(cfg.terminal.is_none());
        assert!(cfg.theme.is_none());
        assert!(cfg.overlay.is_none());
    }
}
