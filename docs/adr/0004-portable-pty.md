# 0004. `portable-pty` for PTYs

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

Every tab or split runs a process (usually a shell) attached to a
pseudo-terminal. The API differs per platform: `openpty`/`forkpty` on Unix and
ConPTY on Windows.

## Decision

Use [`portable-pty`](https://crates.io/crates/portable-pty), from WezTerm,
hidden behind the `Pty` type in `hideterm-mux`.

## Alternatives considered

- **Our own implementation on `rustix`/`nix` and `windows-sys`:** full control,
  but ConPTY has many quirks that WezTerm has already solved.

## Consequences

- An integration test runs a real process in a PTY on all three platforms, to
  catch platform problems (ConPTY above all) early.
- `portable-pty` types do not appear in `hideterm-mux`'s public API, so swapping
  the implementation stays cheap.
