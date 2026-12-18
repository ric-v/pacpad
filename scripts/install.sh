#!/usr/bin/env bash
# Install pacpad on Arch Linux (and Arch-based distros such as Omarchy,
# EndeavourOS, Manjaro, CachyOS).
#
#   curl -fsSL https://raw.githubusercontent.com/ric-v/pacpad/main/scripts/install.sh | bash
#
# By default it installs the prebuilt binary from the latest GitHub release
# as a pacman package (pacpad-bin), so `pacman -R pacpad-bin` removes it.
#
# Options:
#   --version vX.Y.Z  install that release instead of the latest
#   --source          build the release from source (package: pacpad)
#   --git             build the current main branch (package: pacpad-git)
#   --local           skip pacman: put the binary in ~/.local/bin (or --prefix)
#   --prefix DIR      with --local, install to DIR/bin instead
#   --uninstall       remove whichever pacpad package or local binary is installed
#   -h, --help        show this help
set -euo pipefail

repo=ric-v/pacpad
gh_url="${PACPAD_GH_URL:-https://github.com/$repo}"
raw_url="${PACPAD_RAW_URL:-https://raw.githubusercontent.com/$repo}"

if [ -t 2 ]; then c_say='\033[1;33m' c_err='\033[1;31m' c_off='\033[0m'; else c_say='' c_err='' c_off=''; fi
say() { printf "${c_say}::${c_off} %s\n" "$*" >&2; }
die() { printf "${c_err}error:${c_off} %s\n" "$*" >&2; exit 1; }
usage() {
  cat <<'USAGE'
Install pacpad on Arch Linux and Arch-based distros.

Usage: install.sh [options]

  (no options)      install the latest release's prebuilt binary as the pacpad-bin package
  --version vX.Y.Z  install that release instead of the latest
  --source          build the release from source (package: pacpad)
  --git             build the current main branch (package: pacpad-git)
  --local           skip pacman: put the binary in ~/.local/bin (or --prefix)
  --prefix DIR      with --local, install to DIR/bin instead
  --uninstall       remove whichever pacpad package or local binary is installed
  -h, --help        show this help
USAGE
}

version=""
mode=bin
local_install=0
prefix="$HOME/.local"
uninstall=0
while [ $# -gt 0 ]; do
  case "$1" in
    --version) [ $# -ge 2 ] || die "--version needs a value"; version="v${2#v}"; shift ;;
    --version=*) version="v${1#--version=}"; version="v${version#vv}" ;;
    --source) mode=source ;;
    --git) mode=git ;;
    --local) local_install=1 ;;
    --prefix) [ $# -ge 2 ] || die "--prefix needs a value"; prefix="$2"; local_install=1; shift ;;
    --prefix=*) prefix="${1#--prefix=}"; local_install=1 ;;
    --uninstall) uninstall=1 ;;
    -h|--help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
  shift
done

need() { command -v "$1" >/dev/null 2>&1 || die "$1 is required${2:+ ($2)}"; }

if [ "$uninstall" = 1 ]; then
  removed=0
  # `pacman -Q pacpad` would also match pacpad-bin through provides,
  # so compare against the exact installed package names.
  installed=$(command -v pacman >/dev/null && pacman -Qq 2>/dev/null || true)
  for pkg in pacpad pacpad-bin pacpad-git; do
    if grep -qx "$pkg" <<<"$installed"; then
      say "removing package $pkg"
      sudo pacman -R --noconfirm "$pkg"
      removed=1
    fi
  done
  if [ -f "$prefix/bin/pacpad" ]; then
    say "removing $prefix/bin/pacpad"
    rm -f "$prefix/bin/pacpad"
    removed=1
  fi
  data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
  for f in "$data_home/icons/hicolor/scalable/apps/pacpad.svg" \
           "$data_home/applications/pacpad.desktop"; do
    if [ -f "$f" ]; then
      say "removing $f"
      rm -f "$f"
      removed=1
    fi
  done
  [ "$removed" = 1 ] || say "pacpad is not installed"
  exit 0
fi

need curl
if [ "$local_install" = 0 ]; then
  need pacman "pacpad manages pacman packages, so it needs an Arch-based system; use --local to just drop the binary"
  need makepkg "sudo pacman -S --needed base-devel"
  [ "$(id -u)" != 0 ] || die "run this as your normal user; makepkg refuses root and sudo is used where needed"
fi

case "$(uname -m)" in
  x86_64) arch=x86_64 ;;
  aarch64) arch=aarch64 ;;
  *) die "unsupported architecture: $(uname -m)" ;;
esac
if [ "$mode" = bin ] && [ "$arch" != x86_64 ]; then
  say "no prebuilt binary for $arch; building from source instead"
  mode=source
fi
if [ "$local_install" = 1 ] && [ "$mode" != bin ]; then
  die "--local installs the prebuilt binary only; drop --source/--git, or clone the repo and run scripts/build.sh"
fi

latest_version() {
  # /releases/latest redirects to /releases/tag/vX.Y.Z; no API token needed.
  local url
  url=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$gh_url/releases/latest") || return 1
  case "$url" in
    */releases/tag/v*) echo "${url##*/}" ;;
    *) return 1 ;;
  esac
}

if [ "$mode" != git ] && [ -z "$version" ]; then
  version=$(latest_version) || die "no pacpad release is published yet; use --git to build the main branch"
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"

asset="pacpad-${version}-x86_64-unknown-linux-gnu.tar.gz"

fetch_release() {
  say "downloading pacpad $version"
  curl -fSL --progress-bar -o "$asset" "$gh_url/releases/download/$version/$asset" \
    || die "could not download $asset (does release $version exist?)"
  curl -fsSL -o "$asset.sha256" "$gh_url/releases/download/$version/$asset.sha256" \
    || die "could not download $asset.sha256"
  sha256sum -c "$asset.sha256" >/dev/null || die "checksum mismatch for $asset"
  say "checksum ok"
}

if [ "$local_install" = 1 ]; then
  fetch_release
  tar xzf "$asset"
  install -Dm755 "${asset%.tar.gz}/pacpad" "$prefix/bin/pacpad"
  say "installed $prefix/bin/pacpad"
  data_home="${XDG_DATA_HOME:-$HOME/.local/share}"
  asset_dir="${asset%.tar.gz}"
  icon_ok=1
  if [ -f "$asset_dir/assets/pacpad.svg" ] && [ -f "$asset_dir/assets/pacpad.desktop" ]; then
    install -Dm644 "$asset_dir/assets/pacpad.svg" \
      "$data_home/icons/hicolor/scalable/apps/pacpad.svg" || icon_ok=0
    install -Dm644 "$asset_dir/assets/pacpad.desktop" \
      "$data_home/applications/pacpad.desktop" || icon_ok=0
  else
    # Older release tarballs predate assets/; the freshly installed
    # binary carries both files embedded.
    "$prefix/bin/pacpad" desktop install >/dev/null 2>&1 || icon_ok=0
  fi
  if [ "$icon_ok" = 1 ]; then
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
      gtk-update-icon-cache -q -t -f "$data_home/icons/hicolor" >/dev/null 2>&1 || true
    fi
    say "installed icon and desktop entry under $data_home"
  else
    say "warning: could not install icon and desktop entry"
  fi
  case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) say "add $prefix/bin to your PATH to run pacpad" ;;
  esac
  exit 0
fi

case "$mode" in
  bin) pkgdir=pacpad-bin; ref=$version ;;
  source) pkgdir=pacpad; ref=$version ;;
  git) pkgdir=pacpad-git; ref=main ;;
esac

say "fetching packaging/$pkgdir/PKGBUILD ($ref)"
curl -fsSL -o PKGBUILD "$raw_url/$ref/packaging/$pkgdir/PKGBUILD" \
  || die "could not fetch the PKGBUILD for $ref"

if [ "$mode" != git ]; then
  # Pin the PKGBUILD to the release being installed.
  sed -i -e "s/^pkgver=.*/pkgver=${version#v}/" -e "s/^pkgrel=.*/pkgrel=1/" PKGBUILD
fi
if [ "$mode" = bin ]; then
  # Fill in the checksum published with the release so makepkg verifies it.
  fetch_release
  sha=$(cut -d' ' -f1 "$asset.sha256")
  sed -i "s/^sha256sums_x86_64=.*/sha256sums_x86_64=('$sha')/" PKGBUILD
  cp "$asset" "pacpad-${version#v}-x86_64.tar.gz"
fi

if [ "$mode" != bin ]; then
  need git
  say "makepkg will install rust/cargo as a build dependency if needed"
fi

say "building and installing with makepkg"
makepkg -si --syncdeps --needed --noconfirm
say "done: run pacpad"
