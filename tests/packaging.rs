//! Static checks on packaging/: the PKGBUILDs parse as bash (and pass
//! shellcheck where it's installed), and every version in them, their
//! .SRCINFO files and the release workflow agrees with Cargo.toml.
//! makepkg itself needs Arch, so it isn't run here.

use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Release PKGBUILDs, whose pkgver must track Cargo.toml.
const PKGBUILDS: &[&str] = &["packaging/pacpad/PKGBUILD", "packaging/pacpad-bin/PKGBUILD"];

/// Every PKGBUILD, including pacpad-git, whose pkgver() derives the
/// version from git at build time.
const ALL_PKGBUILDS: &[&str] = &[
    "packaging/pacpad/PKGBUILD",
    "packaging/pacpad-bin/PKGBUILD",
    "packaging/pacpad-git/PKGBUILD",
];

/// The value of a top-level `key=value` line, quotes stripped.
fn assignment<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.strip_prefix(&format!("{key}=")))
        .map(|v| v.trim_matches(|c| c == '\'' || c == '"'))
}

/// The value of a `key = value` line in a .SRCINFO.
fn srcinfo<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|l| l.trim().strip_prefix(&format!("{key} = ")))
}

#[test]
fn pkgbuilds_are_valid_bash() {
    for p in ALL_PKGBUILDS {
        let out = Command::new("bash")
            .arg("-n")
            .arg(root().join(p))
            .output()
            .expect("bash");
        assert!(
            out.status.success(),
            "{p}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn pkgbuilds_pass_shellcheck_when_available() {
    let Ok(probe) = Command::new("shellcheck").arg("--version").output() else {
        eprintln!("shellcheck not installed; skipping");
        return;
    };
    assert!(probe.status.success());
    for p in ALL_PKGBUILDS {
        // makepkg supplies pkgdir/srcdir and reads the metadata
        // variables, which shellcheck can't know about.
        let out = Command::new("shellcheck")
            .args(["--shell=bash", "--exclude=SC2034,SC2154,SC2164"])
            .arg(root().join(p))
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{p}:\n{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
}

#[test]
fn every_version_matches_cargo_toml() {
    let cargo = read("Cargo.toml");
    let version = cargo
        .lines()
        .find_map(|l| l.strip_prefix("version = "))
        .unwrap()
        .trim_matches('"')
        .to_string();

    for p in PKGBUILDS {
        let text = read(p);
        assert_eq!(assignment(&text, "pkgver"), Some(version.as_str()), "{p}");
        assert_eq!(assignment(&text, "pkgrel"), Some("1"), "{p}");

        let si_path = Path::new(p).with_file_name(".SRCINFO");
        let si = read(si_path.to_str().unwrap());
        assert_eq!(
            srcinfo(&si, "pkgver"),
            Some(version.as_str()),
            "{si_path:?}"
        );
        assert_eq!(srcinfo(&si, "pkgrel"), Some("1"), "{si_path:?}");
        assert!(
            si.contains(&format!("/v{version}")),
            "{si_path:?} source should point at the v{version} tag"
        );
        assert_eq!(
            srcinfo(&si, "pkgname"),
            assignment(&text, "pkgname"),
            "{si_path:?} pkgname"
        );
        assert_eq!(
            srcinfo(&si, "pkgdesc"),
            assignment(&text, "pkgdesc"),
            "{si_path:?} pkgdesc"
        );
    }
}

#[test]
fn bin_package_downloads_the_asset_the_release_workflow_uploads() {
    let workflow = read(".github/workflows/release.yml");
    assert!(workflow.contains("TARGET: x86_64-unknown-linux-gnu"));
    // release.yml packages with scripts/build.sh, which names the tarball.
    assert!(workflow.contains("scripts/build.sh"));
    assert!(workflow.contains(r#"ASSET=dist/pacpad-${GITHUB_REF_NAME}-${TARGET}.tar.gz"#));
    let build = read("scripts/build.sh");
    assert!(build.contains(r#"name="pacpad-v${version}-${target}""#));
    assert!(build.contains(r#"target=${TARGET:-"#));
    assert!(workflow.contains("tags: [\"v*\"]"));

    let si = read("packaging/pacpad-bin/.SRCINFO");
    let version = srcinfo(&si, "pkgver").unwrap();
    let asset =
        format!("releases/download/v{version}/pacpad-v{version}-x86_64-unknown-linux-gnu.tar.gz");
    assert!(
        si.contains(&asset),
        "pacpad-bin .SRCINFO should fetch {asset}"
    );

    // The tarball's top-level directory is what package() cd's into.
    let pkgbuild = read("packaging/pacpad-bin/PKGBUILD");
    assert!(pkgbuild.contains(r#"cd "$_pkgname-v$pkgver-x86_64-unknown-linux-gnu""#));
}

#[test]
fn git_package_srcinfo_matches_its_pkgbuild() {
    let pkgbuild = read("packaging/pacpad-git/PKGBUILD");
    let si = read("packaging/pacpad-git/.SRCINFO");
    assert_eq!(srcinfo(&si, "pkgname"), assignment(&pkgbuild, "pkgname"));
    assert_eq!(srcinfo(&si, "pkgdesc"), assignment(&pkgbuild, "pkgdesc"));
    assert_eq!(srcinfo(&si, "conflicts"), Some("pacpad"));
    assert!(si.contains("git+https://github.com/ric-v/pacpad.git"));
}

#[test]
fn app_icon_and_desktop_entry_exist_with_expected_fields() {
    let svg = read("assets/pacpad.svg");
    assert!(svg.contains("<svg"));
    assert!(svg.contains("viewBox=\"0 0 256 256\""), "square viewBox");
    assert!(!svg.contains("<image"));
    assert!(!svg.contains("<text"));
    assert!(!svg.contains("href="));

    let desktop = read("assets/pacpad.desktop");
    for want in [
        "Type=Application",
        "Name=pacpad",
        "Exec=pacpad",
        "Terminal=true",
        "Icon=pacpad",
        "Categories=System;PackageManager;",
        "Comment=",
        "Keywords=",
    ] {
        assert!(desktop.contains(want), "desktop entry missing {want:?}");
    }
}

#[test]
fn every_pkgbuild_installs_the_icon_and_desktop_entry() {
    for p in ALL_PKGBUILDS {
        let text = read(p);
        assert!(
            text.contains(
                "install -Dm644 assets/pacpad.svg \"$pkgdir/usr/share/icons/hicolor/scalable/apps/pacpad.svg\""
            ),
            "{p} should install the icon"
        );
        assert!(
            text.contains(
                "install -Dm644 assets/pacpad.desktop \"$pkgdir/usr/share/applications/pacpad.desktop\""
            ),
            "{p} should install the desktop entry"
        );
    }

    // The release tarball that pacpad-bin packages must contain them.
    let build = read("scripts/build.sh");
    assert!(build.contains("assets/pacpad.svg"));
    assert!(build.contains("assets/pacpad.desktop"));
    assert!(build.contains("\"$dist/$name/assets/\""));

    // Local install copies them into the XDG user data dir; uninstall
    // removes them.
    let install = read("scripts/install.sh");
    assert!(install.contains("icons/hicolor/scalable/apps/pacpad.svg"));
    assert!(install.contains("applications/pacpad.desktop"));
    assert!(install.contains("XDG_DATA_HOME"));
}

#[test]
fn scripts_are_valid_bash() {
    for p in ["scripts/build.sh", "scripts/install.sh"] {
        let out = Command::new("bash")
            .arg("-n")
            .arg(root().join(p))
            .output()
            .expect("bash");
        assert!(
            out.status.success(),
            "{p}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
