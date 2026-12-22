//! Pure state transitions. `apply` never performs I/O -- it builds a
//! [`crate::txn::PlannedCommand`] via `txn::plan`/`txn::guard` (both
//! pure) and stores it in `state.modal` or `state.execute`, but never
//! spawns anything itself. Only the main loop (`cli::run_tui`), which
//! drains `state.execute` after each `apply`, is allowed to actually
//! run a command -- that's the one place doing I/O in this whole
//! chain.

use super::state::{
    AppForm, AppState, AppsAction, Modal, SortKey, Tab, TextField, TuiForm, UpdateCheckStatus,
    WebappForm,
};
use crate::launcher::entry::Kind as LauncherKind;
use crate::launcher::entry::Source as LauncherSource;
use crate::txn;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Quit,
    /// Ends the startup splash early -- bound to *any* key press while
    /// it's active (see `map_key`), since it's a treat, not a gate.
    DismissSplash,
    /// Opens/closes the `?`-equivalent keybinding cheat sheet (bound
    /// to F1; see `map_key` for why not `?` itself).
    ToggleHelp,
    NextTab,
    PrevTab,
    GoToTab(Tab),
    MoveUp,
    MoveDown,
    ToggleSelectCurrent,
    CycleFilterNext,
    CycleFilterPrev,
    CycleSort,
    SearchInsertChar(char),
    SearchBackspace,
    SearchClear,

    /// Opens a confirm modal for the current selection/target; never
    /// executes anything itself.
    RequestInstall,
    RequestRemove,
    RequestReinstall,
    RequestMarkExplicit,
    RequestMarkDependency,
    RequestUpdateSystem,
    /// Installed tab: remove every orphan in one `pacman -Rns`, via
    /// the confirm modal (and the protected-package guard).
    RequestRemoveOrphans,
    /// Updates tab: upgrade the checked packages (or the current row)
    /// via `pacman -S --needed`, through the confirm modal.
    RequestUpgradeSelected,
    /// Updates tab: re-run the background repo sync check.
    RefreshUpdates,
    /// Updates tab: upgrade pacpad itself to the latest GitHub release.
    RequestSelfUpdate,
    /// Updates tab: prune pacman's package cache via `paccache -rk`.
    RequestCleanCache,
    /// Global: open the latest Arch News headline in a browser.
    RequestOpenNews,
    /// System tab: switch between Doctor/Cache/Pacnew/Bundles/Tools.
    SystemNextSection,
    SystemPrevSection,
    /// System tab: activate the selected row (downgrade/bundle/tool).
    SystemActivate,
    /// These two skip the confirm modal (non-destructive) and go
    /// straight to `state.execute`.
    RequestListFiles,
    RequestOpenUrl,

    /// Only meaningful while `state.modal` is `Some`.
    ModalToggleRecursive,
    ModalTypeChar(char),
    ModalBackspace,
    ModalConfirm,
    ModalCancel,

    // -- Apps tab --------------------------------------------------
    RequestAddWebapp,
    RequestAddTui,
    /// Opens a form pre-filled from the currently selected entry.
    RequestEditApp,
    /// Removes the currently selected entry directly -- no confirm
    /// modal, unlike package removal: a launcher is a small, trivially
    /// recreated file with no `sudo`/system-state stakes, and the
    /// ownership-marker invariant (`launcher::entry::remove`) is
    /// already the real safety net against deleting the wrong thing.
    RequestRemoveApp,
    /// Spawns the selected entry's own `Exec=` line, detached --
    /// never gated by `--dry-run` (see `AppsAction::Launch`).
    LaunchApp,

    /// Only meaningful while `state.apps.form` is `Some`.
    FormFocusNext,
    FormFocusPrev,
    FormInsertChar(char),
    FormBackspace,
    FormDelete,
    FormLeft,
    FormRight,
    FormHome,
    FormEnd,
    FormSubmit,
    FormCancel,
}

pub fn apply(state: &mut AppState, action: Action) {
    match action {
        Action::Quit => state.should_quit = true,

        Action::DismissSplash => state.splash_until_tick = 0,
        Action::ToggleHelp => state.help_open = !state.help_open,

        Action::NextTab => state.tab = state.tab.next(),
        Action::PrevTab => state.tab = state.tab.prev(),
        Action::GoToTab(tab) => state.tab = tab,

        Action::MoveUp => move_selection(state, -1),
        Action::MoveDown => move_selection(state, 1),

        Action::ToggleSelectCurrent => toggle_select_current(state),

        Action::CycleFilterNext => {
            state.installed.filter = state.installed.filter.next();
            state.recompute_installed();
        }
        Action::CycleFilterPrev => {
            state.installed.filter = state.installed.filter.prev();
            state.recompute_installed();
        }

        Action::CycleSort => cycle_sort(state),

        Action::SearchInsertChar(c) => {
            state.search.query.push(c);
            state.recompute_search();
        }
        Action::SearchBackspace => {
            state.search.query.pop();
            state.recompute_search();
        }
        Action::SearchClear => {
            state.search.query.clear();
            state.recompute_search();
        }

        Action::RequestInstall => {
            open_modal(state, |targets| txn::Action::Install { packages: targets })
        }
        Action::RequestRemove => open_modal(state, |targets| txn::Action::Remove {
            packages: targets,
            recursive: true,
        }),
        Action::RequestReinstall => open_modal(state, |targets| txn::Action::Reinstall {
            packages: targets,
        }),
        Action::RequestMarkExplicit => open_modal(state, |targets| txn::Action::MarkExplicit {
            packages: targets,
        }),
        Action::RequestMarkDependency => open_modal(state, |targets| txn::Action::MarkDependency {
            packages: targets,
        }),
        Action::RequestUpdateSystem => open_modal(state, |_| txn::Action::UpdateSystem),
        Action::RequestRemoveOrphans => request_remove_orphans(state),
        Action::RequestUpgradeSelected => request_upgrade_selected(state),
        Action::RefreshUpdates => {
            if state.updates.status != UpdateCheckStatus::Checking {
                state.updates.status = UpdateCheckStatus::Checking;
                state.updates_refresh = true;
            }
        }
        Action::RequestSelfUpdate => request_self_update(state),
        Action::RequestCleanCache => {
            open_modal_for(
                state,
                txn::Action::CleanCache {
                    keep: state.updates.cache_keep,
                },
            );
        }
        Action::RequestOpenNews => {
            if let Some(item) = state.updates.news.first() {
                let action = txn::Action::OpenUrl {
                    url: item.link.clone(),
                };
                state.execute = Some(txn::plan_command(&action, None));
            }
        }
        Action::SystemNextSection => {
            state.system.section = state.system.section.next();
            state.system.selected = 0;
        }
        Action::SystemPrevSection => {
            state.system.section = state.system.section.prev();
            state.system.selected = 0;
        }
        Action::SystemActivate => system_activate(state),

        Action::RequestListFiles => {
            if let Some(entry) = state.current_entry() {
                let action = txn::Action::ListFiles {
                    package: entry.name.clone(),
                };
                state.execute = Some(txn::plan_command(&action, None));
            }
        }
        Action::RequestOpenUrl => {
            if let Some(url) = state.current_entry().and_then(entry_url) {
                let action = txn::Action::OpenUrl { url };
                state.execute = Some(txn::plan_command(&action, None));
            }
        }

        Action::ModalToggleRecursive => toggle_recursive(state),
        Action::ModalTypeChar(c) => {
            if let Some(modal) = &mut state.modal {
                if modal.is_guarded() {
                    modal.typed.push(c);
                }
            }
        }
        Action::ModalBackspace => {
            if let Some(modal) = &mut state.modal {
                modal.typed.pop();
            }
        }
        Action::ModalConfirm => confirm_modal(state),
        Action::ModalCancel => state.modal = None,

        Action::RequestAddWebapp => state.apps.form = Some(AppForm::Webapp(WebappForm::empty())),
        Action::RequestAddTui => state.apps.form = Some(AppForm::Tui(TuiForm::empty())),
        Action::RequestEditApp => {
            if let Some(entry) = state.apps.selected_entry() {
                if entry.source == LauncherSource::Omarchy {
                    let message = format!(
                        "{} is Omarchy's launcher: remove it with d and add your own with a or t",
                        entry.name
                    );
                    state.set_last_result(message);
                    return;
                }
                state.apps.form = Some(match entry.kind {
                    LauncherKind::Webapp => AppForm::Webapp(WebappForm::from_entry(entry)),
                    LauncherKind::Tui => AppForm::Tui(TuiForm::from_entry(entry)),
                });
            }
        }
        Action::RequestRemoveApp => {
            if let Some(entry) = state.apps.selected_entry() {
                state.apps_action = Some(match entry.kind {
                    _ if entry.source == LauncherSource::Omarchy => {
                        AppsAction::RemoveOmarchy(entry.kind, entry.path.clone())
                    }
                    LauncherKind::Webapp => AppsAction::RemoveWebapp(entry.path.clone()),
                    LauncherKind::Tui => AppsAction::RemoveTui(entry.path.clone()),
                });
            }
        }
        Action::LaunchApp => {
            if let Some(entry) = state.apps.selected_entry() {
                state.apps_action = Some(AppsAction::Launch(entry.exec.clone()));
            }
        }

        Action::FormFocusNext => form_move_focus(state, true),
        Action::FormFocusPrev => form_move_focus(state, false),
        Action::FormInsertChar(c) => {
            if let Some(field) = focused_field(state) {
                field.insert(c);
            }
        }
        Action::FormBackspace => {
            if let Some(field) = focused_field(state) {
                field.backspace();
            }
        }
        Action::FormDelete => {
            if let Some(field) = focused_field(state) {
                field.delete();
            }
        }
        Action::FormLeft => form_left_right(state, false),
        Action::FormRight => form_left_right(state, true),
        Action::FormHome => {
            if let Some(field) = focused_field(state) {
                field.home();
            }
        }
        Action::FormEnd => {
            if let Some(field) = focused_field(state) {
                field.end();
            }
        }
        Action::FormSubmit => form_submit(state),
        Action::FormCancel => state.apps.form = None,
    }
}

fn form_move_focus(state: &mut AppState, forward: bool) {
    let Some(form) = &mut state.apps.form else {
        return;
    };
    match form {
        AppForm::Webapp(f) => {
            f.focus = if forward {
                f.focus.next()
            } else {
                f.focus.prev()
            }
        }
        AppForm::Tui(f) => {
            f.focus = if forward {
                f.focus.next()
            } else {
                f.focus.prev()
            }
        }
    }
}

/// The `TextField` the form's current focus points at, or `None` when
/// focus is on a non-text control (the TUI form's window-style toggle)
/// -- every plain text-editing action routes through this one
/// accessor rather than re-matching focus in each action arm.
fn focused_field(state: &mut AppState) -> Option<&mut TextField> {
    match state.apps.form.as_mut()? {
        AppForm::Webapp(f) => Some(match f.focus {
            crate::app::state::WebappField::Name => &mut f.name,
            crate::app::state::WebappField::Url => &mut f.url,
            crate::app::state::WebappField::Icon => &mut f.icon,
        }),
        AppForm::Tui(f) => match f.focus {
            super::state::TuiField::Name => Some(&mut f.name),
            super::state::TuiField::Command => Some(&mut f.command),
            super::state::TuiField::Style => None,
            super::state::TuiField::Icon => Some(&mut f.icon),
        },
    }
}

/// Left/Right move the cursor within a focused text field, except on
/// the TUI form's window-style control, where they toggle Float/Tile
/// instead -- there's nothing else Left/Right could mean for a
/// two-state, non-textual field.
fn form_left_right(state: &mut AppState, right: bool) {
    if let Some(AppForm::Tui(f)) = &mut state.apps.form {
        if f.focus == super::state::TuiField::Style {
            f.style = match f.style {
                crate::launcher::terminal::WindowStyle::Float => {
                    crate::launcher::terminal::WindowStyle::Tile
                }
                crate::launcher::terminal::WindowStyle::Tile => {
                    crate::launcher::terminal::WindowStyle::Float
                }
            };
            return;
        }
    }
    if let Some(field) = focused_field(state) {
        if right {
            field.right();
        } else {
            field.left();
        }
    }
}

fn form_submit(state: &mut AppState) {
    let Some(form) = state.apps.form.take() else {
        return;
    };
    match form {
        AppForm::Webapp(f) => match f.to_new_webapp() {
            Ok(new) => {
                state.apps_action = Some(match &f.editing {
                    Some(path) => AppsAction::UpdateWebapp(path.clone(), new),
                    None => AppsAction::CreateWebapp(new),
                });
            }
            Err(msg) => {
                let mut f = f;
                f.error = Some(msg.to_string());
                state.apps.form = Some(AppForm::Webapp(f));
            }
        },
        AppForm::Tui(f) => match f.to_new_tuiapp() {
            Ok(new) => {
                state.apps_action = Some(match &f.editing {
                    Some(path) => AppsAction::UpdateTui(path.clone(), new),
                    None => AppsAction::CreateTui(new),
                });
            }
            Err(msg) => {
                let mut f = f;
                f.error = Some(msg.to_string());
                state.apps.form = Some(AppForm::Tui(f));
            }
        },
    }
}

fn entry_url(entry: &crate::alpm::index::PackageEntry) -> Option<String> {
    entry
        .local
        .as_ref()
        .and_then(|l| l.url.clone())
        .or_else(|| entry.sync.as_ref().and_then(|s| s.url.clone()))
}

/// Builds the target-dependent `txn::Action` (via `build`, given the
/// current selection), works out whether it needs an AUR helper and
/// whether any target is guard-protected, and opens the confirm modal
/// -- or does nothing if there's genuinely nothing to act on.
fn open_modal(state: &mut AppState, build: impl FnOnce(Vec<String>) -> txn::Action) {
    let targets = state.action_targets();
    let action = build(targets);
    open_modal_for(state, action);
}

/// Upgrades whichever update rows are targeted: repo-only selections
/// stay on `pacman`, while any selection containing an AUR update goes
/// through the AUR helper path.
fn request_upgrade_selected(state: &mut AppState) {
    let targets = state.action_targets();
    let has_aur_update = targets
        .iter()
        .any(|name| state.updates.aur_updates.iter().any(|u| &u.name == name));
    let action = if has_aur_update {
        txn::Action::AurUpgrade { packages: targets }
    } else {
        txn::Action::Upgrade { packages: targets }
    };
    open_modal_for(state, action);
}

/// Every orphan on the system, regardless of filter or selection --
/// refused with a banner rather than an empty modal when there are
/// none.
fn request_remove_orphans(state: &mut AppState) {
    let packages: Vec<String> = state
        .entries
        .iter()
        .filter(|e| e.is_orphan(&state.required_names))
        .map(|e| e.name.clone())
        .collect();
    if packages.is_empty() {
        state.set_last_result("no orphans to remove".to_string());
        return;
    }
    open_modal_for(state, txn::Action::RemoveOrphans { packages });
}

fn request_self_update(state: &mut AppState) {
    let Some(version) = state.updates.self_update.clone() else {
        state.set_last_result("pacpad is already up to date".to_string());
        return;
    };
    let installed = |name: &str| {
        state
            .entries
            .iter()
            .any(|e| e.name == name && e.is_installed())
    };
    let mode = if installed("pacpad-bin") {
        txn::SelfUpdateMode::Bin
    } else if installed("pacpad") {
        txn::SelfUpdateMode::Source
    } else if installed("pacpad-git") {
        txn::SelfUpdateMode::Git
    } else {
        txn::SelfUpdateMode::Local
    };
    open_modal_for(state, txn::Action::SelfUpdate { version, mode });
}

fn open_modal_for(state: &mut AppState, action: txn::Action) {
    if action.packages().is_empty()
        && !matches!(
            action,
            txn::Action::UpdateSystem
                | txn::Action::SelfUpdate { .. }
                | txn::Action::CleanCache { .. }
                | txn::Action::Downgrade { .. }
                | txn::Action::Owns { .. }
        )
    {
        return;
    }

    let target_entries = state.resolve(action.packages());

    // A target in no repo -- installed-but-foreign, or an AUR search
    // hit that isn't in the index at all -- can only come from a
    // helper. Repo-only upgrades use `sudo pacman`; only selections
    // marked as AurUpgrade require the helper.
    let needs_aur = match action {
        txn::Action::Install { .. } | txn::Action::Reinstall { .. } => {
            target_entries.len() < action.packages().len()
                || target_entries.iter().any(|e| e.repo().is_none())
        }
        txn::Action::AurUpgrade { .. } => true,
        _ => false,
    };
    if needs_aur && state.aur_helper.is_none() {
        state.set_last_result(
            "error: AUR packages need an AUR helper (install yay or paru)".to_string(),
        );
        return;
    }
    let use_helper = match &action {
        txn::Action::UpdateSystem => state.aur_helper.as_deref(),
        _ if needs_aur => state.aur_helper.as_deref(),
        _ => None,
    };

    let command = match (&action, &state.distro_update) {
        (txn::Action::UpdateSystem, Some(updater)) => txn::plan_distro_update(updater),
        _ => txn::plan_command(&action, use_helper),
    };
    let guard_reasons = if action.is_destructive_removal() {
        txn::protected_among(target_entries.iter().copied(), state.omarchy)
            .into_iter()
            .map(|(name, reason)| (name.to_string(), reason))
            .collect()
    } else {
        Vec::new()
    };

    state.modal = Some(Modal {
        action,
        command,
        guard_reasons,
        typed: String::new(),
    });
}

fn toggle_recursive(state: &mut AppState) {
    let Some(modal) = &mut state.modal else {
        return;
    };
    if let txn::Action::Remove { recursive, .. } = &mut modal.action {
        *recursive = !*recursive;
        modal.command = txn::plan_command(&modal.action, None);
    }
}

fn confirm_modal(state: &mut AppState) {
    let Some(modal) = &state.modal else { return };
    if modal.can_confirm() {
        state.execute = Some(modal.command.clone());
        state.modal = None;
    }
}

fn move_selection(state: &mut AppState, delta: i32) {
    match state.tab {
        Tab::Installed => {
            let len = state.installed.visible.len();
            state.installed.selected = clamp_move(state.installed.selected, delta, len);
        }
        Tab::Search => {
            let len = state.search_len();
            state.search.selected = clamp_move(state.search.selected, delta, len);
        }
        Tab::Apps => {
            let len = state.apps.len();
            state.apps.selected = clamp_move(state.apps.selected, delta, len);
        }
        Tab::Updates => {
            let len = state.updates_len();
            state.updates.selected = clamp_move(state.updates.selected, delta, len);
        }
        Tab::System => {
            let len = state.system.len();
            state.system.selected = clamp_move(state.system.selected, delta, len);
        }
    }
}

fn system_activate(state: &mut AppState) {
    use super::state::{SystemAction, SystemSection};
    match state.system.section {
        SystemSection::Cache => {
            if let Some(pkg) = state.system.cached_packages.get(state.system.selected) {
                let archive = pkg.path.display().to_string();
                open_modal_for(state, txn::Action::Downgrade { archive });
            }
        }
        SystemSection::Bundles => {
            if let Some(bundle) = crate::bundles::all().get(state.system.selected) {
                let packages: Vec<String> = bundle
                    .packages
                    .iter()
                    .filter(|p| state.entries.iter().any(|e| e.name == **p && e.sync.is_some()))
                    .map(|p| (*p).to_string())
                    .collect();
                if packages.is_empty() {
                    state.set_last_result(format!("no packages from '{}' in sync repos", bundle.name));
                } else {
                    open_modal_for(state, txn::Action::Upgrade { packages });
                }
            }
        }
        SystemSection::Tools => match state.system.selected {
            0 => state.system.pending_action = Some(SystemAction::ExportManifest),
            1 => state.system.pending_action = Some(SystemAction::InitConfig),
            2 => open_modal_for(
                state,
                txn::Action::CleanCache {
                    keep: state.updates.cache_keep,
                },
            ),
            _ => {}
        },
        SystemSection::Doctor => {
            state.system.pending_action = Some(SystemAction::RefreshChecks);
        }
        SystemSection::Pacnew => {
            if let Some(f) = state.system.pacnew_files.get(state.system.selected) {
                state.execute = Some(txn::PlannedCommand {
                    program: "diff".to_string(),
                    args: vec![
                        "-u".to_string(),
                        f.original.display().to_string(),
                        f.path.display().to_string(),
                    ],
                    display: format!("diff -u {} {}", f.original.display(), f.path.display()),
                });
            } else {
                state.set_last_result("no .pacnew/.pacsave files to diff".to_string());
            }
        }
    }
}

fn clamp_move(current: usize, delta: i32, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let next = current as i32 + delta;
    next.clamp(0, len as i32 - 1) as usize
}

fn toggle_select_current(state: &mut AppState) {
    let name = match (state.current_entry(), state.tab) {
        (Some(entry), _) => entry.name.clone(),
        (None, Tab::Search) => match state.current_aur() {
            Some(p) => p.name.clone(),
            None => return,
        },
        (None, _) => return,
    };
    let set = match state.tab {
        Tab::Installed => &mut state.installed.checked,
        Tab::Search => &mut state.search.checked,
        Tab::Updates => &mut state.updates.checked,
        Tab::Apps | Tab::System => return,
    };
    if !set.remove(&name) {
        set.insert(name);
    }
}

/// Cycles through (Name asc, Name desc, Size asc, Size desc,
/// InstallDate asc, InstallDate desc) as one ordered sequence, so a
/// single key steps through every combination without needing a
/// second "toggle direction" binding.
fn cycle_sort(state: &mut AppState) {
    let (sort, desc) = match (state.installed.sort, state.installed.sort_desc) {
        (SortKey::Name, false) => (SortKey::Name, true),
        (SortKey::Name, true) => (SortKey::Size, false),
        (SortKey::Size, false) => (SortKey::Size, true),
        (SortKey::Size, true) => (SortKey::InstallDate, false),
        (SortKey::InstallDate, false) => (SortKey::InstallDate, true),
        (SortKey::InstallDate, true) => (SortKey::Name, false),
    };
    state.installed.sort = sort;
    state.installed.sort_desc = desc;
    state.recompute_installed();
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::alpm::index::PackageIndex;
    use crate::alpm::local::read_local_db;
    use crate::alpm::sync::read_sync_db;
    use crate::app::state::InstalledFilter;
    use std::path::Path;

    fn state() -> AppState {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let locals = read_local_db(&root.join("local")).unwrap();
        let syncs = read_sync_db(&root.join("sync/extra.db"), "extra").unwrap();
        let mut s = AppState::new(PackageIndex::build(locals, syncs), None);
        s.tab = Tab::Installed;
        s
    }

    #[test]
    fn quit_sets_flag() {
        let mut s = state();
        apply(&mut s, Action::Quit);
        assert!(s.should_quit);
    }

    #[test]
    fn move_down_and_up_on_installed_tab() {
        let mut s = state(); // eza, htop, ripgrep
        assert_eq!(s.installed.selected, 0);
        apply(&mut s, Action::MoveDown);
        assert_eq!(s.installed.selected, 1);
        apply(&mut s, Action::MoveDown);
        apply(&mut s, Action::MoveDown); // clamp at last index (2)
        assert_eq!(s.installed.selected, 2);
        apply(&mut s, Action::MoveUp);
        assert_eq!(s.installed.selected, 1);
    }

    #[test]
    fn move_does_not_panic_on_empty_list() {
        let mut s = state();
        s.installed.filter = InstalledFilter::Foreign;
        s.recompute_installed(); // 1 item (htop)
        apply(&mut s, Action::MoveDown);
        apply(&mut s, Action::MoveDown);
        assert_eq!(s.installed.selected, 0);
    }

    #[test]
    fn toggle_select_current_adds_and_removes_by_name() {
        let mut s = state();
        let name = s.current_entry().unwrap().name.clone();
        apply(&mut s, Action::ToggleSelectCurrent);
        assert!(s.installed.checked.contains(&name));
        apply(&mut s, Action::ToggleSelectCurrent);
        assert!(!s.installed.checked.contains(&name));
    }

    #[test]
    fn filter_cycling_recomputes_visible() {
        let mut s = state();
        assert_eq!(s.installed.visible.len(), 3);
        apply(&mut s, Action::CycleFilterNext); // -> Explicit
        assert_eq!(s.installed.filter, InstalledFilter::Explicit);
        assert_eq!(s.installed.visible.len(), 2); // ripgrep, eza
    }

    #[test]
    fn sort_cycle_covers_all_six_states_and_wraps() {
        let mut s = state();
        let mut seen = vec![(s.installed.sort, s.installed.sort_desc)];
        for _ in 0..6 {
            apply(&mut s, Action::CycleSort);
            seen.push((s.installed.sort, s.installed.sort_desc));
        }
        // After 6 cycles we're back to the start.
        assert_eq!(seen[0], seen[6]);
        // All 6 intermediate states are distinct.
        let unique: std::collections::HashSet<_> = seen[..6].iter().collect();
        assert_eq!(unique.len(), 6);
    }

    #[test]
    fn search_typing_and_backspace() {
        let mut s = state();
        s.tab = Tab::Search;
        apply(&mut s, Action::SearchInsertChar('f'));
        apply(&mut s, Action::SearchInsertChar('d'));
        assert_eq!(s.search.query, "fd");
        assert_eq!(s.search.results.len(), 1);
        apply(&mut s, Action::SearchBackspace);
        assert_eq!(s.search.query, "f");
        apply(&mut s, Action::SearchClear);
        assert_eq!(s.search.query, "");
        assert_eq!(s.search.results.len(), 4); // everything, unranked
    }

    #[test]
    fn clean_cache_and_downgrade_open_confirm_modal() {
        let mut s = state();
        s.tab = Tab::Updates;
        apply(&mut s, Action::RequestCleanCache);
        let modal = s.modal.as_ref().expect("CleanCache must open modal");
        assert!(matches!(modal.action, txn::Action::CleanCache { .. }));
        assert_eq!(modal.command.program, "sudo");
        assert!(modal.command.display.contains("paccache"));

        s.modal = None;
        s.tab = Tab::System;
        s.system.section = super::super::state::SystemSection::Cache;
        s.system.cached_packages.push(crate::alpm::cache::CachedPackage {
            path: std::path::PathBuf::from("/var/cache/pacman/pkg/fd-10.0.0-1-x86_64.pkg.tar.zst"),
            name: "fd".to_string(),
            version: "10.0.0-1".to_string(),
            arch: "x86_64".to_string(),
            size: 1024,
        });
        apply(&mut s, Action::SystemActivate);
        let modal = s.modal.as_ref().expect("Downgrade must open modal");
        assert!(matches!(modal.action, txn::Action::Downgrade { .. }));
        assert!(modal.command.display.contains("pacman -U"));
    }

    #[test]
    fn system_tools_activate_all_three_rows() {
        use super::super::state::{SystemAction, SystemSection};
        let mut s = state();
        s.tab = Tab::System;
        s.system.section = SystemSection::Tools;

        s.system.selected = 0;
        apply(&mut s, Action::SystemActivate);
        assert_eq!(s.system.pending_action, Some(SystemAction::ExportManifest));

        s.system.pending_action = None;
        s.system.selected = 1;
        apply(&mut s, Action::SystemActivate);
        assert_eq!(s.system.pending_action, Some(SystemAction::InitConfig));

        s.system.selected = 2;
        apply(&mut s, Action::SystemActivate);
        assert!(matches!(
            s.modal.as_ref().map(|m| &m.action),
            Some(txn::Action::CleanCache { .. })
        ));
    }

    #[test]
    fn goto_tab_and_next_prev() {
        let mut s = state();
        apply(&mut s, Action::GoToTab(Tab::System));
        assert_eq!(s.tab, Tab::System);
        apply(&mut s, Action::NextTab);
        assert_eq!(s.tab, Tab::Installed);
        apply(&mut s, Action::PrevTab);
        assert_eq!(s.tab, Tab::System);
    }

    // -- Phase 3: request/confirm/execute --------------------------

    fn select_by_name(s: &mut AppState, name: &str) {
        let idx = s
            .installed
            .visible
            .iter()
            .position(|&i| s.entries[i].name == name)
            .unwrap();
        s.installed.selected = idx;
    }

    #[test]
    fn request_remove_opens_an_unguarded_modal_for_an_ordinary_package() {
        let mut s = state();
        s.tab = Tab::Installed;
        select_by_name(&mut s, "ripgrep");
        apply(&mut s, Action::RequestRemove);

        let modal = s.modal.as_ref().expect("modal should be open");
        assert!(!modal.is_guarded());
        assert!(modal.can_confirm());
        assert_eq!(modal.command.display, "sudo pacman -Rns ripgrep");
    }

    #[test]
    fn request_remove_on_an_unprotected_package_stays_unguarded() {
        // htop isn't one of `txn::guard`'s protected names -- see
        // `remove_on_a_protected_name_is_guarded_...` below for the
        // integration point that actually exercises a protected one,
        // via a hand-built entry rather than extending the shared
        // fixtures (which several other tests assert exact counts
        // against).
        let mut s = state();
        s.tab = Tab::Installed;
        select_by_name(&mut s, "htop");
        apply(&mut s, Action::RequestRemove);
        let modal = s.modal.as_ref().unwrap();
        assert!(!modal.is_guarded());
    }

    fn protected_entry(name: &str) -> crate::alpm::index::PackageEntry {
        use crate::alpm::local::{InstallReason, LocalPackage};
        crate::alpm::index::PackageEntry {
            name: name.to_string(),
            local: Some(LocalPackage {
                name: name.to_string(),
                version: "1.0-1".to_string(),
                base: None,
                description: String::new(),
                url: None,
                arch: None,
                license: vec![],
                packager: None,
                build_date: None,
                install_date: None,
                installed_size: 0,
                reason: InstallReason::Explicit,
                depends: vec![],
                optdepends: vec![],
                provides: vec![],
                conflicts: vec![],
                replaces: vec![],
                groups: vec![],
            }),
            sync: None,
        }
    }

    #[test]
    fn remove_on_a_protected_name_is_guarded_and_blocks_confirm_until_typed() {
        let index = PackageIndex::build(vec![], vec![]);
        let mut s = AppState::new(index, None);
        s.entries = vec![protected_entry("glibc")];
        s.recompute_installed();
        s.tab = Tab::Installed;
        s.installed.selected = 0;

        apply(&mut s, Action::RequestRemove);
        let modal = s.modal.as_ref().unwrap();
        assert!(modal.is_guarded());
        assert!(!modal.can_confirm());

        // Confirming without the right phrase must not execute.
        apply(&mut s, Action::ModalConfirm);
        assert!(
            s.modal.is_some(),
            "unconfirmed guarded modal must stay open"
        );
        assert!(s.execute.is_none());

        for c in "REMOVE".chars() {
            apply(&mut s, Action::ModalTypeChar(c));
        }
        assert!(s.modal.as_ref().unwrap().can_confirm());
        apply(&mut s, Action::ModalConfirm);
        assert!(
            s.modal.is_none(),
            "correctly-typed confirm should close the modal"
        );
        assert!(s.execute.is_some(), "and hand off a command to execute");
    }

    #[test]
    fn modal_cancel_discards_without_executing() {
        let mut s = state();
        select_by_name(&mut s, "ripgrep");
        apply(&mut s, Action::RequestRemove);
        assert!(s.modal.is_some());
        apply(&mut s, Action::ModalCancel);
        assert!(s.modal.is_none());
        assert!(s.execute.is_none());
    }

    #[test]
    fn modal_toggle_recursive_flips_the_planned_flag() {
        let mut s = state();
        select_by_name(&mut s, "ripgrep");
        apply(&mut s, Action::RequestRemove);
        assert_eq!(
            s.modal.as_ref().unwrap().command.args,
            vec!["pacman", "-Rns", "ripgrep"]
        );

        apply(&mut s, Action::ModalToggleRecursive);
        assert_eq!(
            s.modal.as_ref().unwrap().command.args,
            vec!["pacman", "-R", "ripgrep"]
        );

        apply(&mut s, Action::ModalToggleRecursive);
        assert_eq!(
            s.modal.as_ref().unwrap().command.args,
            vec!["pacman", "-Rns", "ripgrep"]
        );
    }

    #[test]
    fn multi_select_targets_the_whole_checked_set_not_just_current_row() {
        let mut s = state();
        s.installed.checked.insert("ripgrep".to_string());
        s.installed.checked.insert("eza".to_string());
        select_by_name(&mut s, "htop"); // current row deliberately NOT in the checked set

        apply(&mut s, Action::RequestMarkExplicit);
        let modal = s.modal.as_ref().unwrap();
        let mut targets = modal.action.packages().to_vec();
        targets.sort();
        assert_eq!(targets, vec!["eza".to_string(), "ripgrep".to_string()]);
    }

    #[test]
    fn install_delegates_to_aur_helper_when_target_has_no_repo() {
        // htop is foreign in the fixture set (installed, absent from
        // the extra.db sync fixture) -- `open_modal`'s AUR-need check
        // only inspects `repo().is_none()`, so this exercises that
        // branch even though pressing Install on an already-installed
        // package is not a real user flow; Phase 5's AUR search will
        // be what actually surfaces not-yet-installed AUR results.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let locals = read_local_db(&root.join("local")).unwrap();
        let syncs = read_sync_db(&root.join("sync/extra.db"), "extra").unwrap();
        let mut s = AppState::new(PackageIndex::build(locals, syncs), Some("yay".to_string()));
        s.tab = Tab::Installed;
        select_by_name(&mut s, "htop");

        apply(&mut s, Action::RequestInstall);
        let modal = s.modal.as_ref().unwrap();
        assert_eq!(modal.command.program, "yay");
        assert_eq!(modal.command.args, vec!["-S", "htop"]);
    }

    #[test]
    fn install_of_a_repo_package_never_uses_the_helper() {
        let mut s = state();
        s.aur_helper = Some("yay".to_string());
        select_by_name(&mut s, "ripgrep"); // present in the extra.db fixture
        apply(&mut s, Action::RequestInstall);
        let modal = s.modal.as_ref().unwrap();
        assert_eq!(modal.command.program, "sudo");
    }

    #[test]
    fn update_system_prefers_the_helper_when_one_is_set() {
        let mut s = state();
        s.aur_helper = Some("paru".to_string());
        apply(&mut s, Action::RequestUpdateSystem);
        let modal = s.modal.as_ref().unwrap();
        assert_eq!(modal.command.program, "paru");
        assert_eq!(modal.command.args, vec!["-Syu"]);
    }

    #[test]
    fn request_list_files_and_open_url_skip_the_modal_entirely() {
        let mut s = state();
        select_by_name(&mut s, "ripgrep");

        apply(&mut s, Action::RequestListFiles);
        assert!(s.modal.is_none());
        let cmd = s
            .execute
            .take()
            .expect("list files should execute directly");
        assert_eq!(cmd.args, vec!["-Ql", "ripgrep"]);

        apply(&mut s, Action::RequestOpenUrl);
        assert!(s.modal.is_none());
        let cmd = s.execute.take().expect("open url should execute directly");
        assert_eq!(cmd.program, "xdg-open");
        assert_eq!(cmd.args, vec!["https://github.com/BurntSushi/ripgrep"]);
    }

    #[test]
    fn request_with_nothing_selected_and_nothing_current_does_nothing() {
        // Apps/Updates tabs have no package list at all.
        let mut s = state();
        s.tab = Tab::Apps;
        apply(&mut s, Action::RequestRemove);
        assert!(s.modal.is_none());
    }

    // -- AUR search --------------------------------------------------

    fn aur_reply(query: &str) -> crate::aur::worker::AurReply {
        crate::aur::worker::AurReply {
            query: query.to_string(),
            result: Ok(crate::aur::rpc::parse_response(crate::aur::rpc::tests::SAMPLE).unwrap()),
        }
    }

    /// The `updates` fixture (which has yay-bin installed as foreign)
    /// with AUR lookups switched on, on the Search tab.
    fn aur_state(helper: Option<&str>) -> AppState {
        let mut s = updates_state();
        s.aur_helper = helper.map(str::to_string);
        s.tab = Tab::Search;
        s.search.aur_status = crate::app::state::AurStatus::Idle;
        s
    }

    fn type_query(s: &mut AppState, q: &str) {
        for c in q.chars() {
            apply(s, Action::SearchInsertChar(c));
        }
    }

    #[test]
    fn aur_requests_wait_for_the_debounce_and_a_long_enough_query() {
        use crate::app::state::AUR_DEBOUNCE_TICKS;
        let mut s = aur_state(None);
        type_query(&mut s, "y");
        s.tick += AUR_DEBOUNCE_TICKS;
        assert_eq!(s.aur_request_due(), None, "one character is too short");

        type_query(&mut s, "ay");
        assert_eq!(s.aur_request_due(), None, "still typing");
        s.tick += AUR_DEBOUNCE_TICKS;
        assert_eq!(s.aur_request_due().as_deref(), Some("yay"));

        s.mark_aur_requested("yay".to_string());
        assert_eq!(s.aur_request_due(), None, "already in flight");
    }

    #[test]
    fn aur_lookups_never_fire_when_off() {
        let mut s = updates_state(); // AurStatus::Off, as every test state
        s.tab = Tab::Search;
        type_query(&mut s, "yay");
        s.tick += 100;
        assert_eq!(s.aur_request_due(), None);
        s.search.aur_query = "yay".to_string();
        s.apply_aur_reply(aur_reply("yay"));
        assert!(s.search.aur_hits.is_empty());
    }

    #[test]
    fn aur_hits_merge_under_repo_hits_without_duplicates() {
        let mut s = aur_state(None);
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(aur_reply("yay"));

        let names: Vec<&str> = s.search.aur_hits.iter().map(|p| p.name.as_str()).collect();
        // yay-bin is already installed (foreign), so it's listed once,
        // above, from the local db. Exact match first, then by
        // popularity.
        assert_eq!(names, vec!["yay", "yay-git", "yay-git-orphan"]);
        assert_eq!(s.search.aur_status, crate::app::state::AurStatus::Ready);
        assert_eq!(s.search.results.len(), 1);
        assert_eq!(s.search_len(), 4);

        // Cursor past the repo hits lands on AUR rows.
        assert!(s.current_aur().is_none());
        apply(&mut s, Action::MoveDown);
        assert_eq!(s.current_aur().unwrap().name, "yay");
        assert!(s.current_entry().is_none());
        for _ in 0..10 {
            apply(&mut s, Action::MoveDown);
        }
        assert_eq!(s.current_aur().unwrap().name, "yay-git-orphan");
    }

    #[test]
    fn a_reply_for_a_query_the_user_typed_past_is_dropped() {
        let mut s = aur_state(None);
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        type_query(&mut s, "x"); // now "yayx"
        s.apply_aur_reply(aur_reply("yay"));
        assert!(s.search.aur_hits.is_empty());
        assert_eq!(s.search.aur_status, crate::app::state::AurStatus::Idle);
    }

    #[test]
    fn a_failed_lookup_marks_the_aur_unavailable() {
        let mut s = aur_state(None);
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(crate::aur::worker::AurReply {
            query: "yay".to_string(),
            result: Err("timed out".to_string()),
        });
        assert_eq!(
            s.search.aur_status,
            crate::app::state::AurStatus::Unavailable
        );
        assert_eq!(s.search_len(), 1, "repo hits are unaffected");
    }

    #[test]
    fn installing_an_aur_hit_delegates_to_the_helper() {
        let mut s = aur_state(Some("paru"));
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(aur_reply("yay"));
        apply(&mut s, Action::MoveDown); // yay (AUR)
        apply(&mut s, Action::RequestInstall);
        let modal = s.modal.as_ref().expect("confirm modal");
        assert_eq!(modal.command.display, "paru -S yay");
    }

    #[test]
    fn multi_selecting_repo_and_aur_hits_goes_through_the_helper() {
        let mut s = aur_state(Some("yay"));
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(aur_reply("yay"));
        apply(&mut s, Action::MoveDown);
        apply(&mut s, Action::MoveDown); // yay-git
        apply(&mut s, Action::ToggleSelectCurrent);
        assert!(s.search.checked.contains("yay-git"));
        apply(&mut s, Action::RequestInstall);
        assert_eq!(s.modal.as_ref().unwrap().command.display, "yay -S yay-git");
    }

    #[test]
    fn installing_an_aur_hit_without_a_helper_is_refused_with_a_message() {
        let mut s = aur_state(None);
        type_query(&mut s, "yay");
        s.mark_aur_requested("yay".to_string());
        s.apply_aur_reply(aur_reply("yay"));
        apply(&mut s, Action::MoveDown);
        apply(&mut s, Action::RequestInstall);
        assert!(s.modal.is_none());
        assert!(s
            .last_result
            .as_deref()
            .unwrap()
            .contains("need an AUR helper"));
    }

    // -- Clean orphans -----------------------------------------------

    #[test]
    fn remove_orphans_targets_every_orphan_regardless_of_selection() {
        let mut s = updates_state(); // libgit2 and oniguruma are orphans
        s.tab = Tab::Installed;
        s.installed.checked.insert("eza".to_string());
        select_by_name(&mut s, "ripgrep");
        apply(&mut s, Action::RequestRemoveOrphans);

        let modal = s.modal.as_ref().expect("modal opens");
        assert!(!modal.is_guarded());
        assert_eq!(
            modal.command.args,
            vec!["pacman", "-Rns", "libgit2", "oniguruma"]
        );
        assert_eq!(
            modal.action.packages(),
            &["libgit2".to_string(), "oniguruma".to_string()]
        );
        apply(&mut s, Action::ModalConfirm);
        assert_eq!(
            s.execute.unwrap().display,
            "sudo pacman -Rns libgit2 oniguruma"
        );
    }

    #[test]
    fn remove_orphans_with_none_is_refused_with_a_banner() {
        let index = PackageIndex::build(vec![], vec![]);
        let mut s = AppState::new(index, None);
        s.entries = vec![protected_entry("glibc")]; // explicit, not an orphan
        s.required_names = Default::default();
        apply(&mut s, Action::RequestRemoveOrphans);
        assert!(s.modal.is_none());
        assert!(s.execute.is_none());
        assert_eq!(s.last_result.as_deref(), Some("no orphans to remove"));
    }

    #[test]
    fn remove_orphans_still_needs_typed_confirmation_for_a_protected_orphan() {
        let index = PackageIndex::build(vec![], vec![]);
        let mut s = AppState::new(index, None);
        let mut sudo = protected_entry("sudo");
        sudo.local.as_mut().unwrap().reason = crate::alpm::local::InstallReason::Dependency;
        let mut libfoo = protected_entry("libfoo");
        libfoo.local.as_mut().unwrap().reason = crate::alpm::local::InstallReason::Dependency;
        s.entries = vec![libfoo, sudo];
        s.required_names = Default::default();
        s.recompute_installed();

        apply(&mut s, Action::RequestRemoveOrphans);
        let modal = s.modal.as_ref().unwrap();
        assert_eq!(modal.command.args, vec!["pacman", "-Rns", "libfoo", "sudo"]);
        assert!(modal.is_guarded());
        assert_eq!(modal.guard_reasons[0].0, "sudo");

        apply(&mut s, Action::ModalConfirm);
        assert!(s.execute.is_none(), "plain Enter must not confirm");
        for c in "REMOVE".chars() {
            apply(&mut s, Action::ModalTypeChar(c));
        }
        apply(&mut s, Action::ModalConfirm);
        assert!(s.execute.is_some());
    }

    // -- Updates tab -------------------------------------------------

    /// The `updates` fixture: ripgrep, zoxide (epoch bump) and less
    /// are behind their repo versions; bat is locally *newer*; yay-bin
    /// is foreign.
    pub(crate) fn updates_state() -> AppState {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/updates");
        let locals = read_local_db(&root.join("local")).unwrap();
        let mut syncs = read_sync_db(&root.join("sync/core.db"), "core").unwrap();
        syncs.extend(read_sync_db(&root.join("sync/extra.db"), "extra").unwrap());
        AppState::new(PackageIndex::build(locals, syncs), None)
    }

    fn update_names(s: &AppState) -> Vec<&str> {
        s.updates
            .visible
            .iter()
            .map(|&i| s.entries[i].name.as_str())
            .collect()
    }

    #[test]
    fn updates_lists_only_strictly_newer_repo_versions_sorted_by_name() {
        let s = updates_state();
        // Not bat (local is newer), not eza (equal), not yay-bin
        // (foreign), not fd (not installed).
        assert_eq!(update_names(&s), vec!["less", "ripgrep", "zoxide"]);
    }

    #[test]
    fn updates_enter_on_the_current_row_plans_a_needed_install() {
        let mut s = updates_state();
        s.tab = Tab::Updates;
        apply(&mut s, Action::MoveDown); // ripgrep
        apply(&mut s, Action::RequestUpgradeSelected);
        let modal = s.modal.as_ref().expect("confirm modal opens");
        assert!(!modal.is_guarded());
        assert_eq!(modal.command.program, "sudo");
        assert_eq!(
            modal.command.args,
            vec!["pacman", "-S", "--needed", "ripgrep"]
        );
        assert!(s.execute.is_none(), "nothing runs before confirm");
    }

    #[test]
    fn updates_multi_select_targets_every_checked_row_in_name_order() {
        let mut s = updates_state();
        s.tab = Tab::Updates;
        apply(&mut s, Action::MoveDown);
        apply(&mut s, Action::MoveDown); // zoxide
        apply(&mut s, Action::ToggleSelectCurrent);
        apply(&mut s, Action::MoveUp);
        apply(&mut s, Action::MoveUp); // less
        apply(&mut s, Action::ToggleSelectCurrent);
        apply(&mut s, Action::MoveDown); // cursor on ripgrep, not checked
        apply(&mut s, Action::RequestUpgradeSelected);
        assert_eq!(
            s.modal.as_ref().unwrap().command.display,
            "sudo pacman -S --needed less zoxide"
        );
        apply(&mut s, Action::ModalConfirm);
        assert_eq!(
            s.execute.as_ref().unwrap().display,
            "sudo pacman -S --needed less zoxide"
        );
    }

    #[test]
    fn updates_selection_clamps_and_u_is_a_full_system_update() {
        let mut s = updates_state();
        s.tab = Tab::Updates;
        for _ in 0..10 {
            apply(&mut s, Action::MoveDown);
        }
        assert_eq!(s.updates.selected, 2);
        apply(&mut s, Action::RequestUpdateSystem);
        assert_eq!(
            s.modal.as_ref().unwrap().command.display,
            "sudo pacman -Syu"
        );
    }

    #[test]
    fn on_omarchy_u_runs_omarchy_update_instead_of_pacman() {
        let mut s = updates_state();
        s.set_omarchy(
            "omarchy 4.0.0".to_string(),
            Some("omarchy-update".to_string()),
        );
        assert!(s.host_label.starts_with("omarchy 4.0.0 · "));
        apply(&mut s, Action::RequestUpdateSystem);
        let modal = s.modal.as_ref().unwrap();
        assert_eq!(modal.command.display, "omarchy-update -y");
        assert!(!modal.is_guarded());
    }

    #[test]
    fn omarchy_without_an_updater_keeps_the_plain_system_update() {
        let mut s = updates_state();
        s.set_omarchy("omarchy".to_string(), None);
        apply(&mut s, Action::RequestUpdateSystem);
        assert_eq!(
            s.modal.as_ref().unwrap().command.display,
            "sudo pacman -Syu"
        );
    }

    #[test]
    fn removing_hyprland_is_guarded_only_on_omarchy() {
        for (omarchy, guarded) in [(false, false), (true, true)] {
            let index = PackageIndex::build(vec![], vec![]);
            let mut s = AppState::new(index, None);
            if omarchy {
                s.set_omarchy("omarchy".to_string(), None);
            }
            s.entries = vec![protected_entry("hyprland")];
            s.recompute_installed();
            s.tab = Tab::Installed;
            s.installed.selected = 0;
            apply(&mut s, Action::RequestRemove);
            assert_eq!(s.modal.as_ref().unwrap().is_guarded(), guarded);
        }
    }

    #[test]
    fn updates_enter_with_nothing_listed_does_nothing() {
        let mut s = state(); // shared fixture: nothing is out of date
        s.tab = Tab::Updates;
        assert!(s.updates.visible.is_empty());
        apply(&mut s, Action::RequestUpgradeSelected);
        assert!(s.modal.is_none());
    }

    // -- Apps tab ----------------------------------------------------

    fn managed_entry(name: &str, kind: LauncherKind) -> crate::launcher::entry::ManagedEntry {
        crate::launcher::entry::ManagedEntry {
            path: std::path::PathBuf::from(format!("/tmp/pacpad-{name}.desktop")),
            name: name.to_string(),
            kind,
            exec: format!("echo {name}"),
            icon: None,
            url: Some("https://example.com".to_string()),
            command: Some("btop".to_string()),
            window_class: Some(
                crate::launcher::terminal::WindowStyle::Float
                    .class()
                    .to_string(),
            ),
            created: None,
            source: Default::default(),
        }
    }

    fn state_with_apps() -> AppState {
        let mut s = state();
        s.tab = Tab::Apps;
        s.apps.webapps = vec![managed_entry("Excalidraw", LauncherKind::Webapp)];
        s.apps.tuiapps = vec![managed_entry("Btop", LauncherKind::Tui)];
        s
    }

    #[test]
    fn request_add_webapp_and_tui_open_empty_forms() {
        let mut s = state();
        s.tab = Tab::Apps;
        apply(&mut s, Action::RequestAddWebapp);
        assert!(matches!(s.apps.form, Some(AppForm::Webapp(_))));
        apply(&mut s, Action::RequestAddTui);
        assert!(matches!(s.apps.form, Some(AppForm::Tui(_))));
    }

    #[test]
    fn request_edit_app_prefills_from_the_selected_entry_by_kind() {
        let mut s = state_with_apps();
        s.apps.selected = 0; // Excalidraw (webapp)
        apply(&mut s, Action::RequestEditApp);
        match &s.apps.form {
            Some(AppForm::Webapp(f)) => assert_eq!(f.name.value, "Excalidraw"),
            other => panic!("expected a webapp form, got {other:?}"),
        }

        s.apps.form = None;
        s.apps.selected = 1; // Btop (tui)
        apply(&mut s, Action::RequestEditApp);
        match &s.apps.form {
            Some(AppForm::Tui(f)) => assert_eq!(f.command.value, "btop"),
            other => panic!("expected a tui form, got {other:?}"),
        }
    }

    #[test]
    fn request_remove_app_dispatches_by_kind_with_no_modal() {
        let mut s = state_with_apps();
        s.apps.selected = 0;
        apply(&mut s, Action::RequestRemoveApp);
        assert!(
            s.modal.is_none(),
            "launcher removal skips the confirm modal"
        );
        assert!(matches!(s.apps_action, Some(AppsAction::RemoveWebapp(_))));

        s.apps_action = None;
        s.apps.selected = 1;
        apply(&mut s, Action::RequestRemoveApp);
        assert!(matches!(s.apps_action, Some(AppsAction::RemoveTui(_))));
    }

    #[test]
    fn omarchy_launchers_are_removed_by_omarchy_and_never_edited() {
        let mut s = state_with_apps();
        let mut hey = managed_entry("HEY", LauncherKind::Webapp);
        hey.source = LauncherSource::Omarchy;
        hey.path = std::path::PathBuf::from("/tmp/HEY.desktop");
        s.apps.webapps.push(hey);
        s.apps.selected = 1; // HEY, after pacpad's Excalidraw

        apply(&mut s, Action::RequestEditApp);
        assert!(s.apps.form.is_none(), "no edit form for Omarchy's launcher");
        assert!(s.last_result.as_deref().unwrap().contains("Omarchy"));

        apply(&mut s, Action::RequestRemoveApp);
        assert!(matches!(
            &s.apps_action,
            Some(AppsAction::RemoveOmarchy(LauncherKind::Webapp, p)) if p.ends_with("HEY.desktop")
        ));
    }

    #[test]
    fn launch_app_carries_the_entrys_exec_line() {
        let mut s = state_with_apps();
        s.apps.selected = 0;
        apply(&mut s, Action::LaunchApp);
        assert!(
            matches!(s.apps_action, Some(AppsAction::Launch(exec)) if exec == "echo Excalidraw")
        );
    }

    #[test]
    fn form_focus_next_and_prev_cycle_within_a_webapp_form() {
        let mut s = state();
        apply(&mut s, Action::RequestAddWebapp);
        let focus = |s: &AppState| match &s.apps.form {
            Some(AppForm::Webapp(f)) => f.focus,
            _ => panic!("expected webapp form"),
        };
        assert_eq!(focus(&s), crate::app::state::WebappField::Name);
        apply(&mut s, Action::FormFocusNext);
        assert_eq!(focus(&s), crate::app::state::WebappField::Url);
        apply(&mut s, Action::FormFocusPrev);
        assert_eq!(focus(&s), crate::app::state::WebappField::Name);
    }

    #[test]
    fn form_typing_routes_to_the_focused_field_only() {
        let mut s = state();
        apply(&mut s, Action::RequestAddWebapp);
        apply(&mut s, Action::FormInsertChar('h'));
        apply(&mut s, Action::FormInsertChar('i'));
        apply(&mut s, Action::FormFocusNext); // -> Url
        apply(&mut s, Action::FormInsertChar('x'));

        match &s.apps.form {
            Some(AppForm::Webapp(f)) => {
                assert_eq!(f.name.value, "hi");
                assert_eq!(f.url.value, "x");
            }
            _ => panic!("expected webapp form"),
        }
    }

    #[test]
    fn form_backspace_and_cursor_editing_work_through_the_action_layer() {
        let mut s = state();
        apply(&mut s, Action::RequestAddWebapp);
        for c in "helo".chars() {
            apply(&mut s, Action::FormInsertChar(c));
        }
        apply(&mut s, Action::FormLeft);
        apply(&mut s, Action::FormLeft);
        apply(&mut s, Action::FormInsertChar('l'));
        match &s.apps.form {
            Some(AppForm::Webapp(f)) => assert_eq!(f.name.value, "hello"),
            _ => panic!("expected webapp form"),
        }
        apply(&mut s, Action::FormEnd);
        apply(&mut s, Action::FormBackspace);
        match &s.apps.form {
            Some(AppForm::Webapp(f)) => assert_eq!(f.name.value, "hell"),
            _ => panic!("expected webapp form"),
        }
    }

    #[test]
    fn form_left_right_toggles_window_style_on_the_tui_forms_style_field() {
        let mut s = state();
        apply(&mut s, Action::RequestAddTui);
        // Cycle focus to the Style field: Name -> Command -> Style.
        apply(&mut s, Action::FormFocusNext);
        apply(&mut s, Action::FormFocusNext);
        let style = |s: &AppState| match &s.apps.form {
            Some(AppForm::Tui(f)) => f.style,
            _ => panic!("expected tui form"),
        };
        assert_eq!(style(&s), crate::launcher::terminal::WindowStyle::Float);
        apply(&mut s, Action::FormRight);
        assert_eq!(style(&s), crate::launcher::terminal::WindowStyle::Tile);
        apply(&mut s, Action::FormLeft);
        assert_eq!(style(&s), crate::launcher::terminal::WindowStyle::Float);
    }

    #[test]
    fn form_submit_with_missing_fields_sets_an_error_and_keeps_the_form_open() {
        let mut s = state();
        apply(&mut s, Action::RequestAddWebapp);
        apply(&mut s, Action::FormSubmit);
        match &s.apps.form {
            Some(AppForm::Webapp(f)) => assert!(f.error.is_some()),
            _ => panic!("form should stay open with an error, not close"),
        }
        assert!(s.apps_action.is_none());
    }

    #[test]
    fn form_submit_with_valid_fields_queues_a_create_action_and_closes_the_form() {
        let mut s = state();
        apply(&mut s, Action::RequestAddWebapp);
        for c in "Excalidraw".chars() {
            apply(&mut s, Action::FormInsertChar(c));
        }
        apply(&mut s, Action::FormFocusNext);
        for c in "https://excalidraw.com".chars() {
            apply(&mut s, Action::FormInsertChar(c));
        }
        apply(&mut s, Action::FormSubmit);

        assert!(s.apps.form.is_none());
        match s.apps_action {
            Some(AppsAction::CreateWebapp(new)) => {
                assert_eq!(new.name, "Excalidraw");
                assert_eq!(new.url, "https://excalidraw.com");
            }
            other => panic!(
                "expected CreateWebapp, got a different or missing action: {}",
                other.is_some()
            ),
        }
    }

    #[test]
    fn form_submit_while_editing_queues_an_update_action_with_the_original_path() {
        let mut s = state_with_apps();
        s.apps.selected = 0;
        apply(&mut s, Action::RequestEditApp);
        apply(&mut s, Action::FormSubmit); // fields already valid from prefill

        match s.apps_action {
            Some(AppsAction::UpdateWebapp(path, _)) => {
                assert_eq!(
                    path,
                    std::path::PathBuf::from("/tmp/pacpad-Excalidraw.desktop")
                );
            }
            other => panic!("expected UpdateWebapp, got: {}", other.is_some()),
        }
    }

    #[test]
    fn form_cancel_discards_the_form_without_queuing_an_action() {
        let mut s = state();
        apply(&mut s, Action::RequestAddTui);
        apply(&mut s, Action::FormInsertChar('x'));
        apply(&mut s, Action::FormCancel);
        assert!(s.apps.form.is_none());
        assert!(s.apps_action.is_none());
    }

    #[test]
    fn apply_sync_reply_discovers_updates_and_marks_fresh() {
        let mut s = state();
        assert_eq!(s.updates.visible.len(), 0);
        assert_eq!(s.updates.status, UpdateCheckStatus::LocalOnly);

        let mut syncs: Vec<_> = s.entries.iter().filter_map(|e| e.sync.clone()).collect();
        syncs
            .iter_mut()
            .find(|p| p.name == "ripgrep")
            .unwrap()
            .version = "16.0.0-1".to_string();

        s.apply_sync_reply(crate::alpm::check::SyncReply {
            result: Ok(syncs),
            self_update: None,
        });
        assert_eq!(s.updates.status, UpdateCheckStatus::Fresh);
        assert_eq!(s.updates.visible.len(), 1);
        assert_eq!(s.entries[s.updates.visible[0]].name, "ripgrep");
    }

    #[test]
    fn apply_sync_reply_error_marks_failed_without_dropping_entries() {
        let mut s = state();
        let before = s.entries.len();
        s.apply_sync_reply(crate::alpm::check::SyncReply {
            result: Err("offline".to_string()),
            self_update: Some("9.9.9".to_string()),
        });
        assert_eq!(s.updates.status, UpdateCheckStatus::Failed);
        assert_eq!(s.entries.len(), before);
        assert_eq!(s.updates.self_update.as_deref(), Some("9.9.9"));
        assert_eq!(s.total_update_count(), 1);
    }

    #[test]
    fn request_self_update_opens_modal_when_newer_release_exists() {
        let mut s = state();
        s.tab = Tab::Updates;
        apply(&mut s, Action::RequestSelfUpdate);
        assert!(s.modal.is_none());
        assert_eq!(
            s.last_result.as_deref(),
            Some("pacpad is already up to date")
        );

        s.updates.self_update = Some("0.9.0".to_string());
        apply(&mut s, Action::RequestSelfUpdate);
        let modal = s.modal.as_ref().expect("self-update modal should open");
        assert!(modal.command.display.contains("install.sh"));
        assert!(modal.command.display.contains("--local --version v0.9.0"));

        // When pacpad-bin is installed, uses bin mode (no --local).
        s.modal = None;
        s.entries.push(protected_entry("pacpad-bin"));
        apply(&mut s, Action::RequestSelfUpdate);
        let modal = s.modal.as_ref().unwrap();
        assert!(modal.command.display.contains("--version v0.9.0"));
        assert!(!modal.command.display.contains("--local"));
    }

    #[test]
    fn refresh_updates_queues_a_background_sync() {
        let mut s = state();
        assert!(!s.updates_refresh);
        apply(&mut s, Action::RefreshUpdates);
        assert!(s.updates_refresh);
        assert_eq!(s.updates.status, UpdateCheckStatus::Checking);
    }

    fn aur_yay_update() -> crate::aur::updates::AurUpdate {
        crate::aur::updates::AurUpdate {
            name: "yay-bin".to_string(),
            installed: "12.4.2-1".to_string(),
            available: "12.5.0-1".to_string(),
        }
    }

    #[test]
    fn aur_updates_are_listed_after_repo_updates_and_counted() {
        let mut s = updates_state();
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Ok(vec![aur_yay_update()]),
        });
        assert_eq!(
            s.updates.aur_status,
            crate::app::state::AurUpdateStatus::Ready
        );
        assert_eq!(s.updates.visible.len(), 3);
        assert_eq!(s.updates.aur_updates.len(), 1);
        assert_eq!(s.updates_len(), 4);
        assert_eq!(s.total_update_count(), 4);

        s.tab = Tab::Updates;
        for _ in 0..10 {
            apply(&mut s, Action::MoveDown);
        }
        assert_eq!(s.updates.selected, 3);
        assert_eq!(s.current_entry().unwrap().name, "yay-bin");
    }

    #[test]
    fn aur_update_failure_degrades_gracefully_and_keeps_repo_updates() {
        let mut s = updates_state();
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Err("offline".to_string()),
        });
        assert_eq!(
            s.updates.aur_status,
            crate::app::state::AurUpdateStatus::Failed
        );
        assert_eq!(s.updates.visible.len(), 3);
        assert_eq!(s.total_update_count(), 3);
    }

    #[test]
    fn repo_update_stays_on_pacman_even_when_a_helper_is_installed() {
        let mut s = updates_state();
        s.aur_helper = Some("yay".to_string());
        s.tab = Tab::Updates;
        apply(&mut s, Action::MoveDown); // ripgrep (repo update)
        apply(&mut s, Action::RequestUpgradeSelected);
        let modal = s.modal.as_ref().expect("confirm modal opens");
        assert_eq!(modal.command.program, "sudo");
        assert_eq!(
            modal.command.args,
            vec!["pacman", "-S", "--needed", "ripgrep"]
        );
        assert!(matches!(modal.action, txn::Action::Upgrade { .. }));
    }

    #[test]
    fn aur_update_action_requires_and_uses_the_aur_helper() {
        let mut s = updates_state();
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Ok(vec![aur_yay_update()]),
        });
        s.tab = Tab::Updates;
        s.updates.selected = 3; // yay-bin

        apply(&mut s, Action::RequestUpgradeSelected);
        assert!(s.modal.is_none());
        assert!(s
            .last_result
            .as_deref()
            .unwrap_or("")
            .contains("AUR helper"));

        s.aur_helper = Some("yay".to_string());
        apply(&mut s, Action::RequestUpgradeSelected);
        let modal = s.modal.as_ref().expect("helper modal opens");
        assert_eq!(modal.command.program, "yay");
        assert_eq!(modal.command.args, vec!["-S", "--needed", "yay-bin"]);
    }

    #[test]
    fn recompute_drops_an_aur_update_once_the_installed_version_catches_up() {
        let mut s = updates_state();
        s.apply_aur_updates_reply(crate::aur::worker::UpdateReply {
            result: Ok(vec![aur_yay_update()]),
        });
        assert_eq!(s.updates.aur_updates.len(), 1);

        let yay = s.entries.iter_mut().find(|e| e.name == "yay-bin").unwrap();
        yay.local.as_mut().unwrap().version = "12.5.0-1".to_string();
        s.recompute_updates();
        assert!(s.updates.aur_updates.is_empty());
        assert_eq!(s.total_update_count(), 3);
    }
}
