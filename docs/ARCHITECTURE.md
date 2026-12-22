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

- **Persistent sessions:** shells survive quitting the app. `hideterm-mux`
  talks to the UI through **commands and events** (open a pane, write bytes,
  "the screen changed"), so a pane can be a local PTY or a shell on the
  session server behind the same `Pane` type (see
  [Session server](#session-server)).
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

## Session server

With `[sessions] persistent` on (the default), the shells run in a separate
process: the same executable, started with `--session-server`, detached from
the app (its own process group on Unix; a detached process on Windows) so it
outlives it.

- **Socket:** a Unix socket in a directory only the user can enter
  (`$XDG_RUNTIME_DIR/hideterm/sessions.sock`, or `hideterm-<user>` in the
  temporary directory), or the named pipe `hideterm-sessions-<user>` on
  Windows. The first window that finds no server starts one.
- **Protocol** (`hideterm-mux/src/protocol.rs`): frames of
  `[length][kind][pane][body]`. Control frames carry JSON requests and replies
  (hello with a version check, spawn, attach, resize, kill, list, layouts);
  data frames carry raw input and output; a snapshot frame carries a pane's
  screen.
- **Screens:** the server keeps a `Terminal` per shell that follows its output.
  A window that attaches gets `Terminal::dump()`: the bytes that rebuild the
  screen, scrollback, modes, title, directory and command marks in a fresh
  `Terminal`. Then it gets the output as it comes.
- **Queries:** while a window shows a shell, that window's terminal answers
  the program's queries; while none does, the server's does.
- **Layouts:** each window keeps its tabs and splits on the server, as JSON,
  under a key of its own, whenever they change. At start, hideTerm reopens the
  windows whose layout no running hideTerm shows, and gathers shells no window
  claims into one more window.
- **Ends:** closing a pane, tab or window kills its shells and forgets the
  layout. Quitting, a crash or a restart for an update leaves both. The
  server ends after 30 seconds with no shell and no window.

The hotkey window and tmux tabs keep their panes in the app.

## Commands from other programs

`hideterm -e <program>` hands its command to the hideTerm already open
(`hideterm-mux/src/handoff.rs`): one line of JSON, answered by one byte, over
`app.sock` next to the session server's socket (the named pipe
`hideterm-app-<user>` on Windows). With nobody listening, the new process opens
as the app and runs the command itself. A hideTerm that finds the socket taken
waits for the other to quit, so the version started after an update takes over.
On macOS, files opened with hideTerm arrive through AppKit instead, and both end
in `hideterm-ui/src/open_command.rs`.

What runs is never saved: the session server keeps the running program, not its
command line, so nothing can start it a second time.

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
