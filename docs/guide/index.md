# Getting started

hideTerm is a terminal for macOS, Windows and Linux, with the features people
love in iTerm2 on all three. This page installs it and shows the first things
worth knowing.

## Install

### macOS

With [Homebrew](https://brew.sh):

```bash
brew install --cask youhide/tap/hideterm
```

Or download the [`.dmg`](https://github.com/youhide/hideTerm/releases/latest/download/hideTerm-macos-universal.dmg),
open it and drag hideTerm to Applications. It runs on Apple silicon and Intel
Macs, from macOS 11 on.

### Windows

Download the [installer](https://github.com/youhide/hideTerm/releases/latest/download/hideTerm-windows-x86_64-setup.exe)
and run it. It installs for your user, with no administrator prompt, and adds
hideTerm to the Start menu. The installer is not signed yet, so Windows shows
a SmartScreen notice the first time: choose **More info**, then **Run anyway**.

To use hideTerm without installing it, unzip the
[portable version](https://github.com/youhide/hideTerm/releases/latest/download/hideterm-windows-x86_64.zip)
and run `hideterm.exe`.

### Linux

| System | File | How |
|---|---|---|
| Debian, Ubuntu | [`.deb`](https://github.com/youhide/hideTerm/releases/latest/download/hideterm_amd64.deb) | `sudo apt install ./hideterm_amd64.deb` |
| Fedora | [`.rpm`](https://github.com/youhide/hideTerm/releases/latest/download/hideterm.x86_64.rpm) | `sudo dnf install ./hideterm.x86_64.rpm` |
| openSUSE | [`.rpm`](https://github.com/youhide/hideTerm/releases/latest/download/hideterm.x86_64.rpm) | `sudo zypper install ./hideterm.x86_64.rpm` |
| Any other | [AppImage](https://github.com/youhide/hideTerm/releases/latest/download/hideTerm-x86_64.AppImage) | `chmod +x hideTerm-x86_64.AppImage`, then run it |
| Any other | [`.tar.gz`](https://github.com/youhide/hideTerm/releases/latest/download/hideterm-linux-x86_64.tar.gz) | Unpack it and run `bin/hideterm` |

The Windows and Linux packages are for 64-bit Intel and AMD computers.

## Your first minutes

Open hideTerm and your usual shell is there, ready to type in. Try these:

| To | macOS | Windows and Linux |
|---|---|---|
| Open a tab | Cmd-T | Ctrl-Shift-T |
| Split the pane, side by side | Cmd-D | Ctrl-Shift-E |
| Split it, one above the other | Cmd-Shift-D | Ctrl-Shift-O |
| Find text | Cmd-F | Ctrl-Shift-F |
| Find any command by its name | Cmd-Shift-P | Ctrl-Shift-P |
| Change the settings | Cmd-, | Ctrl-, |

![A hideTerm window with three tabs; the first is split into three panes](../assets/screenshot.webp)

On Windows and Linux, most of hideTerm's shortcuts take Shift or Alt as well,
because plain Ctrl combinations such as Ctrl-C belong to the programs you run.

## Finding your way

**The command palette** lists every command with its shortcut. Open it with
Cmd-Shift-P (Ctrl-Shift-P), type a few letters of what you want, such as
"split", and press Enter. It also opens tabs with your
[profiles](settings.md#profiles) and tries out [themes](appearance.md#themes).

![The command palette listing themes](../assets/command-palette.webp)

**The right-click menu** has what you need most on the text under the mouse:
copy, paste, find, split and, over a link, open or copy it.

**The menu** is in the menu bar on macOS. On Windows and Linux it is the ☰
button at the right of the tab bar.

## Make it yours

Open the settings and pick a theme and a font: every change applies at once
and is saved for you. [Themes and appearance](appearance.md) covers the looks,
and [Settings and profiles](settings.md) the rest.

## What to read next

- [Windows, tabs and splits](tabs-and-splits.md): arrange your work.
- [Working with text](text.md): copy, search, open links and files, and look
  back in time.
- [Commands and notifications](commands.md): see how each command ended, and
  be told when a long one is done.
- [Troubleshooting](troubleshooting.md): when something is not right.
