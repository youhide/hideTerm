#!/usr/bin/env bash
# Packages macOS release builds as hideTerm.app in a .dmg in dist/: one
# universal binary from the Apple silicon and Intel builds.
# Usage: scripts/package-macos.sh VERSION
set -euo pipefail

version=$1
mkdir -p dist
stage=$(mktemp -d)
app=$stage/hideTerm.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/hideterm" \
    target/aarch64-apple-darwin/release/hideterm \
    target/x86_64-apple-darwin/release/hideterm
cp assets/icons/hideterm.icns "$app/Contents/Resources/hideterm.icns"
sed "s/@VERSION@/$version/g" assets/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# Signed ad hoc, so Apple silicon runs it. A Developer ID signature and
# notarization need an Apple developer account.
codesign --force --deep --sign - "$app"

ln -s /Applications "$stage/Applications"
hdiutil create -volname hideTerm -srcfolder "$stage" -ov -format UDZO \
    "dist/hideTerm-$version-macos-universal.dmg"
rm -rf "$stage"
ls -l dist
