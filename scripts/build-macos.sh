#!/usr/bin/env bash
# Builds hideTerm for macOS as a release has it: with no path of the Mac that
# built it inside. Rust keeps the paths of source files for its error
# messages, and the shader library those of the shaders and the compiler.
# Usage: scripts/build-macos.sh [TARGET...]   (both processors by default)
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd -P)
root=$(dirname "$here")
cd "$root"
(($#)) || set -- aarch64-apple-darwin x86_64-apple-darwin

# Of two that match, the compiler takes the last. The encoded form, since a
# folder's name may have a space.
flags=(
    --remap-path-prefix "$HOME=/home"
    --remap-path-prefix "$root=/hideterm"
    --remap-path-prefix "${RUSTUP_HOME:-$HOME/.rustup}=/rustup"
    --remap-path-prefix "${CARGO_HOME:-$HOME/.cargo}=/cargo"
)
CARGO_ENCODED_RUSTFLAGS=$(IFS=$'\x1f'; echo "${flags[*]}")
export CARGO_ENCODED_RUSTFLAGS
# The oldest macOS the shaders run on, and so the app: as in Info.plist.
export MACOSX_DEPLOYMENT_TARGET=12.0
# An xcrun that keeps the paths out of the shader library.
export PATH=$here/build-macos:$PATH

for target in "$@"; do
    rustup target add "$target"
    # Cargo does not know which xcrun made a shader library it kept.
    cargo clean -q --release --target "$target" -p gpui_platform_apple
    cargo build --release --locked --target "$target" -p hideterm-ui
    library=$(find "target/$target/release/build" -path '*gpui_platform_apple*' -name shaders.metallib)
    scripts/check-shaders.sh "$(dirname "$library")"
    binary=target/$target/release/hideterm
    # Not in a pipe to grep -q: it would end strings early, and fail.
    found=$(strings -a "$binary" | grep -E '/Users/|/Volumes/' || true)
    if [[ -n $found ]]; then
        echo "build-macos: $binary has paths of this Mac inside:" >&2
        head -5 <<<"$found" >&2
        exit 1
    fi
done
