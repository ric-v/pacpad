<div align="center">

<a href="https://ric-v.github.io/pacpad/">
  <img src="assets/banner.svg" alt="pacpad — terminal app manager for Arch-based distros" width="900" />
</a>

<br />

[![Live Demo](https://img.shields.io/badge/live_demo-ric--v.github.io%2Fpacpad-d8ae34?style=flat-square&labelColor=161615)](https://ric-v.github.io/pacpad/)
[![CI](https://img.shields.io/github/actions/workflow/status/ric-v/pacpad/ci.yml?branch=main&style=flat-square&label=ci&labelColor=161615&color=769f69)](https://github.com/ric-v/pacpad/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/rust-%E2%89%A5%201.88-6193be?style=flat-square&labelColor=161615)](Cargo.toml)
[![No libalpm](https://img.shields.io/badge/libalpm-none-769f69?style=flat-square&labelColor=161615)](#how-it-works)
[![License](https://img.shields.io/badge/license-Apache--2.0-a39d91?style=flat-square&labelColor=161615)](LICENSE)

<br />

**One `ratatui` TUI for Arch repos, live AUR search, `vercmp` updates, and web/TUI launchers —<br />with an animated Pac-Man overlay over every package transaction.**

<sub>
Works on <b>Arch Linux</b> · <b>CachyOS</b> · <b>EndeavourOS</b> · <b>Garuda</b> · <b>Manjaro</b> · <b>Omarchy</b> · <b>ArcoLinux</b> · <b>Artix</b> · <b>SteamOS</b>
</sub>

<br />

[Play Live Demo ↗](https://ric-v.github.io/pacpad/) · [Screenshots](#screenshots) · [Features](#features) · [Keybindings](#keybindings) · [CLI](#cli) · [Config](#configuration) · [Install](#install)

</div>

---

## Screenshots

<p align="center">
  <img src="assets/screenshot-overlay.png" alt="pacpad Pac-Man transaction overlay with native pacman prompt card" width="790" />
  <br />
  <sub><b>Pac-Man Transaction Overlay</b> — chomper progress lane, native prompt cards, and instant <code>l</code> / <code>F2</code> live terminal toggle</sub>
</p>

<table>
  <tr>
    <td width="50%" align="center">
      <img src="assets/screenshot-installed.png" alt="pacpad Installed tab with ghost orphans and power-pellet selection" width="100%" />
      <br />
      <sub><b>Installed</b> — filters, <code>ᗣ</code> ghost orphans, <code>●</code> multi-select, detail pane</sub>
    </td>
    <td width="50%" align="center">
      <img src="assets/screenshot-updates.png" alt="pacpad Updates tab showing vercmp version diffs" width="100%" />
      <br />
      <sub><b>Updates</b> — <code>vercmp</code> version diffs, power-pellet count, full or partial upgrade</sub>
    </td>
  </tr>
</table>

---

## Features

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>ᗧ Pac-Man Overlay &amp; Live PTY</h3>
      <p>Package actions run on an embedded pseudo-terminal behind an animated chomper progress lane (power pellets per package, real download speed &amp; ETA, victory lap on finish). <code>sudo</code> passwords, <code>[Y/n]</code>, <code>gum</code> prompts, and provider choices get native cards; unexpected prompts hand straight to the terminal. Press <kbd>l</kbd> / <kbd>F2</kbd> to toggle anytime. Logs keep the newest 20 runs in <code>~/.cache/pacpad/logs/</code>.</p>
    </td>
    <td width="50%" valign="top">
      <h3>● Updates &amp; <code>vercmp</code></h3>
      <p>Installed repo packages with newer sync versions are listed side by side using a pure-Rust port of pacman's <code>vercmp</code> (epochs, pkgrels, pre-release suffixes). Press <kbd>u</kbd> for a full system update, or <kbd>Enter</kbd> to upgrade selected packages with an explicit partial-upgrade warning.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>▲ Live AUR Search &amp; Delegation</h3>
      <p>The Search tab fuzzy-searches every configured repo and queries the AUR RPC in the background (10-minute cache) with a dot-eating loader, votes, popularity, and out-of-date flags. Foreign targets automatically delegate to <code>yay</code> or <code>paru</code>. Turn off with <code>--no-aur</code>.</p>
    </td>
    <td width="50%" valign="top">
      <h3>■ Webapps &amp; TUI Launchers</h3>
      <p>Create, edit, launch, and delete Chromium <code>--app</code> webapps and floating/tiled terminal TUI launchers from one <b>Apps</b> tab (<code>pacpad-*.desktop</code> marked <code>X-PacPad-Managed=true</code>). Browser and terminal detection fall back automatically across what's installed.</p>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>ᗣ Look, Motion &amp; Safety</h3>
      <p>Ghost orphans (<code>ᗣ</code>, clean all with <kbd>O</kbd>), chomper markers (<code>ᗧ</code>), and pellet checkboxes (<code>●</code>) timed on wall-clock ticks. Pick <code>washi</code>, <code>arcade</code>, or <code>mono</code> (<code>NO_COLOR</code>), freeze motion with <code>--no-anim</code>, or swap glyphs with <code>ascii_glyphs = true</code>. Every write shows its literal command first; removing <code>pacman</code>, <code>sudo</code>, <code>systemd</code>, <code>glibc</code>, <code>linux*</code>, or <code>base</code> requires typing <code>REMOVE</code>.</p>
    </td>
    <td width="50%" valign="top">
      <h3>✓ Any Arch Distro, Zero <code>libalpm</code></h3>
      <p>Parses <code>/etc/pacman.conf</code> (expanding <code>Include</code> lines and custom repos like <code>[cachyos]</code> or <code>[chaotic-aur]</code>) and reads gzip/zstd databases directly — never broken by pacman soname bumps. On systems with managed desktop hooks (like Omarchy), theme sync, desktop update, core package guards, and existing web/TUI launchers activate automatically (all opt-out in <code>config.toml</code>).</p>
    </td>
  </tr>
</table>

> [!WARNING]
> **Partial upgrades are unsupported on Arch-based distros.** Updating only selected packages (`pacman -S --needed`) against newer sync databases can leave skipped packages linked against old shared libraries. Use `u` for a full system update (`pacman -Syu` / AUR helper). See the [Arch Wiki](https://wiki.archlinux.org/title/System_maintenance#Partial_upgrades_are_unsupported).

---

## How It Works

```text
  read     pacman.conf ──▸ local + sync dbs (gzip/zstd) ──▸ vercmp + index.bin ──▸ AUR RPC ──▸ TUI
  overlay  action      ──▸ literal argv ──▸ confirm/REMOVE ──▸ ᗧ overlay + cards ──▸ l/F2 pty + logs
  apps     name + url  ──▸ browser / terminal resolver     ──▸ ~/.local/share/applications/pacpad-*.desktop
```

---

## Keybindings

| View | Keys | Action |
|---|---|---|
| **Global** | `1`-`4` / `Tab` · `F1` · `q` / `Ctrl+C` | Switch tabs · help overlay · quit |
| **Installed** | `↑↓`/`jk` · `←→`/`hl` · `s` · `space` | Move · cycle filter · sort · multi-select |
| | `i` / `d` / `r` · `e` / `D` · `O` · `u` · `f` / `o` | Install/remove/reinstall · mark explicit/dep · clean orphans · update · files/URL |
| **Search** | `type` · `space` · `Enter` · `Esc` | Fuzzy repo + AUR search · select · install · clear |
| **Updates** | `space` · `u` · `Enter` · `o` | Select · full system update · update selected (warns) · open URL |
| **Apps** | `a` / `t` · `Enter` · `e` / `d` | Add webapp / TUI app · launch · edit / remove |
| **Overlay** | `l` · `F2` · `Shift+PgUp`/`PgDn` · `Ctrl+C` | Show live terminal · return to animation · scroll 5,000 lines · cancel |

<sub>Minimum terminal size: <code>60×12</code>.</sub>

---

## CLI

Every query and launcher action works headlessly for scripts and status bars:

```bash
pacpad                                                # launch the TUI
pacpad search <query> [--all]                         # headless fuzzy search
pacpad updates                                        # "name old -> new" (exit 0 if any, 2 if none)
pacpad updates --count                                # update count for status bars
pacpad info <pkg>                                     # version, repo, description, URL, reason, size
pacpad list [--explicit|--deps|--foreign|--orphans]   # installed package names, one per line
pacpad webapp add <name> <url> [--icon <path|url>]    # create a Chrome app-mode launcher
pacpad tui add <name> <cmd> [--float|--tile]          # create a terminal TUI launcher
pacpad --dry-run <...>                                # print every write, execute nothing
```

> [!TIP]
> Global flags: `--dry-run` · `--no-aur` · `--no-anim` · `--no-overlay` · `--no-update-check` · `--pacman-conf <path>`

---

## Configuration

`~/.config/pacpad/config.toml` — every key is optional:

```toml
# Palette & motion
theme = "washi"          # "washi" | "arcade" | "mono" (NO_COLOR forces mono)
animations = true        # false or --no-anim
ascii_glyphs = false     # true swaps ᗧ ᗣ ● for C & o

# Transaction overlay & AUR
overlay = true           # false or --no-overlay
overlay_english = true   # runs with LC_MESSAGES=C for prompt matching
aur_search = true        # false or --no-aur
update_check = true      # false or --no-update-check

# Tool overrides (auto-detected if omitted)
aur_helper = "yay"       # yay, paru
browser = "chromium"     # Chromium-family browser for --app webapps
terminal = "ghostty"     # xdg-terminal-exec, $TERMINAL, ghostty, kitty, wezterm, alacritty, foot
```

<details>
<summary>Optional desktop hook opt-outs</summary>

```toml
# Ignored on systems without these hooks
omarchy_theme = true     # sync palette from colors.toml
omarchy_update = true    # delegate full system update to omarchy-update -y
omarchy_apps = true      # list managed desktop webapps & TUIs in Apps tab
```

</details>

---

## Install

On Arch Linux or an Arch-based distro (Omarchy, EndeavourOS, Manjaro, CachyOS), one line installs the prebuilt binary from the latest release as a pacman package:

```bash
curl -fsSL https://raw.githubusercontent.com/ric-v/pacpad/main/scripts/install.sh | bash
```

It downloads the `x86_64` binary, checks it against the release's `sha256`, and installs it with `makepkg -si` as `pacpad-bin`, so pacman tracks it and `sudo pacman -R pacpad-bin` removes it. Run it as your normal user; it asks for `sudo` only to install. It needs `base-devel` (`sudo pacman -S --needed base-devel`).

| Option | What it does |
|---|---|
| `--version v0.1.0` | Install that release instead of the latest |
| `--source` | Build the release from source (package `pacpad`; pulls in `rust` to build) |
| `--git` | Build the current `main` branch (package `pacpad-git`) |
| `--local` | Skip pacman and put the binary in `~/.local/bin` (`--prefix DIR` for `DIR/bin`) |
| `--uninstall` | Remove whichever pacpad package or local binary is installed |

Pass options after `bash -s --`, for example `curl -fsSL .../install.sh | bash -s -- --git`.

### Updating pacpad

When pacpad was installed by `install.sh` (the `pacpad-bin` package, or `--local`), it checks GitHub for a newer release on launch, at most once a day, on a background thread. If one is out, the top bar shows `pacpad vX.Y.Z  U  update`. Press `U` to confirm and pacpad runs its bundled `install.sh --version vX.Y.Z` in the overlay: it downloads the binary, checks the sha256, and installs it with `makepkg`/`pacman -U`. Restart pacpad afterwards. The `pacpad` and `pacpad-git` packages, `cargo` builds and checkouts never check; update those the way you built them. Turn the check off with `update_check = false` or `--no-update-check`.

### Build from a checkout

Requires **Rust ≥ 1.88** (`edition = "2021"`):

```bash
git clone https://github.com/ric-v/pacpad && cd pacpad
scripts/build.sh            # release build + dist/pacpad-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz and .sha256
scripts/build.sh --pkg      # ...and an Arch package, dist/pacpad-bin-X.Y.Z-1-x86_64.pkg.tar.zst
scripts/build.sh --install  # ...and install it with pacman -U
```

Add `--test` to run the test suite first. Plain `cargo build --release` works too.

<details>
<summary>PKGBUILDs &amp; release workflow (not on AUR yet)</summary>

`packaging/` holds three PKGBUILDs, each usable with `makepkg -si` from its folder:

- `pacpad` builds a tagged release from source.
- `pacpad-bin` repackages the release's prebuilt binary.
- `pacpad-git` builds the latest `main`, with a version generated from `git describe`.

Pushing a `v*` tag runs `.github/workflows/release.yml`, which runs the tests, builds with `scripts/build.sh`, and attaches the tarball and its `sha256` to a GitHub release. After a release, bump `pkgver` in `pacpad` and `pacpad-bin`, run `updpkgsums`, then `makepkg --printsrcinfo > .SRCINFO`.

Every push runs `.github/workflows/ci.yml` (`fmt`, `clippy`, tests on Rust 1.88 and stable).

</details>

---

## Website

Live at **[ric-v.github.io/pacpad](https://ric-v.github.io/pacpad/)** — plain HTML, CSS, and JS in [`site/`](site/) with a playable TUI demo and interactive repo shell.

```bash
python3 -m http.server -d site   # preview at http://localhost:8000
```

---

<div align="center">

<sub><b>ᗧ · · · ●</b> &nbsp; Apache-2.0 · <a href="LICENSE">LICENSE</a> · <a href="https://ric-v.github.io/pacpad/">Live Demo</a> · <a href="https://github.com/ric-v/pacpad/issues">Issues</a></sub>

</div>
