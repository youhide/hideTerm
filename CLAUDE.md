# hideTerm: notes for Claude

An iTerm2-style terminal in Rust on GPUI 0.3, for macOS, Windows and Linux.
Read `docs/ARCHITECTURE.md`, `docs/ROADMAP.md` and `docs/CONFIGURATION.md`
before changing anything large.

## The owner's rules

- Commit and push straight to `main`. No pull requests.
- Never sign anything as Claude: no `Co-Authored-By`, no session links, no
  attribution in commits, tags, releases or comments.
- Commit as the owner (the identity already configured in git).
- Everything in the repository is in English: code, docs, commit messages.
  Talk to the owner in Brazilian Portuguese.
- Use the latest version of every dependency and action: check with
  `cargo search` or the action's tags before adding one.
- Decide what comes next yourself and keep going; do not hand the owner a
  menu of options.
- The bar for UX is "better than iTerm2".

## Checks before every push

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same on Linux, macOS and Windows. `unsafe_code` is denied in the
workspace; only `crates/hideterm-ui/src/macos.rs` allows it.

## Releasing

1. Bump `version` in the root `Cargo.toml`, commit, push, wait for CI.
2. Run the Release workflow with `publish` checked (Actions → Release →
   Run workflow). It tags the commit and publishes the release with nine
   files: versioned and unversioned copies, so `releases/latest/download/…`
   always serves the newest. The website and the Homebrew cask download those.
3. Do not push to `main` while the release runs: the tag is refused when the
   workflows on `main` differ from those in the tagged commit.
4. Run the `update.yml` workflow in `youhide/homebrew-tap` to move the cask
   (`Casks/hideterm.rb`) to the new version. It also runs hourly.

The owner uses hideTerm daily through the cask, and their config lives in
their dotfiles (`files/hideterm/config.toml`, linked to `~/.config/hideterm`).

## GPUI facts learned the hard way

- macOS draws no text unless `gpui_platform` has the `font-kit` feature.
- `cx.on_focus` did not fire reliably; the workspace hands the keyboard back
  to the active pane from `render` with `cx.defer_in`.
- `Window` has an inherent `window_handle()`: call the raw-window-handle one
  as `HasWindowHandle::window_handle(window)`.
- `WindowOptions::app_owns_titlebar_drag` must be on with tabs in the title
  bar, or AppKit holds the first click back (tab icons needed two presses).
- The built-in macOS blur radius is huge; hideTerm sets its own with
  `CGSSetWindowBackgroundBlurRadius` (`macos.rs`), as iTerm2 does.
- `Application::on_reopen` (Dock click) is only called with no window open.
- `cx.window_stack()` is `None` on X11; fall back to `cx.windows()`.
- Global action handlers run only when no window handles the action.

## Testing the UI

On a Mac, run `cargo run -p hideterm-ui` and try the change by hand. The
`Screenshots` workflow also drives the app on real macOS and Windows runners
(it drags a tab out by its icon, and reopens a window with the hotkey window
set up); its pictures are kept for three days.

## Not verified yet

- Joining tabs from two windows on macOS (tearing out is tested).
- Several monitors: window placement and tab dragging across displays.
- The blur radius against a real wallpaper.
- Inline IMEs for Japanese or Chinese on a real input method.

## Next

See `docs/ROADMAP.md`. Open items: signing and notarizing the macOS app,
an MSI and an AppImage, accessibility, collapsing command blocks, SSH
domains. Plugins (WASM) and an optional AI helper are in the backlog, to be
planned before any code.
