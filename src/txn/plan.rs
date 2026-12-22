//! Turns an intended action into the exact command line that will run
//! -- pure computation, no I/O, no process spawning. This is what
//! makes the whole write path testable without root: every branch
//! here (recursive vs. plain remove, pacman vs. an AUR helper) is a
//! golden-test-able function from inputs to an argv.
//!
//! Every command that touches the package database runs through
//! `sudo` unless it's delegated to an AUR helper (`yay`/`paru`), which
//! elevates internally for its own pacman calls -- wrapping a helper
//! invocation in `sudo` too would ask for a password to run a program
//! that immediately re-prompts for one itself.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Human-readable form for the confirm modal -- what actually runs
    /// via `program`/`args` is the source of truth; this is `program`
    /// plus `args` space-joined (with defensive quoting for any
    /// argument that happens to contain whitespace, though package
    /// names never do in practice).
    pub display: String,
}

impl PlannedCommand {
    fn new(program: &str, args: Vec<String>) -> Self {
        let mut display = String::from(program);
        for a in &args {
            display.push(' ');
            if a.contains(' ') {
                display.push('"');
                display.push_str(a);
                display.push('"');
            } else {
                display.push_str(a);
            }
        }
        PlannedCommand {
            program: program.to_string(),
            args,
            display,
        }
    }
}

/// How pacpad itself is installed, so self-update preserves the user's
/// install method when invoking `scripts/install.sh`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfUpdateMode {
    Bin,
    Source,
    Git,
    Local,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Install {
        packages: Vec<String>,
    },
    /// `recursive` selects `-Rns` (also remove now-unneeded
    /// dependencies and their configs) vs. plain `-R` -- the confirm
    /// modal offers this as a toggle, per the plan.
    Remove {
        packages: Vec<String>,
        recursive: bool,
    },
    Reinstall {
        packages: Vec<String>,
    },
    /// Removes every orphan (`pacman -Qdt` semantics, computed by the
    /// index) by explicit name with `-Rns`, so the confirm modal can
    /// show the exact list rather than a `$(pacman -Qdtq)` subshell.
    RemoveOrphans {
        packages: Vec<String>,
    },
    MarkExplicit {
        packages: Vec<String>,
    },
    MarkDependency {
        packages: Vec<String>,
    },
    UpdateSystem,
    /// Upgrades just these repo packages with `pacman -S --needed`.
    Upgrade {
        packages: Vec<String>,
    },
    /// Upgrades selected AUR updates through the AUR helper
    /// (`helper -S --needed`); refused before planning if no helper
    /// is installed.
    AurUpgrade {
        packages: Vec<String>,
    },
    ListFiles {
        package: String,
    },
    /// Installs a local package archive with `pacman -U <archive>`.
    Downgrade {
        archive: String,
    },
    /// Cleans the pacman package cache with `paccache -rk <keep>`.
    CleanCache {
        keep: usize,
    },
    /// Queries which package owns `path` with `pacman -Qo <path>`.
    #[allow(dead_code)]
    Owns {
        path: String,
    },
    OpenUrl {
        url: String,
    },
    /// Upgrades pacpad itself via its official GitHub `install.sh`.
    SelfUpdate {
        version: String,
        mode: SelfUpdateMode,
    },
}

impl Action {
    /// The packages this action targets, for display in the confirm
    /// modal and for the guard check. Empty for actions with no
    /// package list (`UpdateSystem`, `OpenUrl`).
    pub fn packages(&self) -> &[String] {
        match self {
            Action::Install { packages }
            | Action::Remove { packages, .. }
            | Action::Reinstall { packages }
            | Action::RemoveOrphans { packages }
            | Action::MarkExplicit { packages }
            | Action::MarkDependency { packages }
            | Action::Upgrade { packages }
            | Action::AurUpgrade { packages } => packages,
            Action::UpdateSystem
            | Action::ListFiles { .. }
            | Action::Downgrade { .. }
            | Action::CleanCache { .. }
            | Action::Owns { .. }
            | Action::OpenUrl { .. }
            | Action::SelfUpdate { .. } => &[],
        }
    }

    pub fn is_destructive_removal(&self) -> bool {
        matches!(self, Action::Remove { .. } | Action::RemoveOrphans { .. })
    }
}

/// `aur_helper`: the detected helper binary (`yay`, `paru`, ...), if
/// any -- used for `Install`/`Reinstall`/`UpdateSystem` when at least
/// one target package isn't in any configured repo. Passed in rather
/// than detected here: detection is Phase 5's job (`aur::helper`);
/// this function only ever branches on the `Option` it's given.
pub fn plan(action: &Action, aur_helper: Option<&str>) -> PlannedCommand {
    plan_with_opts(action, aur_helper, "sudo", &[], &[])
}

/// Like [`plan`], but allows overriding the privilege escalation
/// command (`"sudo"`, `"doas"`, ...) and appending extra arguments for
/// `pacman` or the AUR helper.
pub fn plan_with_opts(
    action: &Action,
    aur_helper: Option<&str>,
    privilege_cmd: &str,
    pacman_args: &[String],
    aur_helper_args: &[String],
) -> PlannedCommand {
    match action {
        Action::Install { packages } => match aur_helper {
            Some(helper) => PlannedCommand::new(helper, args_with("-S", aur_helper_args, packages)),
            None => PlannedCommand::new(
                privilege_cmd,
                prefixed_args("pacman", "-S", pacman_args, packages),
            ),
        },
        Action::Remove {
            packages,
            recursive,
        } => {
            let flag = if *recursive { "-Rns" } else { "-R" };
            PlannedCommand::new(
                privilege_cmd,
                prefixed_args("pacman", flag, pacman_args, packages),
            )
        }
        Action::RemoveOrphans { packages } => PlannedCommand::new(
            privilege_cmd,
            prefixed_args("pacman", "-Rns", pacman_args, packages),
        ),
        Action::Reinstall { packages } => match aur_helper {
            Some(helper) => PlannedCommand::new(helper, args_with("-S", aur_helper_args, packages)),
            None => PlannedCommand::new(
                privilege_cmd,
                prefixed_args("pacman", "-S", pacman_args, packages),
            ),
        },
        Action::MarkExplicit { packages } => PlannedCommand::new(
            privilege_cmd,
            prefixed_args_2("pacman", "-D", "--asexplicit", pacman_args, packages),
        ),
        Action::MarkDependency { packages } => PlannedCommand::new(
            privilege_cmd,
            prefixed_args_2("pacman", "-D", "--asdeps", pacman_args, packages),
        ),
        Action::UpdateSystem => match aur_helper {
            Some(helper) => {
                let mut args = vec!["-Syu".to_string()];
                args.extend(aur_helper_args.iter().cloned());
                PlannedCommand::new(helper, args)
            }
            None => {
                let mut args = vec!["pacman".to_string(), "-Syu".to_string()];
                args.extend(pacman_args.iter().cloned());
                PlannedCommand::new(privilege_cmd, args)
            }
        },
        Action::Upgrade { packages } => PlannedCommand::new(
            privilege_cmd,
            prefixed_args_2("pacman", "-S", "--needed", pacman_args, packages),
        ),
        Action::AurUpgrade { packages } => match aur_helper {
            Some(helper) => {
                let mut args = vec!["-S".to_string(), "--needed".to_string()];
                args.extend(aur_helper_args.iter().cloned());
                args.extend(packages.iter().cloned());
                PlannedCommand::new(helper, args)
            }
            None => PlannedCommand::new(
                privilege_cmd,
                prefixed_args_2("pacman", "-S", "--needed", pacman_args, packages),
            ),
        },
        Action::ListFiles { package } => {
            PlannedCommand::new("pacman", vec!["-Ql".to_string(), package.clone()])
        }
        Action::Downgrade { archive } => {
            let mut args = vec!["pacman".to_string(), "-U".to_string()];
            args.extend(pacman_args.iter().cloned());
            args.push(archive.clone());
            PlannedCommand::new(privilege_cmd, args)
        }
        Action::CleanCache { keep } => PlannedCommand::new(
            privilege_cmd,
            vec!["paccache".to_string(), "-rk".to_string(), keep.to_string()],
        ),
        Action::Owns { path } => {
            PlannedCommand::new("pacman", vec!["-Qo".to_string(), path.clone()])
        }
        Action::OpenUrl { url } => PlannedCommand::new("xdg-open", vec![url.clone()]),
        Action::SelfUpdate { version, mode } => {
            let flags = match mode {
                SelfUpdateMode::Bin => format!("--version v{version}"),
                SelfUpdateMode::Source => format!("--source --version v{version}"),
                SelfUpdateMode::Git => "--git".to_string(),
                SelfUpdateMode::Local => format!("--local --version v{version}"),
            };
            let script = format!(
                "curl -fsSL https://raw.githubusercontent.com/ric-v/pacpad/main/scripts/install.sh | bash -s -- {flags}"
            );
            PlannedCommand::new("bash", vec!["-c".to_string(), script])
        }
    }
}

/// A full system update delegated to a distribution's own updater --
/// `omarchy-update` on Omarchy (see [`crate::omarchy`]). Never wrapped
/// in `sudo`: like an AUR helper, it elevates itself for the steps
/// that need it, and running the whole thing as root would also run
/// its AUR builds and per-user migrations as root.
///
/// `-y` skips `omarchy-update`'s own "Continue with update?" question:
/// pacpad's confirm modal has already asked it, and answering a second,
/// full-screen gum prompt mid-run was the step people got stuck on.
pub fn plan_distro_update(program: &str) -> PlannedCommand {
    PlannedCommand::new(program, vec!["-y".to_string()])
}

/// Whether this planned command is pacpad's own GitHub `install.sh`
/// self-update (as opposed to an ordinary package operation).
pub fn is_self_update(cmd: &PlannedCommand) -> bool {
    cmd.program == "bash"
        && cmd
            .args
            .iter()
            .any(|a| a.contains("pacpad/main/scripts/install.sh"))
}

/// Whether a planned command is a package transaction the animated
/// overlay should cover. Listing a package's files and opening a URL
/// are not: their output is the point, so they open on the terminal.
pub fn wants_overlay(cmd: &PlannedCommand) -> bool {
    if cmd.program == "xdg-open" || cmd.program == "bash" {
        return false;
    }
    !cmd.args.iter().any(|a| a == "-Ql" || a == "-Qo")
}

/// What the overlay calls a run: "Installing 2 packages",
/// "Updating the system". Read back from the argv `plan` built, so it
/// can never disagree with what actually runs.
pub fn overlay_label(cmd: &PlannedCommand) -> String {
    let args: Vec<&str> = cmd
        .args
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "pacman")
        .collect();
    let flag = args
        .iter()
        .find(|a| a.starts_with('-'))
        .copied()
        .unwrap_or("");
    let targets = args.iter().filter(|a| !a.starts_with('-')).count();
    let n = |verb: &str| match targets {
        1 => format!(
            "{verb} {}",
            args.iter().find(|a| !a.starts_with('-')).unwrap_or(&"")
        ),
        k => format!("{verb} {k} packages"),
    };
    if is_self_update(cmd) {
        return "Upgrading pacpad".to_string();
    }
    let distro_updater = cmd.program.ends_with(crate::omarchy::UPDATE_COMMAND);
    if distro_updater || cmd.args.is_empty() || flag.starts_with("-Syu") || flag == "-Su" {
        return "Updating the system".to_string();
    }
    if cmd.program == "paccache" || cmd.args.iter().any(|a| a == "paccache") {
        return "Cleaning package cache".to_string();
    }
    if flag == "-U" {
        return "Downgrading package".to_string();
    }
    if flag.starts_with("-R") {
        return n("Removing");
    }
    if flag == "-D" {
        return n("Marking");
    }
    if args.contains(&"--needed") {
        return n("Upgrading");
    }
    if flag.starts_with("-S") {
        return n("Installing");
    }
    cmd.display.clone()
}

fn args_with(flag: &str, extra: &[String], packages: &[String]) -> Vec<String> {
    let mut args = vec![flag.to_string()];
    args.extend(extra.iter().cloned());
    args.extend(packages.iter().cloned());
    args
}

fn prefixed_args(
    program: &str,
    flag: &str,
    extra: &[String],
    packages: &[String],
) -> Vec<String> {
    let mut args = vec![program.to_string(), flag.to_string()];
    args.extend(extra.iter().cloned());
    args.extend(packages.iter().cloned());
    args
}

fn prefixed_args_2(
    program: &str,
    flag1: &str,
    flag2: &str,
    extra: &[String],
    packages: &[String],
) -> Vec<String> {
    let mut args = vec![program.to_string(), flag1.to_string(), flag2.to_string()];
    args.extend(extra.iter().cloned());
    args.extend(packages.iter().cloned());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkgs(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn install_via_pacman_without_aur_helper() {
        let action = Action::Install {
            packages: pkgs(&["ripgrep", "fd"]),
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.program, "sudo");
        assert_eq!(cmd.args, vec!["pacman", "-S", "ripgrep", "fd"]);
        assert_eq!(cmd.display, "sudo pacman -S ripgrep fd");
    }

    #[test]
    fn install_delegates_to_aur_helper_without_outer_sudo() {
        let action = Action::Install {
            packages: pkgs(&["ripgrep-all"]),
        };
        let cmd = plan(&action, Some("yay"));
        assert_eq!(cmd.program, "yay");
        assert_eq!(cmd.args, vec!["-S", "ripgrep-all"]);
        assert_eq!(cmd.display, "yay -S ripgrep-all");
    }

    #[test]
    fn remove_recursive_uses_rns() {
        let action = Action::Remove {
            packages: pkgs(&["cowsay"]),
            recursive: true,
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.args, vec!["pacman", "-Rns", "cowsay"]);
    }

    #[test]
    fn remove_plain_uses_r() {
        let action = Action::Remove {
            packages: pkgs(&["cowsay"]),
            recursive: false,
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.args, vec!["pacman", "-R", "cowsay"]);
    }

    #[test]
    fn remove_orphans_is_rns_by_explicit_name_and_never_uses_a_helper() {
        let action = Action::RemoveOrphans {
            packages: pkgs(&["libgit2", "oniguruma"]),
        };
        let cmd = plan(&action, Some("yay"));
        assert_eq!(cmd.program, "sudo");
        assert_eq!(cmd.args, vec!["pacman", "-Rns", "libgit2", "oniguruma"]);
        assert_eq!(cmd.display, "sudo pacman -Rns libgit2 oniguruma");
        assert!(action.is_destructive_removal());
    }

    #[test]
    fn reinstall_is_plain_install_with_same_aur_rule() {
        let action = Action::Reinstall {
            packages: pkgs(&["ripgrep"]),
        };
        assert_eq!(plan(&action, None).args, vec!["pacman", "-S", "ripgrep"]);
        assert_eq!(plan(&action, Some("paru")).args, vec!["-S", "ripgrep"]);
    }

    #[test]
    fn mark_explicit_and_dependency() {
        let mark_explicit = Action::MarkExplicit {
            packages: pkgs(&["htop"]),
        };
        assert_eq!(
            plan(&mark_explicit, None).args,
            vec!["pacman", "-D", "--asexplicit", "htop"]
        );

        let mark_dep = Action::MarkDependency {
            packages: pkgs(&["htop"]),
        };
        assert_eq!(
            plan(&mark_dep, None).args,
            vec!["pacman", "-D", "--asdeps", "htop"]
        );
    }

    #[test]
    fn update_system_prefers_helper_when_available() {
        assert_eq!(
            plan(&Action::UpdateSystem, None).args,
            vec!["pacman", "-Syu"]
        );
        let with_helper = plan(&Action::UpdateSystem, Some("yay"));
        assert_eq!(with_helper.program, "yay");
        assert_eq!(with_helper.args, vec!["-Syu"]);
    }

    #[test]
    fn overlay_labels_read_back_from_the_argv() {
        let label = |a: &Action, h: Option<&str>| overlay_label(&plan(a, h));
        assert_eq!(
            label(
                &Action::Install {
                    packages: pkgs(&["fd", "ripgrep"])
                },
                None
            ),
            "Installing 2 packages"
        );
        assert_eq!(
            label(
                &Action::Install {
                    packages: pkgs(&["fd"])
                },
                Some("yay")
            ),
            "Installing fd"
        );
        assert_eq!(
            label(
                &Action::Remove {
                    packages: pkgs(&["cowsay"]),
                    recursive: true
                },
                None
            ),
            "Removing cowsay"
        );
        assert_eq!(label(&Action::UpdateSystem, None), "Updating the system");
        assert_eq!(
            label(&Action::UpdateSystem, Some("yay")),
            "Updating the system"
        );
        assert_eq!(
            overlay_label(&plan_distro_update("omarchy-update")),
            "Updating the system"
        );
        assert_eq!(
            label(
                &Action::Upgrade {
                    packages: pkgs(&["a", "b", "c"])
                },
                None
            ),
            "Upgrading 3 packages"
        );
        assert_eq!(
            label(
                &Action::MarkExplicit {
                    packages: pkgs(&["fd"])
                },
                None
            ),
            "Marking fd"
        );
    }

    #[test]
    fn listing_files_and_opening_urls_skip_the_overlay() {
        assert!(!wants_overlay(&plan(
            &Action::ListFiles {
                package: "fd".into()
            },
            None
        )));
        assert!(!wants_overlay(&plan(
            &Action::OpenUrl {
                url: "https://x".into()
            },
            None
        )));
        assert!(wants_overlay(&plan(
            &Action::Install {
                packages: pkgs(&["fd"])
            },
            None
        )));
        assert!(wants_overlay(&plan(&Action::UpdateSystem, Some("yay"))));
    }

    #[test]
    fn distro_update_runs_the_updater_without_sudo_or_its_own_question() {
        let cmd = plan_distro_update("omarchy-update");
        assert_eq!(cmd.program, "omarchy-update");
        assert_eq!(cmd.args, vec!["-y"]);
        assert_eq!(cmd.display, "omarchy-update -y");
    }

    #[test]
    fn upgrade_selected_is_needed_install_through_pacman_only() {
        let action = Action::Upgrade {
            packages: pkgs(&["ripgrep", "zoxide"]),
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.program, "sudo");
        assert_eq!(
            cmd.args,
            vec!["pacman", "-S", "--needed", "ripgrep", "zoxide"]
        );
        assert_eq!(cmd.display, "sudo pacman -S --needed ripgrep zoxide");
        // Even with a helper detected: these are repo packages.
        assert_eq!(plan(&action, Some("yay")).program, "sudo");
        assert!(!action.is_destructive_removal());
    }

    #[test]
    fn aur_upgrade_uses_the_helper_with_needed() {
        let action = Action::AurUpgrade {
            packages: pkgs(&["yay-bin"]),
        };
        let cmd = plan(&action, Some("yay"));
        assert_eq!(cmd.program, "yay");
        assert_eq!(cmd.args, vec!["-S", "--needed", "yay-bin"]);
        assert_eq!(overlay_label(&cmd), "Upgrading yay-bin");
        assert!(!action.is_destructive_removal());
    }

    #[test]
    fn list_files_and_open_url_need_no_privilege() {
        let files = plan(
            &Action::ListFiles {
                package: "ripgrep".to_string(),
            },
            None,
        );
        assert_eq!(files.program, "pacman");
        assert_eq!(files.args, vec!["-Ql", "ripgrep"]);

        let open = plan(
            &Action::OpenUrl {
                url: "https://example.com".to_string(),
            },
            None,
        );
        assert_eq!(open.program, "xdg-open");
        assert_eq!(open.args, vec!["https://example.com"]);
    }

    #[test]
    fn packages_accessor_is_empty_for_whole_system_actions() {
        assert!(Action::UpdateSystem.packages().is_empty());
        assert!(Action::OpenUrl {
            url: "x".to_string()
        }
        .packages()
        .is_empty());
        assert_eq!(
            Action::Remove {
                packages: pkgs(&["a", "b"]),
                recursive: true
            }
            .packages(),
            &["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn only_remove_is_flagged_destructive() {
        assert!(Action::Remove {
            packages: pkgs(&["x"]),
            recursive: true
        }
        .is_destructive_removal());
        assert!(!Action::Install {
            packages: pkgs(&["x"])
        }
        .is_destructive_removal());
        assert!(!Action::UpdateSystem.is_destructive_removal());
    }

    #[test]
    fn self_update_plans_install_script_for_each_mode() {
        let bin = plan(
            &Action::SelfUpdate {
                version: "0.3.0".into(),
                mode: SelfUpdateMode::Bin,
            },
            None,
        );
        assert_eq!(bin.program, "bash");
        assert!(bin.display.contains("--version v0.3.0"));
        assert!(!wants_overlay(&bin));
        assert_eq!(overlay_label(&bin), "Upgrading pacpad");
        assert!(is_self_update(&bin));
        assert!(!is_self_update(&plan(
            &Action::Install {
                packages: pkgs(&["ripgrep"])
            },
            None
        )));

        let src = plan(
            &Action::SelfUpdate {
                version: "0.3.0".into(),
                mode: SelfUpdateMode::Source,
            },
            None,
        );
        assert!(src.display.contains("--source --version v0.3.0"));

        let git = plan(
            &Action::SelfUpdate {
                version: "0.3.0".into(),
                mode: SelfUpdateMode::Git,
            },
            None,
        );
        assert!(git.display.contains(" --git"));
    }

    #[test]
    fn downgrade_plans_pacman_u_with_sudo() {
        let action = Action::Downgrade {
            archive: "/var/cache/pacman/pkg/ripgrep-14.0.0-1-x86_64.pkg.tar.zst".into(),
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.program, "sudo");
        assert_eq!(
            cmd.args,
            vec![
                "pacman",
                "-U",
                "/var/cache/pacman/pkg/ripgrep-14.0.0-1-x86_64.pkg.tar.zst"
            ]
        );
        assert!(action.packages().is_empty());
        assert!(!action.is_destructive_removal());
        assert!(wants_overlay(&cmd));
        assert_eq!(overlay_label(&cmd), "Downgrading package");
    }

    #[test]
    fn clean_cache_plans_paccache_rk() {
        let action = Action::CleanCache { keep: 2 };
        let cmd = plan(&action, None);
        assert_eq!(cmd.program, "sudo");
        assert_eq!(cmd.args, vec!["paccache", "-rk", "2"]);
        assert_eq!(cmd.display, "sudo paccache -rk 2");
        assert!(action.packages().is_empty());
        assert!(!action.is_destructive_removal());
        assert!(wants_overlay(&cmd));
        assert_eq!(overlay_label(&cmd), "Cleaning package cache");
    }

    #[test]
    fn owns_runs_without_sudo_and_skips_overlay() {
        let action = Action::Owns {
            path: "/usr/bin/rg".into(),
        };
        let cmd = plan(&action, None);
        assert_eq!(cmd.program, "pacman");
        assert_eq!(cmd.args, vec!["-Qo", "/usr/bin/rg"]);
        assert_eq!(cmd.display, "pacman -Qo /usr/bin/rg");
        assert!(action.packages().is_empty());
        assert!(!action.is_destructive_removal());
        assert!(!wants_overlay(&cmd));
    }

    #[test]
    fn plan_with_opts_applies_privilege_and_extra_args() {
        let pac_args = pkgs(&["--noconfirm", "--color=always"]);
        let aur_args = pkgs(&["--nodiff"]);

        let install_cmd = plan_with_opts(
            &Action::Install {
                packages: pkgs(&["ripgrep"]),
            },
            None,
            "doas",
            &pac_args,
            &aur_args,
        );
        assert_eq!(install_cmd.program, "doas");
        assert_eq!(
            install_cmd.args,
            vec!["pacman", "-S", "--noconfirm", "--color=always", "ripgrep"]
        );

        let aur_cmd = plan_with_opts(
            &Action::UpdateSystem,
            Some("paru"),
            "doas",
            &pac_args,
            &aur_args,
        );
        assert_eq!(aur_cmd.program, "paru");
        assert_eq!(aur_cmd.args, vec!["-Syu", "--nodiff"]);

        let cache_cmd =
            plan_with_opts(&Action::CleanCache { keep: 3 }, None, "doas", &pac_args, &aur_args);
        assert_eq!(cache_cmd.program, "doas");
        assert_eq!(cache_cmd.args, vec!["paccache", "-rk", "3"]);

        let owns_cmd = plan_with_opts(
            &Action::Owns {
                path: "/usr/bin/rg".into(),
            },
            None,
            "doas",
            &pac_args,
            &aur_args,
        );
        assert_eq!(owns_cmd.program, "pacman");
        assert_eq!(owns_cmd.args, vec!["-Qo", "/usr/bin/rg"]);
    }
}
