#!/usr/bin/env bash
# Packages a Linux release build in dist/: a tarball, a .deb, an .rpm and an
# AppImage.
# Usage: scripts/package-linux.sh VERSION [ARCH]   (ARCH defaults to x86_64)
# Needs dpkg-deb, rpmbuild, and appimagetool (or APPIMAGETOOL naming it).
# APPIMAGE_RUNTIME names the AppImage runtime to use; without it, the tool
# fetches the newest.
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
install -Dm644 assets/fonts/LICENSE-DejaVu.txt "$root/share/doc/hideterm/LICENSE-DejaVu.txt"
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
 hideTerm is a fast, beautiful terminal drawn on the GPU, for macOS,
 Windows and Linux: tabs and splits, themes, shell integration, inline
 images, triggers, instant replay and tmux integration.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "dist/hideterm_${version}_${deb_arch}.deb" >/dev/null

# .rpm, for Fedora, openSUSE and the like: the same files under /usr. The
# libraries the binary links come out of it; Vulkan is opened at run time.
rpm_version=${version//-/\~}
rpmtop=$stage/rpm
mkdir -p "$rpmtop/SPECS"
cat > "$rpmtop/SPECS/hideterm.spec" <<SPEC
%global debug_package %{nil}
%global __os_install_post %{nil}
Name: hideterm
Version: $rpm_version
Release: 1
Summary: A fast, beautiful terminal
License: MIT OR Apache-2.0
URL: https://github.com/youhide/hideTerm
Requires: libvulkan.so.1()(64bit)

%description
hideTerm is a fast, beautiful terminal drawn on the GPU, for macOS,
Windows and Linux: tabs and splits, themes, shell integration, inline
images, triggers, instant replay and tmux integration.

%install
mkdir -p %{buildroot}/usr
cp -a $root/. %{buildroot}/usr/

%files
/usr/bin/hideterm
/usr/share/applications/hideterm.desktop
/usr/share/icons/hicolor/256x256/apps/hideterm.png
/usr/share/icons/hicolor/scalable/apps/hideterm.svg
%license /usr/share/doc/hideterm/LICENSE-MIT
%license /usr/share/doc/hideterm/LICENSE-APACHE
%license /usr/share/doc/hideterm/LICENSE-DejaVu.txt
SPEC
rpmbuild --quiet --define "_topdir $rpmtop" --define "_build_id_links none" \
    --target "$arch" -bb "$rpmtop/SPECS/hideterm.spec"
cp "$rpmtop"/RPMS/"$arch"/hideterm-*.rpm "dist/hideterm-$version-1.$arch.rpm"

# AppImage: one file that runs on most distributions. GPUI draws with the
# system's Vulkan, fonts and keyboard libraries, so those stay outside.
appdir=$stage/hideTerm.AppDir
install -Dm755 "$binary" "$appdir/usr/bin/hideterm"
cp -r "$root/share" "$appdir/usr/"
cp assets/linux/hideterm.desktop "$appdir/hideterm.desktop"
cp assets/icons/hideterm.png "$appdir/hideterm.png"
ln -s hideterm.png "$appdir/.DirIcon"
cat > "$appdir/AppRun" <<'APPRUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
exec "$here/usr/bin/hideterm" "$@"
APPRUN
chmod 755 "$appdir/AppRun"
ARCH=$arch "${APPIMAGETOOL:-appimagetool}" --no-appstream \
    ${APPIMAGE_RUNTIME:+--runtime-file "$APPIMAGE_RUNTIME"} "$appdir" \
    "dist/hideTerm-$version-$arch.AppImage" >/dev/null
rm -rf "$stage"
ls -l dist
