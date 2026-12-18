//! Installs pacpad's own icon and desktop entry into the XDG user
//! data directory so a local install (or an in-app self-update) shows
//! up in app launchers with a current icon and name.
//!
//! Both files are embedded in the binary: `pacpad desktop install`
//! must work from anywhere, without the source checkout or release
//! tarball still lying around.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const ICON_SVG: &str = include_str!("../assets/pacpad.svg");
pub const DESKTOP_ENTRY: &str = include_str!("../assets/pacpad.desktop");

pub fn icon_path_in(data_home: &Path) -> PathBuf {
    data_home
        .join("icons")
        .join("hicolor")
        .join("scalable")
        .join("apps")
        .join("pacpad.svg")
}

pub fn desktop_path_in(data_home: &Path) -> PathBuf {
    data_home.join("applications").join("pacpad.desktop")
}

/// Writes the embedded icon and desktop entry under the current XDG
/// data home and refreshes caches when the tools are present.
pub fn install() -> anyhow::Result<()> {
    install_in(&crate::xdg::data_home())
}

pub fn install_in(data_home: &Path) -> anyhow::Result<()> {
    let icon = icon_path_in(data_home);
    let desktop = desktop_path_in(data_home);
    if let Some(parent) = icon.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", parent.display()))?;
    }
    if let Some(parent) = desktop.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| anyhow::anyhow!("creating {}: {e}", parent.display()))?;
    }
    fs::write(&icon, ICON_SVG).map_err(|e| anyhow::anyhow!("writing {}: {e}", icon.display()))?;
    fs::write(&desktop, DESKTOP_ENTRY)
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", desktop.display()))?;
    refresh_caches(data_home);
    Ok(())
}

pub fn uninstall_in(data_home: &Path) -> anyhow::Result<()> {
    remove_if_exists(&icon_path_in(data_home))?;
    remove_if_exists(&desktop_path_in(data_home))?;
    refresh_caches(data_home);
    Ok(())
}

fn remove_if_exists(path: &Path) -> anyhow::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow::anyhow!("removing {}: {e}", path.display())),
    }
}

/// Best-effort cache refresh: run the desktop tools only when they
/// are installed, and never treat their absence (or failure, e.g. no
/// `index.theme` in a bare user theme dir) as an install error.
fn refresh_caches(data_home: &Path) {
    let theme_dir = data_home.join("icons").join("hicolor");
    if crate::which::which("gtk-update-icon-cache").is_some() {
        let _ = Command::new("gtk-update-icon-cache")
            .args(["-q", "-t", "-f"])
            .arg(&theme_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    if crate::which::which("update-desktop-database").is_some() {
        let _ = Command::new("update-desktop-database")
            .arg(data_home.join("applications"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_data_home(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pacpad-desktop-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn install_writes_both_files_at_the_xdg_paths() {
        let home = temp_data_home("install");
        install_in(&home).unwrap();

        let icon = home.join("icons/hicolor/scalable/apps/pacpad.svg");
        let desktop = home.join("applications/pacpad.desktop");
        assert_eq!(fs::read_to_string(&icon).unwrap(), ICON_SVG);
        assert_eq!(fs::read_to_string(&desktop).unwrap(), DESKTOP_ENTRY);
        assert!(ICON_SVG.trim_start().starts_with("<svg"));
        assert!(DESKTOP_ENTRY.contains("Icon=pacpad"));
        assert!(DESKTOP_ENTRY.contains("Terminal=true"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn uninstall_removes_both_files_and_is_idempotent() {
        let home = temp_data_home("uninstall");
        install_in(&home).unwrap();
        uninstall_in(&home).unwrap();
        assert!(!icon_path_in(&home).exists());
        assert!(!desktop_path_in(&home).exists());
        // Removing again is still a success.
        uninstall_in(&home).unwrap();

        let _ = fs::remove_dir_all(&home);
    }
}
