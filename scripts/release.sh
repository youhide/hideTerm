#!/usr/bin/env bash
# Publishes the version in Cargo.toml. Run it on a Mac, from main, once the
# version bump is pushed: it builds the macOS app here, puts it in a draft
# release and pushes the tag. The Release workflow then builds the Linux and
# Windows packages on GitHub, adds them and publishes the release.
#
# The macOS app is built here because a macOS runner costs ten times a Linux
# one. Usage: scripts/release.sh
set -euo pipefail
cd "$(dirname "$0")/.."

fail() {
    echo "release: $*" >&2
    exit 1
}

[[ $(uname -s) == Darwin ]] || fail "run this on a Mac: it builds the macOS app"
version=$(cargo metadata --no-deps --format-version 1 \
    | jq -r '.packages[] | select(.name == "hideterm-ui") | .version')
tag=v$version

[[ -z $(git status --porcelain) ]] || fail "commit or stash your changes first"
[[ $(git branch --show-current) == main ]] || fail "release from main"
git fetch -q origin main
[[ $(git rev-parse HEAD) == $(git rev-parse origin/main) ]] \
    || fail "push main first, so the tag is on a commit GitHub has"
if git ls-remote --exit-code --tags origin "refs/tags/$tag" >/dev/null; then
    fail "$tag exists already: bump the version in Cargo.toml"
fi

rustup target add aarch64-apple-darwin x86_64-apple-darwin
cargo build --release -p hideterm-ui --target aarch64-apple-darwin
cargo build --release -p hideterm-ui --target x86_64-apple-darwin
rm -rf dist
scripts/package-macos.sh "$version"

# A leftover draft from a run that stopped halfway.
gh release delete "$tag" --yes 2>/dev/null || true
prerelease=""
[[ $version == *-* ]] && prerelease="--prerelease"
gh release create "$tag" "dist/hideTerm-$version-macos-universal.dmg" \
    --draft $prerelease \
    --title "hideTerm $version" \
    --generate-notes \
    --target "$(git rev-parse HEAD)"

git tag "$tag"
git push origin "refs/tags/$tag"
echo
echo "Pushed $tag. The Release workflow adds the Linux and Windows packages and"
echo "publishes the release: gh run watch \$(gh run list -w release.yml -L 1 --json databaseId -q '.[0].databaseId')"
