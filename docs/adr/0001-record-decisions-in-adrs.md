# 0001. Record decisions in ADRs

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

A terminal involves many decisions that are hard to undo: the UI framework, the
threading model, the configuration format. Without a record, the reasons behind
them get lost and the same discussions come back.

## Decision

Record every significant decision as a short, numbered ADR in `docs/adr/`,
following the template in the [index](README.md).

## Consequences

- Writing an ADR takes a few minutes; reopening a discussion without context takes longer.
- `docs/ARCHITECTURE.md` describes how the code *is*; ADRs explain *why*.
