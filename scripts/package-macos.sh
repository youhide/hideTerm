#!/usr/bin/env bash
# Packages macOS release builds as hideTerm.app in a .dmg in dist/: one
# universal binary from the Apple silicon and Intel builds.
#
# With a Developer ID Application certificate in the keychain, the app and
# the .dmg are signed with it; with an App Store Connect API key in
# NOTARY_KEY, NOTARY_KEY_ID and NOTARY_ISSUER, both are notarized and the
# tickets stapled, so macOS opens them without a warning, even offline.
# Without them the app is signed ad hoc, which is enough to run it here.
# Usage: scripts/package-macos.sh VERSION
set -euo pipefail

version=$1
mkdir -p dist
stage=$(mktemp -d)
app=$stage/hideTerm.app
dmg=dist/hideTerm-$version-macos-universal.dmg
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/hideterm" \
    target/aarch64-apple-darwin/release/hideterm \
    target/x86_64-apple-darwin/release/hideterm
cp assets/icons/hideterm.icns "$app/Contents/Resources/hideterm.icns"
sed "s/@VERSION@/$version/g" assets/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

identity=${SIGN_IDENTITY:-$(security find-identity -v -p codesigning \
    | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)}
notarize() {
    xcrun notarytool submit "$1" --wait \
        --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER"
}

if [[ -n $identity ]]; then
    echo "Signing with $identity"
    # The hardened runtime is what notarization asks for.
    codesign --force --options runtime --timestamp --sign "$identity" "$app"
    codesign --verify --strict --verbose=2 "$app"
else
    echo "No Developer ID certificate: signing ad hoc, for this Mac only"
    codesign --force --sign - "$app"
fi

notary=false
if [[ -n $identity && -n ${NOTARY_KEY:-} && -n ${NOTARY_KEY_ID:-} && -n ${NOTARY_ISSUER:-} ]]; then
    notary=true
    # The app first, so its own ticket is stapled: it then opens offline
    # once copied out of the disk image.
    zip=$stage/hideTerm.zip
    ditto -c -k --keepParent "$app" "$zip"
    notarize "$zip"
    rm "$zip"
    xcrun stapler staple "$app"
fi

ln -s /Applications "$stage/Applications"
hdiutil create -volname hideTerm -srcfolder "$stage" -ov -format UDZO "$dmg"
rm -rf "$stage"

if [[ -n $identity ]]; then
    codesign --force --timestamp --sign "$identity" "$dmg"
fi
if $notary; then
    notarize "$dmg"
    xcrun stapler staple "$dmg"
    spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi
ls -l dist
