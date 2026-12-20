# 0006. Share the screen through a mutex, signal changes through a channel

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Two threads touch every pane's screen. The PTY reader thread feeds program
output into the `Terminal`; the UI thread reads the grid to draw it. Output can
arrive much faster than the screen refreshes (think `cat` of a large file),
and neither thread should wait long for the other.

## Decision

- The `Terminal` lives in an `Arc<Mutex<Terminal>>` owned by the `Pane`. The
  reader thread locks it to apply each chunk of output; the UI locks it while
  painting a frame. Each lock is held only for that work.
- The reader thread reports `PaneEvent`s (`Changed`, `Exited`) through a
  callback. The UI forwards them into an async channel and, on wake-up, drains
  every pending event before asking for a single redraw. So any amount of
  output between two frames costs one redraw.
- Process exit is detected by a separate thread that waits on the child,
  not by the end of the output: ConPTY keeps the output open after the
  process is gone.

## Alternatives considered

- **Double buffering (the reader publishes snapshots):** the UI never waits,
  but every change copies the grid. Worth it only if the lock shows up in
  profiles.
- **Message passing of grid diffs:** the cleanest fit for a future mux server,
  but far more machinery than M1 needs.

## Consequences

- Simple and correct today; easy to reason about.
- Under heavy output, the UI may briefly wait for the reader while it parses a
  64 KiB chunk. M2 measures this; if it matters, switch to snapshots behind the
  same `Pane::terminal()` API.
- When the mux moves into its own process (M5), `PaneEvent` already is the
  message the UI listens for; only the screen transfer needs a protocol.
