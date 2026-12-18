#!/usr/bin/env bash
# Build pacpad from this checkout.
#
#   scripts/build.sh              release build + dist/pacpad-vX.Y.Z-<target>.tar.gz (+ .sha256)
#   scripts/build.sh --pkg        ...and an Arch package in dist/ (needs makepkg)
#   scripts/build.sh --install    ...and install that package with pacman -U
#
# The tarball has the same name and layout as the one .github/workflows/release.yml
# attaches to a GitHub release, so packaging/pacpad-bin/PKGBUILD accepts either.
set -euo pipefail

usage() { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; }

make_pkg=0
install_pkg=0
run_tests=0
while [ $# -gt 0 ]; do
  case "$1" in
    --pkg) make_pkg=1 ;;
    --install) make_pkg=1; install_pkg=1 ;;
    --test) run_tests=1 ;;
    -h|--help) usage; echo "  --test        run cargo test --locked --release first"; exit 0 ;;
    *) echo "build.sh: unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"

command -v cargo >/dev/null || { echo "build.sh: cargo not found (sudo pacman -S rust, or install rustup)" >&2; exit 1; }

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
target=${TARGET:-$(rustc -vV | sed -n 's/^host: //p')}
name="pacpad-v${version}-${target}"
dist="$root/dist"

if [ "$run_tests" = 1 ]; then
  cargo test --locked --release
fi
cargo build --locked --release --target "$target"

rm -rf "${dist:?}/$name" "$dist/$name.tar.gz" "$dist/$name.tar.gz.sha256"
mkdir -p "$dist/$name/assets"
cp "target/$target/release/pacpad" LICENSE README.md "$dist/$name/"
cp assets/pacpad.svg assets/pacpad.desktop "$dist/$name/assets/"
(cd "$dist" && tar czf "$name.tar.gz" "$name" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
rm -rf "${dist:?}/$name"
echo "built  dist/$name.tar.gz"

[ "$make_pkg" = 1 ] || exit 0

command -v makepkg >/dev/null || { echo "build.sh: makepkg not found; --pkg and --install need Arch's pacman" >&2; exit 1; }
if [ "$(id -u)" = 0 ]; then
  echo "build.sh: makepkg refuses to run as root; run --pkg as your normal user" >&2
  exit 1
fi

case "$target" in
  x86_64-*) carch=x86_64 ;;
  aarch64-*) carch=aarch64 ;;
  *) echo "build.sh: no Arch package for target $target" >&2; exit 1 ;;
esac

# Package the binary we just built, using the same PKGBUILD as the
# pacpad-bin AUR package but pointed at the local tarball.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
sha=$(cut -d' ' -f1 "$dist/$name.tar.gz.sha256")
sed -e "s/^pkgver=.*/pkgver=${version}/" \
    -e "s/^pkgrel=.*/pkgrel=1/" \
    -e "s/^arch=.*/arch=('${carch}')/" \
    -e "s|^source_x86_64=.*|source=(\"${name}.tar.gz\")|" \
    -e "s/^sha256sums_x86_64=.*/sha256sums=('${sha}')/" \
    -e "s|cd \"\$_pkgname-v\$pkgver-x86_64-unknown-linux-gnu\"|cd \"${name}\"|" \
    packaging/pacpad-bin/PKGBUILD > "$work/PKGBUILD"
cp "$dist/$name.tar.gz" "$work/"

(cd "$work" && PKGDEST="$dist" makepkg -f --noconfirm)
pkg=$(cd "$work" && PKGDEST="$dist" makepkg --packagelist | head -n1)
echo "built  ${pkg#"$root"/}"

if [ "$install_pkg" = 1 ]; then
  sudo pacman -U --needed "$pkg"
fi
