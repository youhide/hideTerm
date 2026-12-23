# Roadmap

Every milestone ends with something that works and can be used or tested on all
three platforms. Order matters more than dates.

The four pillars (see the [README](../README.md#why-hideterm)) decide what gets
in: **fluidity**, **complete everywhere**, **beautiful and
customizable**, and **modern**.

## M0: foundation ✅

- [x] Cargo workspace with `hideterm-core`, `hideterm-mux` and `hideterm-ui`.
- [x] Minimal core: text, CR, LF, BS, TAB, line wrapping and scrolling, with tests.
- [x] Cross-platform PTY, with a test that runs a real process.
- [x] GPUI window that draws the core's grid.
- [x] CI on Linux, macOS and Windows: formatting, clippy and tests.
- [x] Documentation: architecture, roadmap, ADRs and license.

## M1: "hello shell"

The first real terminal, still rough.

- [x] The window starts the default shell in a PTY and shows its output.
- [x] Keyboard: text, Enter, Backspace, Tab, arrows, Ctrl+letter, function keys.
- [x] Per-cell drawing, with a cursor.
- [x] Resizing the window resizes the PTY.
- [x] Cursor movement and erase sequences, enough for shell line editing and `clear`.
- [x] The window closes when the shell exits.
- [x] Decide how state is shared between threads ([ADR 0006](adr/0006-shared-screen-state.md)).
- [ ] Manual check on all three platforms (done on Linux).

## M2: a correct terminal

Enough to use `vim`, `htop`, `less` and `git` without surprises.

- [x] CSI sequences: insert and delete lines, scroll regions, save and restore the cursor,
      tab stops, repeat, soft and full reset.
- [x] Colors: 16, 256 and truecolor; bold, dim, italic, underline, inverse, hidden, strikethrough.
- [x] Alternate screen, scrollback and mouse-wheel scrolling.
- [x] Wide characters (CJK, emoji) and combining marks.
- [x] Emoji sequences drawn as one character: ZWJ (👩‍💻), skin tones (👍🏽) and flags (🇧🇷).
- [x] DEC line-drawing characters (borders in `tmux`, `htop`, `dialog`).
- [x] Modes: application cursor keys, cursor visibility and shape, autowrap, origin, insert.
- [x] Modes: bracketed paste and mouse reporting (1000, 1002, 1003, SGR 1006), used by the UI.
- [x] Mouse selection (drag, double-click word, triple-click line, Shift to select over
      mouse apps), copy on select, copy and paste shortcuts, middle-click paste.
- [x] Reflow lines on resize (the primary screen; full-screen apps redraw the alternate one).
- [x] IME (dead keys, Japanese, Chinese) and Option as Meta on macOS (off by default).
- [x] Synchronized output (mode 2026), curly and colored underlines, OSC 52 (clipboard).
- [x] Window title (OSC 0/2), palette queries and changes (OSC 4/10/11/12), reverse video (DECSCNM).
- [x] `vttest`: cursor movement, screen features, scroll regions, origin mode and renditions pass.
      132-column mode (DECCOLM) is not supported, as in xterm's default setup.
- [x] Snapshot tests of typical program output with `insta`.
- [x] Property-based fuzzing with `proptest`: random bytes and near-valid escape sequences,
      mixed with resizes, scrolling and selection, never panic or break invariants.
- [x] Parser throughput benchmarks with `criterion`, run by hand in the Benchmarks workflow.

## M3: everyday use

- [x] Tabs and splits (horizontal and vertical), with keyboard navigation,
      draggable dividers and pane zoom.
- [x] `hideterm-config` crate: TOML profiles with live reload.
- [x] Color themes, including importing `.itermcolors` files.
- [x] Configurable fonts, ligatures and fallback.
- [x] Configurable key bindings.
- [x] Command palette: every action searchable by name, plus themes and profiles.
- [x] Settings window: theme gallery, fonts with a live preview, profiles and
      shortcut recording, written to `config.toml` without losing its comments.
- [x] Smooth scrolling: the scrollback follows the trackpad pixel by pixel,
      and the wheel glides.
- [ ] 120 Hz frame pacing, checked on ProMotion and high-refresh displays.
- [x] Measure input latency (key press to the program's answer on screen).
- [x] Track input latency over time, in CI: a key through the PTY and back on the
      screen, reported with each push.
- [x] Background transparency and blur.
- [x] Vibrancy on macOS, Acrylic and Mica on Windows.
- [x] Adjustable padding and line spacing; light/dark themes that follow the system;
      blinking cursor; dimmed panes without focus.
- [x] Background picture, with how strongly it shows and how it fits.
- [x] Tabs in the title bar (macOS and Windows).
- [x] Animated cursor: it glides to where it goes as you type and edit.
- [x] Built-in theme gallery (Catppuccin, Dracula, Solarized, Tokyo Night...).

## M4: the power tools

- [x] Scrollback search: every match highlighted, older and newer, case
      sensitivity, and it keeps up while the program writes.
- [x] Hotkey window: a window that drops down with a global shortcut.
- [x] Shell integration (OSC 133): prompt marks colored by exit status,
      jumping between commands, copying the last command's output. Loaded
      into bash, zsh and fish without editing their startup files.
- [x] Triggers: a regex on the output fires a highlight, a notification or a command.
- [x] Links (OSC 8 and detected URLs): underlined while Cmd (Ctrl elsewhere)
      is held, opened with a click.
- [x] Inline images: OSC 1337, kitty and sixel.
- [x] System notifications: when a long command ends, when a program asks
  (OSC 9, OSC 777), on the bell; and a visual bell.
- [x] Semantic history: clicking a file path opens it in the editor.
- [x] Instant replay: go back in time and see the screen as it was.
- [x] tmux integration (`tmux -CC`): tmux windows and panes become native tabs and splits.
- [x] Preferences window, writing to the same TOML file (done in M3).
- [x] Tabs show what runs in them: the program's icon, a name that follows a
      template or is typed by hand, and a mark for new output or the bell.
- [x] New tabs and splits open in the current pane's directory (OSC 7, and
      the process's own directory on Linux).

## M5: modern

- [x] Blocks: each command and its output become one unit (copy only the output,
      rerun, see status and duration). Built on M4's OSC 133.
- [ ] Collapse a block's output to its command line.
- [x] Commands from other programs, in a new tab: `hideterm -e`, and scripts
      opened with hideTerm on macOS.
- [x] Persistent sessions: a session server process runs the shells, which
      survive quitting hideTerm, a crash or an update; the next start shows
      every window as it was (like tmux, without tmux). Closing a window still
      ends its shells. tmux tabs are not kept.
- [ ] Remote tabs over SSH using the same mux.
- [x] Kitty keyboard protocol: every flag, with presses, repeats and releases.
      Modifier keys alone and the keypad's own codes are not reported yet.
- [x] Quick select: select visible URLs, hashes and paths from the keyboard.
- [ ] Sandboxed WASM plugins.
- [ ] Accessibility: screen readers through AccessKit.

## M6: release

- [x] Releases on GitHub from a tag: a universal macOS `.dmg`, a Windows
  `.zip`, a Linux `.deb` and `.tar.gz`, with checksums.
- [x] macOS: signed with a Developer ID and notarized, tickets stapled to the
  app and the `.dmg`.
- [x] A Windows installer (per user, no administrator prompt), an AppImage
  and an `.rpm`.
- [ ] Windows code signing.
- [x] Auto-update: check the GitHub releases, download and replace in place,
  offer to restart.
- [ ] Performance: profile and optimize based on the M2 measurements.
- [x] Website on GitHub Pages (`site/`, published to the `gh-pages` branch).
- [x] User documentation on the website.

## Backlog

Ideas that need more thought before they get a milestone.

- AI, off by default: explain an error, suggest a command. Probably a plugin
  rather than part of the app, once plugins exist. It would work with the
  user's own Claude or OpenAI key, or a small local model downloaded on demand;
  nothing would leave the machine without consent.
