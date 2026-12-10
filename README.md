# pacpad

An omarchy-style terminal app manager for Arch Linux — browse, search, and manage
packages (repo + AUR), plus create and remove Chrome webapp and TUI-app launchers,
all from one ratatui TUI.

## Features

- **Installed / Search / Apps / Updates** tabs — installed packages listed by
  default, fuzzy search across every configured repo, and a dedicated tab for
  pacpad-managed launchers (the one thing omarchy's own scripts don't give you
  a way to browse or remove).
- **Updates tab** — installed repo packages with a newer version in the sync
  databases, compared with a port of pacman's own `vercmp` (epochs, pkgrel,
  pre-release suffixes), so a locally newer build never shows as an update.
  Press `u` for a full system update (`pacman -Syu`). You can also
  multi-select and press `Enter` to update just those (`pacman -S --needed`),
  but that is a **partial upgrade**, which Arch does not support: one package
  can pull in a newer library that the packages you skipped were not rebuilt
  against, and they can stop starting. The confirm dialog warns before it runs.
  See [Partial upgrades are unsupported](https://wiki.archlinux.org/title/System_maintenance#Partial_upgrades_are_unsupported).
  Like `pacman -Qu`, the tab is only as fresh as your last database sync, so when
  it lists something, your databases are usually already ahead of your system
  and `u` is the way to catch up.
- **Package actions** — install, remove, reinstall, mark explicit/dependency,
  system update, remove all orphans (`O` on the Installed tab), list files,
  open upstream URL — every one shows the literal
  command in a confirm modal before running anything, with protected packages
  (`pacman`, `glibc`, the `base` group, ...) requiring a typed confirmation.
- **AUR-aware** — detects `yay`/`paru` and delegates automatically for foreign
  packages; a configured helper is respected if it's actually installed. The
  Search tab also queries the AUR web API (on a background thread, cached for
  10 minutes) and lists AUR-only hits under the repo hits, with votes and
  popularity in the detail pane. Turn that off with `--no-aur` or
  `aur_search = false` in `~/.config/pacpad/config.toml`.
- **Webapp & TUI-app launchers** — `.desktop` entries pacpad creates (and only
  pacpad's own entries) can be listed and removed again from the Apps tab.
  Browser and terminal resolution both fall back sanely across whatever's
  actually installed on your system.
- **No terminal handover** — package actions run on a pseudo-terminal pacpad
  itself owns, rendered live inside pacpad's own screen. `sudo`'s password
  prompt, pacman's provider/conflict prompts, and yay's PKGBUILD review all
  still work exactly as they would in a real terminal — you just never leave
  pacpad to see them.
- **Pacman overlay** — while a transaction runs, pacpad shows a chomper eating
  its way along a progress row (one power pellet per package) with the phase
  pacman is in, instead of the raw output. The sudo password, pacman's
  "Proceed with installation?", its provider choice and `gum`-style Yes/No
  questions get small pacpad cards; any other question, a full-screen program,
  or output that stops while the cursor waits after some text, switches to the
  real terminal on its own, and the overlay comes back once the question is
  answered and output flows again. The bar follows pacman's own counters and
  its `Total` download line (files, size, speed and time left show under the
  phase). Press `l` to see the terminal at any time, `F2` to go back, and
  `Shift+PgUp`/`PgDn` to scroll it. A failed run opens on the terminal, and every run is logged under
  `~/.cache/pacpad/logs/` (the newest 20 are kept). To recognise pacman's
  messages, transactions run with `LC_MESSAGES=C` while the overlay is on; turn
  that off with `overlay_english = false`, or the overlay itself with
  `--no-overlay` or `overlay = false`.
- **Omarchy-aware** — on [Omarchy](https://omarchy.org) (3.x checkout or the
  packaged 4.x), pacpad picks up the current Omarchy theme from its
  `colors.toml` and switches with it, runs `omarchy-update -y` for a full
  system update (pacpad has already asked, so Omarchy's own "Continue?" is
  skipped; snapshot, keyring, migrations and AUR updates, the same as Omarchy's
  own menu), shows the Omarchy version in the top bar, and asks for typed
  confirmation before removing `omarchy`, `omarchy-settings`,
  `omarchy-keyring` or `hyprland`. Opt out of either of the first two with
  `omarchy_theme = false` or `omarchy_update = false` in
  `~/.config/pacpad/config.toml`.
- **Omarchy's web apps and TUIs in the Apps tab** — on Omarchy, the launchers
  made by Omarchy's _Install > Web App_ and _Install > TUI_ (and the ones it
  ships, like HEY and Activity Monitor) are listed under pacpad's own, marked
  `omarchy`. `Enter` launches them and `d` removes them through Omarchy's own
  `omarchy-webapp-remove`/`omarchy-tui-remove`. pacpad never edits or deletes
  them itself. Hide them with `omarchy_apps = false`.
- **Look and motion** — orphans show as ghosts, the selected row carries the
  chomper and multi-select boxes are pellets. `theme = "arcade"` (neon on
  black) or `theme = "mono"` picks a built-in palette (`NO_COLOR` always means
  mono); `animations = false` or `--no-anim` freezes every animation and skips
  the splash; `ascii_glyphs = true` swaps `ᗧ ᗣ ●` for `C & o` on fonts that
  lack them. Animations run on wall-clock time, so typing never speeds them up.
- Direct pacman database parsing (no `libalpm` FFI), so pacpad keeps working
  across pacman upgrades that bump its soname.

## Usage

```
pacpad                                    # launch the TUI
pacpad search <query>                     # headless search
pacpad updates                            # "name old -> new" lines; exit 0 if any, 2 if none
pacpad updates --count                    # just the number, for status bars
pacpad info <pkg>                         # version, repo, description, URL, reason, sizes
pacpad list [--explicit|--deps|--foreign|--orphans]   # names, one per line
pacpad webapp add <name> <url>            # create a webapp launcher
pacpad tui add <name> <command>           # create a TUI-app launcher
pacpad --dry-run <...>                    # print the command, run nothing
```

Inside the TUI: `1`-`4` or `Tab` to switch views, `F1` for the full keybinding
reference, `q`/`Ctrl+C` to quit.

## Building

```
cargo build --release
```

Requires a Rust toolchain (edition 2021, `rust-version = "1.88"` per `Cargo.toml`)
and a recent `pacman`.

Or, once a `v*` release is tagged, with the PKGBUILDs in `packaging/`:

```
cd packaging/pacpad && makepkg -si        # builds from the tagged source
cd packaging/pacpad-bin && makepkg -si    # repackages the release binary
```

Pushing a `v*` tag runs `.github/workflows/release.yml`, which attaches an
x86_64 binary and its sha256 to a GitHub release. Every push runs
`.github/workflows/ci.yml` (fmt, clippy, tests on 1.88 and stable).

## Status

Under active development. Not yet published to the AUR.

## Website

The project site lives in [`site/`](site/): plain HTML, CSS and JS with no build step.
Preview it with `python3 -m http.server -d site` and open http://localhost:8000.
`.github/workflows/pages.yml` deploys it to GitHub Pages on every push to `main`
that touches `site/`.

## License

Apache-2.0 — see [LICENSE](LICENSE).
