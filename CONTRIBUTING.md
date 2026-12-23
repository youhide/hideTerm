# Contributing

## Setting up

Install Rust with [rustup](https://rustup.rs). `rust-toolchain.toml` selects the
latest stable release, with `rustfmt` and `clippy`.

### Linux

GPUI needs a few system libraries. On Debian and Ubuntu:

```bash
sudo apt-get install -y libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev libvulkan1
```

### macOS

```bash
xcode-select --install
```

### Windows

Install the [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
with the "Desktop development with C++" workload.

## Before you push

CI runs exactly this on all three platforms:

```bash
cargo fmt --all --check
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

### Snapshots

`hideterm-core/tests/snapshots.rs` records what the screen looks like after
typical program output. When a change alters a snapshot on purpose, review
and accept the new one with [`cargo-insta`](https://insta.rs):

```bash
cargo insta review
```

### Fuzzing

`hideterm-core/tests/robustness.rs` throws random input at the terminal. It
runs 256 cases per property in CI; run it longer before touching the parser:

```bash
PROPTEST_CASES=30000 cargo test -p hideterm-core --release --test robustness
```

### Benchmarks

The Benchmarks workflow, run by hand, reports the parser's throughput and the
input latency in its summary. To measure locally, and to compare a change
against the last run:

```bash
cargo bench -p hideterm-core
```

To profile, `examples/feed.rs` feeds a file to a terminal, which suits
`valgrind --tool=callgrind` or `perf`:

```bash
cargo run --release -p hideterm-core --example feed -- some-output.txt
```

### Input latency

With `RUST_LOG=hideterm::latency=debug`, hideTerm logs how long each key
takes to come back on screen: from sending it to the program to the first
frame drawn after the program answers.

```bash
RUST_LOG=hideterm::latency=debug cargo run --release -p hideterm-ui
```

## Code rules

- **Crate boundaries** (see [ARCHITECTURE.md](docs/ARCHITECTURE.md)):
  `hideterm-core` does no I/O and has no GUI dependency; `hideterm-mux` has no
  GUI dependency.
- **Tests come with the code.** New behavior in `hideterm-core` comes with a
  "bytes in, screen out" test.
- **Big decisions get an ADR.** A new core dependency, a change to crate
  boundaries or to a file format: write an [ADR](docs/adr/README.md).
- **`TODO(Mn)`** marks work planned for milestone `Mn` of the [roadmap](docs/ROADMAP.md).
- **Everything in English:** code, comments, docs and commit messages.
- **Licenses:** only dependencies compatible with MIT/Apache-2.0. Never copy GPL
  code (see [ADR 0005](docs/adr/0005-mit-or-apache-license.md)).

## Releasing

1. Set the new version in `Cargo.toml` (`[workspace.package] version`) and
   commit it.
2. Tag the commit with the same version and push the tag:
   `git tag v0.1.0 && git push origin v0.1.0`. Or, without pushing a tag,
   run the release workflow by hand on `main` with **publish** checked: it
   tags the commit itself.

The [release workflow](.github/workflows/release.yml) then builds and
publishes a GitHub release with:

| System | Package |
|---|---|
| macOS | `hideTerm-<version>-macos-universal.dmg`: the app for Apple silicon and Intel |
| Windows | `hideTerm-<version>-windows-x86_64-setup.exe`, the installer (Inno Setup, `assets/windows/hideterm.iss`), and `hideterm-<version>-windows-x86_64.zip` with `hideterm.exe` alone |
| Linux | `hideterm_<version>_amd64.deb`, `hideterm-<version>-1.x86_64.rpm`, `hideTerm-<version>-x86_64.AppImage`, and a `.tar.gz` to unpack into `~/.local` or `/usr/local` |

and a `SHA256SUMS` file. A tag with a hyphen (`v0.2.0-beta.1`) makes a
pre-release. Running the workflow by hand builds the Linux and Windows
packages as artifacts of the run, without publishing anything; `scripts/package-linux.sh`
and `scripts/package-macos.sh` do the packaging and run locally too.

`scripts/package-macos.sh` signs the app with a Developer ID Application
certificate when the keychain has one, and notarizes it when `NOTARY_KEY`,
`NOTARY_KEY_ID` and `NOTARY_ISSUER` name an App Store Connect API key;
otherwise it signs ad hoc, which runs on the Mac that built it.

## Upgrading GPUI

GPUI is pinned to an exact version because its API changes between releases.
To upgrade, make a commit with only the upgrade and the fixes it requires, and
run the app on all three platforms first.
