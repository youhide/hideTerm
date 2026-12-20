# 0005. MIT or Apache-2.0 license

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

The project is open source and depends on permissively licensed crates
(GPUI: Apache-2.0; `vte`: Apache-2.0 or MIT; `portable-pty`: MIT).

## Decision

License hideTerm under MIT **or** Apache-2.0, at the user's option. This is the
convention in the Rust ecosystem.

## Consequences

- Compatible with the current dependencies.
- **GPL code cannot be copied in**, such as Zed's `terminal` and `terminal_view`
  crates. Studying them is fine; copying is not.
- Check a dependency's license before adding it.
