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

## Upgrading GPUI

GPUI is pinned to an exact version because its API changes between releases.
To upgrade, make a commit with only the upgrade and the fixes it requires, and
run the app on all three platforms first.
