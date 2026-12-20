#!/usr/bin/env bash
# Packages a Linux release build as a tarball and a .deb in dist/.
# Usage: scripts/package-linux.sh VERSION [ARCH]   (ARCH defaults to x86_64)
set -euo pipefail

version=$1
arch=${2:-x86_64}
case $arch in
    x86_64) deb_arch=amd64 ;;
    aarch64) deb_arch=arm64 ;;
    *) echo "unknown architecture: $arch" >&2; exit 1 ;;
esac
binary=${BINARY:-target/release/hideterm}
mkdir -p dist

# Tarball: a prefix to unpack into ~/.local or /usr/local.
name=hideterm-$version-linux-$arch
stage=$(mktemp -d)
root=$stage/$name
install -Dm755 "$binary" "$root/bin/hideterm"
install -Dm644 assets/linux/hideterm.desktop "$root/share/applications/hideterm.desktop"
install -Dm644 assets/icons/hideterm.png "$root/share/icons/hicolor/256x256/apps/hideterm.png"
install -Dm644 assets/icons/hideterm.svg "$root/share/icons/hicolor/scalable/apps/hideterm.svg"
install -Dm644 LICENSE-MIT "$root/share/doc/hideterm/LICENSE-MIT"
install -Dm644 LICENSE-APACHE "$root/share/doc/hideterm/LICENSE-APACHE"
tar -C "$stage" -czf "dist/$name.tar.gz" "$name"

# .deb: the same files under /usr.
deb=$stage/deb
mkdir -p "$deb/usr" "$deb/DEBIAN"
cp -r "$root"/. "$deb/usr/"
size=$(du -sk "$deb/usr" | cut -f1)
cat > "$deb/DEBIAN/control" <<CONTROL
Package: hideterm
Version: $version
Section: x11
Priority: optional
Architecture: $deb_arch
Installed-Size: $size
Depends: libc6, libfontconfig1, libfreetype6, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libx11-xcb1, libwayland-client0, libvulkan1
Maintainer: hideTerm contributors <noreply@github.com>
Homepage: https://github.com/youhide/hideTerm
Description: A fast, beautiful terminal
 hideTerm is a GPU-accelerated terminal in the spirit of iTerm2, for macOS,
 Windows and Linux: tabs and splits, themes, shell integration, inline
 images, triggers, instant replay and tmux integration.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "dist/hideterm_${version}_${deb_arch}.deb" >/dev/null
rm -rf "$stage"
ls -l dist
