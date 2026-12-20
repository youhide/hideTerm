# 0003. Our own VT core on top of `vte`

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

A terminal core has two parts: the *parser*, which splits program output into
text and control sequences, and the *state*, which applies those sequences to a
grid of cells.

## Decision

Use the [`vte`](https://crates.io/crates/vte) crate as the parser and write the
state (grid, cursor, scrollback, modes) in `hideterm-core`.

## Alternatives considered

- **All of `alacritty_terminal`:** would give a correct terminal much sooner
  (Zed uses it). But the features that set iTerm apart (inline images, prompt
  marks, triggers, per-line metadata) need control over the grid, and its model
  was not designed for them.
- **Our own parser:** `vte` already implements the DEC state machine correctly
  and is well tested. Nothing to gain by redoing it.
- **`termwiz` / `wezterm-term`:** support images, but are not published in a
  stable form for use outside WezTerm.

## Consequences

- M2 (a correct terminal) takes more work: every sequence is implemented here,
  with tests. `vttest` and the xterm documentation guide what is missing.
- We are free to shape the grid however the M4 features need.
- If M2 proves too slow, moving to `alacritty_terminal` remains possible,
  because `hideterm-core`'s public API is small.
