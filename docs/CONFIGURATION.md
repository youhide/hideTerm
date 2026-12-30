# Settings file reference

Everything the settings window changes is in one text file, `config.toml`,
that you can also edit yourself. This page explains each part of it.
[Settings and profiles](guide/settings.md) covers the settings window.

| System | Location |
|---|---|
| macOS and Linux | `~/.config/hideterm/config.toml` (or `$XDG_CONFIG_HOME/hideterm/config.toml`) |
| Windows | `%APPDATA%\hideterm\config.toml` |

The file is optional: without it, everything has its default. **Open Settings
File** in the command palette, or **Edit config.toml…** in the settings window,
opens it, creating it with every setting listed and commented out. Remove the
`# ` in front of a line to change it.

hideTerm reloads the file as soon as it is saved. If the new file has a
mistake, the window says what and where, and the last good settings stay in use
until it is fixed. The settings window writes to the same file and keeps your
comments and the order of what is there.

## Settings

```toml
theme = { light = "Alucard", dark = "Dracula" }

[font]
family = "JetBrains Mono"
size = 14
line_height = 1.3          # a multiple of the font size
fallback = ["Noto Color Emoji"]
ligatures = false

[window]
padding = 8                # pixels around the text
opacity = 1.0              # 0 is clear, 1 is opaque
blur = false               # blur what shows through, where the system can
blur_material = "acrylic"  # Windows: "acrylic", "mica" or "mica_alt"
blur_radius = 20           # macOS: how far the blur spreads, 0 to 64
columns = 100              # size of new windows, in characters
rows = 30
background_image = "~/Pictures/wallpaper.jpg"   # a picture behind the text
background_image_opacity = 0.3   # how strongly it shows, 0 to 1
background_image_fit = "cover"   # "cover", "contain", "stretch" or "center"
tabs_in_titlebar = true    # macOS and Windows: tabs take the title bar's place

[cursor]
shape = "block"            # "block", "bar" or "underline"
blink = true
smooth = true              # the cursor glides to where it goes

[terminal]
scrollback = 10000         # lines kept above the screen
copy_on_select = true
smooth_scroll = true       # the scrollback glides instead of jumping lines
command_blocks = true      # shell integration: commands as blocks, with a toolbar
option_as_meta = false     # macOS: Option sends ESC + key
command = ["/bin/zsh", "--login"]   # defaults to your shell
working_directory = "~/code"        # defaults to your home folder
inherit_directory = true   # new tabs and splits start where the current pane is
shell_integration = true   # load the shell integration into bash, zsh and fish
instant_replay_memory = 8  # megabytes per pane; 0 turns it off
editor = "code"            # what opens a file path you click
env = { EDITOR = "vim" }
```

- **`font.family`**: Menlo on macOS, Consolas on Windows and DejaVu Sans Mono
  on Linux, unless you set it. If the font is not installed, hideTerm uses that
  default, so the text stays aligned. On a Linux system without DejaVu Sans
  Mono, it brings a small copy of its own.
- **`window.blur`** shows with `opacity` below 1. `blur_radius` is for macOS
  and `blur_material` for Windows, where Mica needs Windows 11. On Linux it
  depends on the compositor.
- **`window.background_image`** can be PNG, JPEG, GIF, BMP or WebP. It is
  blended into the theme's background, so the text stays readable.
- **`terminal.inherit_directory`** applies to new tabs and splits of the same
  profile. hideTerm knows the folder when the shell reports it, which the
  [shell integration](#shell-integration) makes bash, zsh and fish do; on Linux
  it also asks the system, so it works with any shell.
- **`terminal.instant_replay_memory`** is how many megabytes of output each
  pane keeps for [Instant Replay](guide/text.md#look-back-in-time); 0 turns it
  off.

Programs can change the cursor and the colors while they run; they go back to
these settings when the program resets them.

## Shell integration

With `shell_integration` on, hideTerm loads a small script into bash (4 or
later), zsh and fish when it starts them. Your startup files run as usual and
are not changed. [Commands and notifications](guide/commands.md) shows what it
gives you, and [tmux and SSH](guide/tmux.md#see-how-commands-ended-on-a-server)
how to load it on a server.

bash 4.0 to 4.3 cannot say when a command starts, so there only the prompts are
marked. `command_blocks = false` hides the blocks and keeps the rest.

## Tabs

```toml
[tabs]
title = "{title}"       # What a tab is called.
follow_programs = true  # Look up what runs in each tab.
program_icon = true     # The icon of what runs in it.
shortcuts = true        # The keys that go to each of the first nine tabs.
activity = true         # Dots for new output, a bell when it rang.
```

`title` is text with placeholders in braces:

| Placeholder | What it is |
| --- | --- |
| `{title}` | What the program set (OSC 0 or 2), or else `{program}` and `{directory}` |
| `{program}` | What runs in the tab, or the shell at the prompt |
| `{job}` | What runs in the tab; nothing at the prompt |
| `{shell}` | The tab's shell: `zsh`, `pwsh` |
| `{directory}` | The folder the tab is in, by its last name (`~` at home) |
| `{path}` | The whole folder, with `~` for home |
| `{profile}` | The profile the tab was opened with |
| `{user}`, `{host}` | Who and where |
| `{number}` | The tab's place in the window, from 1 |

A placeholder that has nothing to say is left out, with the spaces and
signs around it: `"{job} · {directory}"` is just the folder at the prompt.
What runs is looked up about once a second, and only in tabs that run
something: at a prompt shell integration marked, nothing is looked up.
Each look reads the few processes under the tab's shell, a fraction of a
millisecond. A program that runs a script (`node`, `python`) is named by
its script, so Claude Code is `claude`, not `node`. With
`follow_programs = false` nothing is looked up: tabs show the terminal's
icon, and `{program}`, `{job}` and `{shell}` are left out.

## Notifications

```toml
[notifications]
command_finished_after = 10  # Seconds; 0 turns it off.
from_programs = true         # OSC 9 and OSC 777 notifications.
bell = false                 # Notify when the bell rings.
sound = true                 # Play the system's notification sound.
visual_bell = true           # Flash the pane when the bell rings.
audible_bell = true          # Play the system's alert sound when it rings.
```

- **When a long command finishes**: needs [shell integration](#shell-integration).
  The notification says whether the command succeeded and how long it ran,
  and names the command: zsh and fish always report it; bash reports it
  when the command goes into its history, so not for commands that
  `HISTCONTROL` leaves out.
- **When a program asks**: `printf '\e]9;Build done\a'` (OSC 9) or
  `printf '\e]777;notify;Title;Body\a'` (rxvt's). ConEmu's OSC 9 progress
  codes are not notifications.

## Hotkey window

```toml
[hotkey_window]
key = "ctrl-`"             # Off until a key is set.
height = 0.45              # Share of the screen it covers, 0.15 to 1.
profile = "Default"        # The profile its tabs open with.
hide_on_focus_loss = true  # Hide it when you click another window.
```

The key takes the same form as in `[keys]`, and needs Ctrl, Alt or Cmd
unless it is an F key. While a key is set, hideTerm keeps running in the
background after its last window closes, to answer it.

See [Hotkey window](guide/hotkey-window.md) for how to use it.

## Triggers

A trigger runs a regular expression over each line of output as it ends,
and acts on what it matches. Add as many as you like:

```toml
[[triggers]]
regex = '\b(error|FAILED)\b'
action = "highlight"
foreground = "#282a36"
background = "#ff5555"

[[triggers]]
regex = 'Finished .* in ([\d.]+s)'
action = "notify"
message = 'Build finished in \1'

[[triggers]]
regex = 'Password:'
action = "bell"

[[triggers]]
regex = 'deployed (\S+)'
action = "run"
command = 'say "deployed \1"'
```

| Action | Does | With |
|---|---|---|
| `highlight` | Colors the matched text. | `foreground`, `background` (one or both) |
| `notify` | Shows a desktop notification, unless you are looking at the pane. | `message` (defaults to the line) |
| `bell` | Rings the bell (with the visual bell, the pane flashes). | |
| `run` | Runs a command, in the pane's directory. | `command` |

In `message` and `command`, `\0` is the whole match and `\1` to `\9` its
groups. A command gets them as the variables `HIDETERM_0` to `HIDETERM_9`,
and `\N` stands for those: what a program printed is never read as shell
code. Commands run with `sh` (PowerShell on Windows).

The syntax is Rust's [`regex`](https://docs.rs/regex/latest/regex/#syntax).
Triggers belong to a profile: a profile's `triggers` replace the top
level's. A line that a pattern cannot compile in shows as a config error.

## Opening files

`editor`, under `[terminal]`, is what opens the
[file paths you click](guide/text.md#open-links-and-files). It can be:

- **Not set**: the file opens in the app the system picks for it.
- **An editor's name**. hideTerm knows how to send it the line: `code`,
  `cursor`, `windsurf`, `zed`, `subl`, the JetBrains IDEs (`idea`,
  `rustrover`, `pycharm`...), `emacs`, `vim`, `nvim`, `hx`, `nano`, `micro`
  and more. Arguments can follow (`"zed -n"`).
- **A command** with `{file}`, `{line}` and `{column}` where they go:
  `"my-editor --open {file} --line {line}"`.
- **`"$EDITOR"`** takes the editor from that environment variable.

Editors that run in a terminal (`vim`, `nvim`, `hx`, `nano`, `emacs -nw`...)
open in a new tab. Folders open in the file manager.

## Updates

```toml
[updates]
check = true   # false: never look for a new version on its own
```

hideTerm looks at its [GitHub releases](https://github.com/youhide/hideTerm/releases)
ten seconds after it starts, then every hour and when the computer wakes. It
contacts only GitHub, only to read the latest release and to download it. See
[Updates](guide/sessions.md#updates).

## Sessions

```toml
[sessions]
persistent = true   # false: shells end when hideTerm quits
```

The shells live in a small background process that ends on its own once it has
had no shell and no window for 30 seconds. A change here takes effect at the
next start. See [Quitting and updates](guide/sessions.md).

## Pictures from programs

Programs can draw pictures with OSC 1337 (`File=`, what `imgcat` sends), kitty's
graphics protocol or sixel. Not supported yet, of kitty's: shared memory,
animation, Unicode placeholders and relative placements. Pictures larger than
8192 pixels on a side are refused.

## Themes

`theme` is one theme name, or one for light mode and one for dark mode:
hideTerm follows the system's appearance as it changes.

Built in: Alucard, Catppuccin Latte, Catppuccin Mocha, Dracula, Gruvbox Dark, iTerm2
Default, Nord, One Dark, Solarized Dark, Solarized Light, Tokyo Night.

Your own themes go in a `[themes]` table, or as files in the `themes` folder
next to `config.toml`:

- `<name>.itermcolors`: a color preset in that format, such as those of
  [this collection](https://github.com/mbadolato/iTerm2-Color-Schemes).
- `<name>.toml`: the same fields as a `[themes.<name>]` table.

```toml
[themes."My Theme"]
foreground = "#c0caf5"
background = "#1a1b26"
cursor = "#c0caf5"           # optional: defaults to the foreground
cursor_text = "#1a1b26"      # optional: defaults to the background
selection = "#33467c"        # optional: worked out from the others
selection_text = "#c0caf5"   # optional: the text keeps its colors
palette = [                  # the 16 ANSI colors: 8 normal, then 8 bright
    "#15161e", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#a9b1d6",
    "#414868", "#f7768e", "#9ece6a", "#e0af68", "#7aa2f7", "#bb9af7", "#7dcfff", "#c0caf5",
]
```

## Profiles

A profile is the settings above with its own changes on top. New tabs and
windows use `default_profile`; the command palette opens a tab of any
profile, and splits keep the profile of the pane they split.

```toml
default_profile = "Work"

[profiles.Work]
theme = "Solarized Light"
font = { size = 16 }
terminal = { working_directory = "~/work" }
```

## Keys

`[keys]` maps keys to commands. It adds to the defaults below, replaces a
default for the same keys, and `"none"` removes one.

```toml
[keys]
"secondary-shift-t" = "new_tab"   # "secondary" is cmd on macOS, ctrl elsewhere
"ctrl-shift-w" = "none"
"ctrl-alt-d" = "split_down"
```

Keys are written as modifiers and a key joined by `-`: `ctrl`, `alt`,
`shift`, `cmd` (the Windows key, or Super, outside macOS), `secondary`; keys
such as `a`, `1`, `-`, `[`, `enter`, `tab`, `escape`, `left`, `pageup`, `f5`.
Several keystrokes in a row are separated by spaces: `"ctrl-a c"`.

[Keyboard shortcuts](guide/shortcuts.md) has every command, its name here and its
default keys.
