# Architecture Decision Records (ADRs)

An ADR records one significant decision: its context, what was decided and what
follows from it. ADRs are never deleted when a decision changes; a new ADR
supersedes the old one, whose status becomes "Superseded by NNNN".

Write an ADR when a decision is hard to undo, or when someone six months from
now will ask "why is it like this?". For example: choosing a core dependency,
moving the boundary between crates, or defining a file format.

## Index

| No. | Title | Status |
|---|---|---|
| [0001](0001-record-decisions-in-adrs.md) | Record decisions in ADRs | Accepted |
| [0002](0002-gpui-for-the-ui.md) | GPUI for the user interface | Accepted |
| [0003](0003-own-vt-core-on-vte.md) | Our own VT core on top of `vte` | Accepted |
| [0004](0004-portable-pty.md) | `portable-pty` for PTYs | Accepted |
| [0005](0005-mit-or-apache-license.md) | MIT or Apache-2.0 license | Accepted |
| [0006](0006-shared-screen-state.md) | Share the screen through a mutex, signal changes through a channel | Accepted |

## Template

Copy it to `NNNN-short-title.md`, using the next free number:

```markdown
# NNNN. Title

- **Status:** Proposed | Accepted | Superseded by NNNN
- **Date:** YYYY-MM-DD

## Context

What problem exists and which forces are at play.

## Decision

What was decided, in one or two direct sentences.

## Alternatives considered

What else was evaluated and why it was not chosen.

## Consequences

What becomes easier, what becomes harder, and what needs watching.
```
