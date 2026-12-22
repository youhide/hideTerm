<div align="center">

<img src="assets/icons/hideterm.svg" width="112" alt="hideTerm logo">

# hideTerm

**The fluidity and features of iTerm2, on macOS, Windows and Linux.**

A GPU-accelerated terminal written in Rust, built on [GPUI](https://gpui.rs).

**[Website](https://youhide.github.io/hideTerm/)** · **[Download](https://github.com/youhide/hideTerm/releases/latest)** · **[Guide](https://youhide.github.io/hideTerm/docs/)** · **[Roadmap](docs/ROADMAP.md)**

[![CI](https://github.com/youhide/hideTerm/actions/workflows/ci.yml/badge.svg)](https://github.com/youhide/hideTerm/actions/workflows/ci.yml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#license)
[![Rust](https://img.shields.io/badge/rust-stable-orange?logo=rust)](https://www.rust-lang.org)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Windows%20%7C%20Linux-lightgrey)
![Status](https://img.shields.io/badge/status-early%20development-yellow)

<img src="docs/assets/screenshot.webp" width="760" alt="A hideTerm window on macOS with three tabs; the first is split into an editor, the git log and a list of files">

<sub>On Linux, with the default dark theme (Dracula): two tabs, the first split three ways into <code>vim</code>, <code>git log</code> and <code>top</code>.</sub>

</div>

> [!NOTE]
> hideTerm is in early development. It runs your shell, colors and full-screen
> apps like `vim`, with mouse selection, copy and paste, input methods, and
> lines that reflow when the window is resized. Follow
> along in the [roadmap](docs/ROADMAP.md).

## Why hideTerm

iTerm2 is wonderful, but it only exists on macOS. hideTerm brings what makes it
great to every platform, plus what modern terminals have added since.
Four pillars drive every decision:

<table>
<tr>
<td width="50%" valign="top">

### ⚡ Fluid
No input lag, smooth scrolling, 120 Hz where the display allows it.
Performance is a feature: it is measured, and it must not regress.

</td>
<td width="50%" valign="top">

### 🧰 iTerm's features, everywhere
Tabs, splits and profiles; drag a tab by its icon to reorder it, tear it
out into a window of its own, or join it to another window. Hotkey window. `tmux -CC` integration. Shell
integration, triggers, search, instant replay, and clickable file paths.

</td>
</tr>
<tr>
<td width="50%" valign="top">

### 🎨 Beautiful and customizable
Themes, ligatures, transparency and blur, an animated cursor, native-looking
tabs and title bar. Everything adjustable, from a config file or the
preferences window.

</td>
<td width="50%" valign="top">

### ✨ Modern
Commands as blocks, a command palette, shells that survive quitting the app,
the newest protocols (kitty keyboard and graphics, synchronized
output) and WASM plugins.

</td>
</tr>
</table>

## Features

<table>
<tr>
<td width="50%"><img src="docs/assets/colors.webp" alt="hideTerm showing text styles, the 256-color palette, a truecolor gradient, box drawing, Japanese text, emoji and colored ls output"></td>
<td width="50%"><img src="docs/assets/command-palette.webp" alt="The command palette listing themes"></td>
</tr>
<tr>
<td><sub>Colors, text styles, wide characters and emoji.</sub></td>
<td><sub>The command palette: every command, theme and profile.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/assets/screenshot-light.webp" alt="hideTerm in light mode with the Alucard theme: an editor, the git log and a list of files in split panes"></td>
</tr>
<tr>
<td colspan="2"><sub>In light mode, hideTerm switches to Alucard, Dracula's light variant.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/settings.webp" alt="The settings window: a gallery of themes, each shown as a small terminal"></td>
<td width="50%"><img src="docs/assets/settings-text.webp" alt="The settings window's Text section: font, size, line height, ligatures and a live preview"></td>
</tr>
<tr>
<td><sub>Settings: pick a theme from the gallery, for light and dark mode.</sub></td>
<td><sub>Fonts, with a live preview. Every change is saved to <code>config.toml</code>.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/shell-integration.webp" alt="Commands in bash, each prompt marked with a green dot when it succeeded and a red one when it failed"></td>
<td width="50%"><img src="docs/assets/images.webp" alt="The hideTerm logo shown inline with iTerm2's protocol and kitty's, and a rainbow drawn with sixel"></td>
</tr>
<tr>
<td><sub>Shell integration: each command marked by how it ended. Jump between them, or copy one's output.</sub></td>
<td><sub>Inline images with iTerm2's protocol, kitty's and sixel.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/triggers.webp" alt="Build output where triggers color error and FAILED in red and a warning in yellow"></td>
<td width="50%"><img src="docs/assets/open-file.webp" alt="A compiler error whose file path is underlined, ready to open in the editor at its line"></td>
</tr>
<tr>
<td><sub>Triggers: color what a pattern matches, or notify, ring or run a command.</sub></td>
<td><sub>Cmd-click a path to open it in your editor, at the line printed after it.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/instant-replay.webp" alt="Instant replay showing a loop's output from seconds ago, before the screen was cleared, with a timeline along the bottom"></td>
<td width="50%"><img src="docs/assets/context-menu.webp" alt="The right-click menu over a link: open or copy it, copy, paste, find, instant replay, splits, settings"></td>
</tr>
<tr>
<td><sub>Instant replay: go back in time and see the screen as it was, even after <code>clear</code>.</sub></td>
<td><sub>The right-click menu, with each command's keys.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/tmux.webp" alt="A tmux session attached with tmux -CC: its windows are tabs and its two panes a native split"></td>
<td width="50%"><img src="docs/assets/quick-select.webp" alt="Quick select's labels over git hashes, a URL, a UUID, an address and a file path"></td>
</tr>
<tr>
<td><sub><code>tmux -CC</code>: a tmux session's windows as tabs and its panes as splits, here or over ssh.</sub></td>
<td><sub>Quick select: a label on everything worth copying; type it to copy, with Shift to open.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/assets/command-blocks.webp" alt="A failed command's block under the mouse: a red bar beside it, its exit status and time, and buttons to copy its output or command, rerun it or select it"></td>
<td width="50%"></td>
</tr>
<tr>
<td><sub>Command blocks: each command with its output, status and time; copy either or run it again.</sub></td>
<td></td>
</tr>
</table>

| | Feature | Milestone |
|---|---|---|
| ✅ | GPU-rendered window on macOS, Windows and Linux | M0 |
| ✅ | Cross-platform PTY (ConPTY on Windows) | M0 |
| ✅ | Runs your shell, with keyboard input and a cursor | M1 |
| ✅ | Colors, truecolor, text styles, alternate screen and scrollback | M2 |
| ✅ | Wide characters, emoji and combining marks | M2 |
| ✅ | Mouse selection, copy and paste, mouse support in apps | M2 |
| ✅ | Lines reflow when the window is resized | M2 |
| ✅ | Dead keys and input methods (Japanese, Chinese, Korean) | M2 |
| ✅ | `vttest`, snapshot and fuzz tests, throughput and input latency benchmarks in CI | M2 |
| ✅ | Tabs and splits, with keyboard navigation and draggable dividers | M3 |
| ✅ | Drag tabs between windows: reorder, tear out, join | M4 |
| ✅ | Profiles and themes (including `.itermcolors` import), live reload | M3 |
| ✅ | Light and dark themes that follow the system; built-in theme gallery | M3 |
| ✅ | Command palette and configurable key bindings | M3 |
| ✅ | Settings window: themes, fonts, profiles and shortcuts, saved to the config file | M3 |
| ✅ | Transparency and blur, configurable fonts, padding and line spacing | M3 |
| ✅ | Background picture behind the text | M3 |
| ✅ | Smooth scrolling: the scrollback follows the trackpad and the wheel glides | M3 |
| ✅ | A cursor that glides as you type and edit | M3 |
| ✅ | Tabs in the title bar (macOS and Windows) | M3 |
| ✅ | Vibrancy on macOS, Acrylic and Mica on Windows | M3 |
| ✅ | Search the scrollback; new tabs and splits open where you are | M4 |
| ✅ | Clickable links: URLs in the text and hyperlinks programs make (OSC 8) | M4 |
| ✅ | Shell integration: marks by each command's exit status, jump between commands, copy a command's output | M4 |
| ✅ | Hotkey window: a terminal that drops down with a global shortcut | M4 |
| ✅ | Notifications when a long command ends or a program asks; visual bell | M4 |
| ✅ | Inline images: iTerm's, kitty's and sixel | M4 |
| ✅ | Click a file path to open it in your editor, at the line printed after it | M4 |
| ✅ | Triggers: a pattern in the output highlights, notifies, rings or runs a command | M4 |
| ✅ | Instant replay: see the screen as it was seconds or minutes ago | M4 |
| ✅ | `tmux -CC` integration: tmux windows and panes as native tabs and splits | M4 |
| ✅ | Quick select: label every URL, path and hash on screen and copy one with a keystroke | M5 |
| ✅ | Kitty keyboard protocol: programs like Neovim and Helix tell every key apart, releases included | M5 |
| ✅ | Command blocks: each command and its output as a unit, with its status, time, copy and rerun | M5 |
| ✅ | Releases for macOS, Windows and Linux, and updates from inside the app | M6 |
| ✅ | Persistent sessions: shells survive quitting, crashes and updates | M5 |
| 🗓️ | WASM plugins | M5 |

✅ done · 🚧 in progress · 🗓️ planned. The full list is in the [roadmap](docs/ROADMAP.md).

## Getting started

### Install

On macOS, with [Homebrew](https://brew.sh):

```bash
brew install --cask youhide/tap/hideterm
```

Or download the file for your system from the
[latest release](https://github.com/youhide/hideTerm/releases/latest):

| System | File | How |
|---|---|---|
| macOS (Apple silicon and Intel) | `hideTerm-…-macos-universal.dmg` | Open it and drag hideTerm to Applications. |
| Windows 10 and 11 (x64) | `hideTerm-…-windows-x86_64-setup.exe` | Run it. It installs for your user, with no administrator prompt, and adds hideTerm to the Start menu. |
| Windows, portable | `hideterm-…-windows-x86_64.zip` | Unzip it anywhere and run `hideterm.exe`. |
| Debian, Ubuntu (x64) | `hideterm_…_amd64.deb` | `sudo apt install ./hideterm_…_amd64.deb` |
| Fedora, openSUSE (x64) | `hideterm-…-1.x86_64.rpm` | `sudo dnf install ./hideterm-…-1.x86_64.rpm`, or `zypper install` |
| Any Linux (x64) | `hideTerm-…-x86_64.AppImage` | Make it executable (`chmod +x`) and run it. |
| Other Linux (x64) | `hideterm-…-linux-x86_64.tar.gz` | Unpack it and run `bin/hideterm`. |

On macOS, hideTerm is signed with a Developer ID and notarized by Apple: it
opens like any other app. On Windows it is not signed yet, so the first launch
shows a SmartScreen notice: choose **More info → Run anyway**.

After that, hideTerm updates itself: when a new version is out, a notice
offers to install it.

### Build from source

**Prerequisites**

- **Rust:** the latest stable release, through [rustup](https://rustup.rs).
  `rust-toolchain.toml` takes care of the version.
- **Linux:** a few system libraries, listed in [CONTRIBUTING.md](CONTRIBUTING.md#linux).
- **macOS:** Xcode Command Line Tools (`xcode-select --install`).
- **Windows:** Visual Studio Build Tools with "Desktop development with C++".

**Build and run**

```bash
git clone https://github.com/youhide/hideTerm.git
```

```bash
cd hideTerm && cargo run -p hideterm-ui
```

**Make it yours:** open **Settings** with `cmd-,` on macOS or `ctrl-,`
elsewhere. Every change there is saved to `config.toml`, which you can also
edit by hand: see [CONFIGURATION.md](docs/CONFIGURATION.md).

**Test it**

```bash
cargo test --workspace
```

## How it's built

```
crates/
├── hideterm-core   VT parser and terminal grid. No I/O, no GUI.
├── hideterm-mux    Panes (a process in a PTY plus its screen) and split layouts.
├── hideterm-config Settings: profiles, themes and key bindings, reloaded live.
└── hideterm-ui     The app: windows, tabs, drawing and input, on GPUI.
```

The terminal core knows nothing about windows, GPUs or processes: bytes go in,
a grid of cells comes out. That keeps it fast to test and lets the UI change
without touching it. Details in [ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Documentation

For using hideTerm, on the website, at [youhide.github.io/hideTerm/docs](https://youhide.github.io/hideTerm/docs/), or here:

- [Guide](docs/guide/index.md): install it, what each feature does, shortcuts and troubleshooting.
- [Settings file reference](docs/CONFIGURATION.md): every part of `config.toml`.

For working on it:

- [Architecture](docs/ARCHITECTURE.md): how the code is split and how data flows.
- [Roadmap](docs/ROADMAP.md): milestones, from M0 to the first release.
- [Architecture Decision Records](docs/adr/README.md): the reasoning behind each major choice.
- [Contributing](CONTRIBUTING.md): setup, checks and code rules.

## Acknowledgements

hideTerm stands on the shoulders of [GPUI](https://gpui.rs) from the Zed team,
[`vte`](https://github.com/alacritty/vte) from Alacritty and
[`portable-pty`](https://github.com/wezterm/wezterm) from WezTerm, and is
inspired by [iTerm2](https://iterm2.com).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT), at your option.
