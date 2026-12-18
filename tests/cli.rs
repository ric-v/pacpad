//! Runs the built `pacpad` binary against fixture databases (through
//! `--pacman-conf` and a throwaway HOME/XDG_CACHE_HOME), checking
//! stdout and exit codes of the headless commands. Nothing here
//! touches the real pacman databases or runs pacman itself.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Sandbox {
    dir: PathBuf,
    conf: PathBuf,
    /// Where the binary's AUR queries go. Defaults to a closed local
    /// port so tests never hit the real network; tests that need AUR
    /// results point this at a loopback stub.
    aur_url: String,
}

impl Sandbox {
    /// A temp dir holding a pacman.conf whose DBPath points at
    /// `tests/fixtures/<fixture>`, with `repos` as its sections.
    fn new(fixture: &str, repos: &[&str]) -> Sandbox {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "pacpad-cli-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let db = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture);
        let mut text = format!("[options]\nDBPath = {}/\n", db.display());
        for r in repos {
            text.push_str(&format!("\n[{r}]\n"));
        }
        let conf = dir.join("pacman.conf");
        std::fs::write(&conf, text).unwrap();
        Sandbox {
            dir,
            conf,
            aur_url: "http://127.0.0.1:9".to_string(),
        }
    }

    fn updates() -> Sandbox {
        Sandbox::new("updates", &["core", "extra"])
    }

    fn with_aur_url(mut self, url: String) -> Sandbox {
        self.aur_url = url;
        self
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_pacpad"))
            .arg("--pacman-conf")
            .arg(&self.conf)
            .args(args)
            .env("HOME", self.dir.join("home"))
            .env("XDG_CACHE_HOME", self.dir.join("cache"))
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .env("XDG_DATA_HOME", self.dir.join("data"))
            .env("PACPAD_AUR_URL", &self.aur_url)
            .output()
            .expect("run pacpad")
    }
}

fn aur_stub(body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{addr}")
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn stdout(o: &Output) -> String {
    String::from_utf8(o.stdout.clone()).unwrap()
}

#[test]
fn updates_lists_name_old_new_and_exits_zero() {
    let sb = Sandbox::updates();
    let out = sb.run(&["updates"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        stdout(&out),
        "less 1:668-1 -> 1:679-1\n\
         ripgrep 14.1.1-1 -> 15.2.0-1\n\
         zoxide 0.9.8-1 -> 1:0.9.0-1\n"
    );
}

#[test]
fn updates_include_aur_updates_and_count_them() {
    let body = include_str!("fixtures/aur/info-batch.json");
    let sb = Sandbox::updates().with_aur_url(aur_stub(body));

    let out = sb.run(&["updates"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(
        stdout(&out),
        "less 1:668-1 -> 1:679-1\n\
         ripgrep 14.1.1-1 -> 15.2.0-1\n\
         yay-bin 12.4.2-1 -> 12.5.0-1 [aur]\n\
         zoxide 0.9.8-1 -> 1:0.9.0-1\n"
    );

    let out = sb.run(&["updates", "--count"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(stdout(&out), "4\n");

    let out = sb.run(&["--no-aur", "updates", "--count"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert_eq!(stdout(&out), "3\n");
}

#[test]
fn desktop_install_writes_xdg_files_and_uninstall_removes_them() {
    let sb = Sandbox::updates();
    let icon = sb.dir.join("data/icons/hicolor/scalable/apps/pacpad.svg");
    let desktop = sb.dir.join("data/applications/pacpad.desktop");

    let out = sb.run(&["desktop", "install"]);
    assert!(out.status.success(), "{out:?}");
    assert!(icon.exists());
    assert!(desktop.exists());
    let svg = std::fs::read_to_string(&icon).unwrap();
    assert!(svg.trim_start().starts_with("<svg"), "{svg}");
    let entry = std::fs::read_to_string(&desktop).unwrap();
    for want in [
        "Type=Application",
        "Name=pacpad",
        "Exec=pacpad",
        "Terminal=true",
        "Icon=pacpad",
        "Categories=System;PackageManager;",
    ] {
        assert!(entry.contains(want), "missing {want:?} in:\n{entry}");
    }

    let out = sb.run(&["--dry-run", "desktop", "uninstall"]);
    assert!(out.status.success(), "{out:?}");
    assert!(icon.exists(), "dry-run must not remove files");
    assert!(desktop.exists());

    let out = sb.run(&["desktop", "uninstall"]);
    assert!(out.status.success(), "{out:?}");
    assert!(!icon.exists());
    assert!(!desktop.exists());
}

#[test]
fn desktop_dry_run_install_writes_nothing() {
    let sb = Sandbox::updates();
    let out = sb.run(&["--dry-run", "desktop", "install"]);
    assert!(out.status.success(), "{out:?}");
    assert!(stdout(&out).contains("[dry-run]"));
    assert!(!sb
        .dir
        .join("data/icons/hicolor/scalable/apps/pacpad.svg")
        .exists());
    assert!(!sb.dir.join("data/applications/pacpad.desktop").exists());
}

#[test]
fn updates_count_prints_just_the_number() {
    let sb = Sandbox::updates();
    let out = sb.run(&["updates", "--count"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(stdout(&out), "3\n");
}

#[test]
fn updates_exits_two_when_nothing_is_out_of_date() {
    // The original fixture: every installed repo package matches sync.
    let sb = Sandbox::new("", &["extra"]);
    let out = sb.run(&["updates"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert_eq!(stdout(&out), "");

    let out = sb.run(&["updates", "--count"]);
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout(&out), "0\n");
}

#[test]
fn updates_with_a_missing_pacman_conf_is_an_error_not_exit_two() {
    let sb = Sandbox::updates();
    let out = Command::new(env!("CARGO_BIN_EXE_pacpad"))
        .args(["--pacman-conf", "/nonexistent/pacman.conf", "updates"])
        .env("HOME", sb.dir.join("home"))
        .env("XDG_CACHE_HOME", sb.dir.join("cache"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
}

#[test]
fn list_defaults_to_every_installed_package() {
    let sb = Sandbox::updates();
    let out = sb.run(&["list"]);
    assert!(out.status.success());
    assert_eq!(
        stdout(&out),
        "bat\neza\nless\nlibgit2\noniguruma\nripgrep\nyay-bin\nzoxide\n"
    );
}

#[test]
fn list_filters() {
    let sb = Sandbox::updates();
    let cases = [
        ("--explicit", "bat\neza\nripgrep\nyay-bin\nzoxide\n"),
        ("--deps", "less\nlibgit2\noniguruma\n"),
        ("--foreign", "yay-bin\n"),
        ("--orphans", "libgit2\noniguruma\n"),
    ];
    for (flag, want) in cases {
        let out = sb.run(&["list", flag]);
        assert!(out.status.success(), "{flag}: {out:?}");
        assert_eq!(stdout(&out), want, "{flag}");
    }
}

#[test]
fn list_filters_are_mutually_exclusive() {
    let sb = Sandbox::updates();
    let out = sb.run(&["list", "--explicit", "--orphans"]);
    assert_eq!(out.status.code(), Some(2), "clap usage error");
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot be used with"));
}

#[test]
fn info_shows_the_detail_fields_for_an_installed_package() {
    let sb = Sandbox::updates();
    let out = sb.run(&["info", "ripgrep"]);
    assert!(out.status.success(), "{out:?}");
    let text = stdout(&out);
    for want in [
        "Name            : ripgrep",
        "Version         : 14.1.1-1",
        "Update          : 15.2.0-1 available",
        "Repository      : extra",
        "Description     : A search tool that combines",
        "URL             : https://github.com/BurntSushi/ripgrep",
        "Install Reason  : explicitly installed",
        "Installed Size  : 1.0 MB",
        "Download Size   : 512.0 KB",
    ] {
        assert!(text.contains(want), "missing {want:?} in:\n{text}");
    }
}

#[test]
fn info_marks_orphans_and_foreign_packages() {
    let sb = Sandbox::updates();
    let text = stdout(&sb.run(&["info", "libgit2"]));
    assert!(text.contains("orphan"), "{text}");
    assert!(!text.contains("Update"), "{text}");

    let text = stdout(&sb.run(&["info", "yay-bin"]));
    assert!(text.contains("Repository      : foreign"), "{text}");
    assert!(!text.contains("Download Size"), "{text}");
}

#[test]
fn info_on_a_package_that_is_only_in_a_repo() {
    let sb = Sandbox::updates();
    let text = stdout(&sb.run(&["info", "fd"]));
    assert!(text.contains("Install Reason  : not installed"), "{text}");
    assert!(text.contains("Repository      : extra"), "{text}");
}

#[test]
fn info_on_an_unknown_package_fails() {
    let sb = Sandbox::updates();
    let out = sb.run(&["info", "no-such-package"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("not found"));
}
