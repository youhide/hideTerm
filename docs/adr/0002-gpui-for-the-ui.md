# 0002. GPUI for the user interface

- **Status:** Accepted
- **Date:** 2026-12-20

## Context

An iTerm-style terminal has a lot of interface beyond the text grid: tabs,
splits, a search bar, a preferences window, a profile editor, a command palette.
All of it must run on macOS, Windows and Linux, drawn on the GPU, and look good.

## Decision

Use [GPUI](https://gpui.rs), the UI framework behind Zed, in the `hideterm-ui`
crate, with its version pinned exactly (`=0.3.0`) in `Cargo.toml`.

## Alternatives considered

- **winit + wgpu + our own text stack** (the Alacritty and Rio approach): full
  control over rendering, but we would have to write a UI toolkit from scratch
  for tabs, menus and preferences. Alacritty avoids this by having no UI;
  WezTerm wrote its own.
- **egui:** quick to use, but immediate mode and its look are far from a
  polished native app.
- **Tauri / web views:** at odds with the goal of a light, fast terminal.

## Why GPUI

- It already provides flexbox layout, text through each platform's native APIs,
  key bindings, focus and GPU rendering (Metal, DirectX 11, Vulkan via wgpu).
- It is proven for terminals: Zed's built-in terminal is written in GPUI.
- It is proven in production on all three platforms: Zed, and Discord Phoenix
  (Discord's client rewritten in Rust).
- Apache-2.0 license, its own repository, published on crates.io.
- A component library (`gpui-component`) exists for the preferences screens.

## Consequences

- **Unstable API:** GPUI is pre-1.0 and changes between releases. That is why the
  version is pinned and upgraded on purpose, in a commit of its own.
- **Recent Rust:** GPUI tracks the latest stable Rust and promises no MSRV.
  `rust-toolchain.toml` follows stable.
- **Thin documentation:** we learn from GPUI's examples and Zed's source.
  Beware: Zed's terminal is GPL-3.0 (see ARCHITECTURE.md, References).
- **Less fine-grained control over rendering:** custom shaders and extreme
  glyph-atlas tuning are harder. To be measured in M2.
- **Insurance against the risk:** `hideterm-core` and `hideterm-mux` do not depend
  on GPUI. If it stops serving us, only `hideterm-ui` has to be rewritten.
