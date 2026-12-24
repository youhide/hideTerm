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

CI runs the same on Linux and Windows only: a macOS runner costs ten times a
Linux one, so macOS is checked on the development Mac, before pushing.
`unsafe_code` is denied in the workspace; only `crates/hideterm-ui/src/macos.rs`
allows it.

## Releasing

1. Bump `version` in the root `Cargo.toml`, run the checks, commit, push.
   `docs/releases/VERSION.md` says what is new, for the people who use
   hideTerm: what they notice, by system, in plain words. It becomes the
   release's page, which **What's New** in the app opens. Add to the next
   version's file in the same work as the change.
2. On the Mac, run `scripts/release.sh`, in the background: it takes longer
   than a foreground command may. The agent's own shell can sign: the
   certificate is in a keychain of its own, which every zsh opens, so nobody
   types a password. If `codesign` fails there with
   `errSecInternalComponent`, the keychain is locked: run the script in the
   Terminal panel after the owner runs `security unlock-keychain`. It
   builds the universal macOS app (Apple silicon and Intel in one binary),
   signs it with "Developer ID Application: Youri Mattar (637ZH9X5Q3)",
   notarizes and staples the app and the `.dmg`, puts it in a draft release
   and pushes the tag `vX.Y.Z`. The notary key is the team's App Store
   Connect API key, named in `scripts/release.env` (kept out of git); never
   use another project's notary profile or key.
3. The tag runs the Release workflow: it builds Linux and Windows, adds them
   to the draft with unversioned copies and `SHA256SUMS` (fifteen files), and
   publishes it, so `releases/latest/download/…` always serves the newest.
   The website and the Homebrew cask download those.
4. The `update.yml` workflow in `youhide/homebrew-tap` moves the cask
   (`Casks/hideterm.rb`) to the new version on its own, within six hours.
   Do not run it by hand: the owner chose that schedule.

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
- On macOS the hotkey window is `WindowKind::PopUp`, a non-activating
  `NSPanel`: it takes the keys without activating hideTerm. Activating the
  app (`cx.activate`) brings its other windows along and makes them flicker.
- `cx.window_stack()` is `None` on X11; fall back to `cx.windows()`.
- Global action handlers run only when no window handles the action.
- Close windows with `crate::close_window`, never `Window::remove_window`:
  on a Mac with a Touch Bar, AppKit still watches the freed view of the
  focused window and throws, which ends the app. Only an Intel MacBook Pro
  shows it; the development Mac is one. `close_window` orders the window
  out and removes it 100 ms later.
- The hotkey panel has `canHide` off, so it can show while hideTerm is
  hidden (Cmd-H) without the other windows. When it goes away with the app
  hidden, AppKit unhides the app; `macos::put_away` hides it again.
- A window that handles a key must `cx.stop_propagation()`, or macOS hands
  the same key to the other windows' menus (Cmd-W in Settings closed a pane).

## Testing the UI

On a Mac, run `cargo run -p hideterm-ui` and try the change by hand. No
workflow drives the UI: macOS is tried on the Mac, before pushing.

## Actions minutes

Keep the workflows cheap. CI runs only when `crates/`, the manifests or
`ci.yml` change, on Linux and Windows. Benchmarks run only by hand. Nothing
runs on a macOS runner: the macOS app is built on the Mac, by
`scripts/release.sh`. Do not add a macOS job to any workflow.

## Not verified yet

- Joining tabs from two windows on macOS (tearing out is tested).
- Several monitors: window placement and tab dragging across displays.
- The blur radius against a real wallpaper.
- Inline IMEs for Japanese or Chinese on a real input method.

## Next

See `docs/ROADMAP.md`. Open items: Windows code signing, accessibility, collapsing command blocks, SSH
domains. Plugins (WASM) and an optional AI helper are in the backlog, to be
planned before any code.
