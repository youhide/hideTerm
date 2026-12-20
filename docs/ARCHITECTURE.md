# Architecture

This document describes how hideTerm is organized. It changes together with the
code: if a change contradicts something here, update this file in the same
commit. Major decisions, and the reasons for them, live in the [ADRs](adr/README.md).

## Core principle

**The terminal core knows nothing about windows, GPUs or processes.** It takes
bytes in and maintains a grid of cells. Everything platform-specific lives
around it.

This buys three things:

- **Fast, deterministic tests.** Every test is "send these bytes, check this
  screen", with no window to open and no process to start.
- **A replaceable UI.** GPUI is still pre-1.0. If it stops serving us, only the
  UI crate has to be rewritten.
- **Portability.** The same core can serve a headless mode, a multiplexer server
  (like tmux) or benchmarks.

## Designed for what comes next

Some goals in the [roadmap](ROADMAP.md) shape the architecture today, even
though they are implemented later:

- **Persistent sessions (M5):** shells must survive closing the window. So
  `hideterm-mux` talks to the UI through **commands and events** (open a tab,
  write bytes, "the screen changed"), not through loosely shared state. Later,
  the mux can move into a separate process and the UI can talk to it over a
  socket without rewriting either side.
- **Fluidity:** the reader thread never waits for the UI, and the UI never waits
  for the reader. The UI draws from a snapshot of the screen, at most once per
  frame.
- **Customization:** colors, fonts and spacing come from a theme or profile,
  never from constants in the drawing code. `hideterm-config` turns the file
  into settings; the UI resolves them per pane (profile, light or dark
  appearance, font zoom) and pushes them to the views when anything changes.

## Crates

```mermaid
graph TD
    ui["hideterm-ui<br/><i>hideterm binary</i><br/>windows, tabs, drawing, keyboard"]
    config["hideterm-config<br/>profiles, themes, key bindings"]
    mux["hideterm-mux<br/>sessions, tabs, panes, PTYs"]
    core["hideterm-core<br/>VT parser, grid, cursor"]
    gpui(["gpui"])
    pty(["portable-pty"])
    vte(["vte"])

    ui --> config
    ui --> mux
    ui --> core
    config --> core
    ui --> gpui
    mux --> core
    mux --> pty
    core --> vte
```

| Crate | Responsibility | May depend on |
|---|---|---|
| `hideterm-core` | Interprets program output (VT/ANSI sequences) and maintains the grid, cursor, scrollback and terminal modes. | `vte`, `image`. No threads or GUI; no I/O but the image files kitty's protocol names. |
| `hideterm-mux` | `Pane`: a process in a PTY plus its `Terminal`. `Layout`: how a tab's panes split its area, with focus, resizing, zoom and finding the neighbor in a direction. Shell integration: loading the scripts in `shell-integration/` into bash, zsh and fish. | `hideterm-core`, `portable-pty`. No GUI. |
| `hideterm-config` | Reads `config.toml`: profiles, themes (built-in, TOML and `.itermcolors`) and key bindings, and reloads them when the files change. | `hideterm-core` (for colors), `serde`, `toml`, `notify`. No GUI. |
| `hideterm-ui` | The application: windows (`Workspace`: tabs, splits, tab bar), grid drawing (`TerminalView`), keyboard, mouse, commands and key bindings, the command palette, the settings window, menus. | All of the above, plus `gpui`. |

Do not create crates before there is code for them. Split one out when the
boundary is already clear inside an existing crate.

## Data flow

```mermaid
sequenceDiagram
    participant K as Keyboard (GPUI)
    participant UI as hideterm-ui
    participant P as PTY (hideterm-mux)
    participant S as Shell
    participant R as Reader thread
    participant C as hideterm-core

    K->>UI: key pressed
    UI->>P: bytes (e.g. "ls\r", "\x1b[A")
    P->>S: stdin
    S->>R: stdout/stderr
    R->>C: Terminal::advance(bytes)
    C-->>UI: grid changed (notify)
    UI->>UI: draw on the next frame
```

**Input:** `hideterm-ui` translates special keys into the sequences the
program expects (e.g. the up arrow becomes `ESC [ A`, Ctrl+C becomes `0x03`,
Alt/Meta prefixes `ESC`) and writes them to the PTY. Plain text takes another
road: it comes through the platform's text input (GPUI's input handler), so
dead keys and input methods for Japanese, Chinese or Korean compose it first.
Text still being composed is drawn at the cursor; only the finished text
reaches the program. Pasted text and mouse events are encoded by
`hideterm-core` (`Terminal::paste_bytes`, `Terminal::mouse_report`), since
the encoding depends on modes the program set.

**Output:** every PTY has a thread that reads the process output and hands it
to `hideterm-core`'s `Terminal`. The UI is notified and redraws on the next
frame, once, however many bytes arrived in between.

**Answers:** some output is a question, such as "where is the cursor?"
(`ESC [ 6 n`). The `Terminal` queues the answer, and whoever feeds it bytes
must collect it with `Terminal::take_responses` and write it back to the PTY.
Windows' ConPTY may wait for that answer before it sends any output.

## Threads

- **Main thread:** GPUI's event loop. Keyboard, mouse and drawing.
- **One reader thread per pane:** blocks on `read()`, feeds the `Terminal`,
  writes answers to queries back to the PTY, and reports `PaneEvent::Changed`.
- **One waiter thread per pane:** waits for the process and reports
  `PaneEvent::Exited`.

No async runtime in the mux: reading a PTY is blocking by nature, and plain
threads are easier to reason about. The `Terminal` sits behind a mutex shared
by the reader and the UI, and the UI coalesces events into one redraw per
frame. See [ADR 0006](adr/0006-shared-screen-state.md).

## Performance

Targets, measured from M2 on:

- **Throughput:** `cat` of a large file must not freeze the UI. Parsing happens
  off the main thread and drawing is capped at once per frame.
- **Latency:** from key press to glyph on screen, on par with the fast
  terminals (Alacritty, Ghostty).

## Testing

- `hideterm-core`: "bytes in, screen out" unit tests. Later, snapshots with
  `insta`, parser fuzzing and `vttest`.
- `hideterm-mux`: integration tests that run real processes in a PTY on every
  platform (ConPTY on Windows).
- `hideterm-ui`: as little logic as possible; whatever can be tested without a
  window belongs in the other crates.

## References

Projects worth studying. Check licenses before copying any code.

- [Alacritty](https://github.com/alacritty/alacritty) (Apache-2.0): `vte` and `alacritty_terminal`.
- [WezTerm](https://github.com/wezterm/wezterm) (MIT): `portable-pty`, multiplexer, inline images.
- [Zed](https://github.com/zed-industries/zed): a terminal built on GPUI. **Its
  `terminal` and `terminal_view` crates are GPL-3.0**: fine to study, but copying
  code would force hideTerm to become GPL.
- [Ghostty](https://github.com/ghostty-org/ghostty) (MIT): excellent documentation on terminal behavior.
- [XTerm Control Sequences](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html): the reference for escape sequences.
