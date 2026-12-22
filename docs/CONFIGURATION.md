# Configuration

hideTerm reads its settings from `config.toml`:

| System | Location |
|---|---|
| macOS and Linux | `~/.config/hideterm/config.toml` (or `$XDG_CONFIG_HOME/hideterm/config.toml`) |
| Windows | `%APPDATA%\hideterm\config.toml` |

The file is optional: without it, everything has its default.

**The settings window** (`cmd-,` on macOS, `ctrl-,` elsewhere) changes
everything below except the environment variables, fallback fonts and your own
themes. Each change is written to the file at once, keeping your comments and
the order of what is there; a **Reset** button next to a setting removes it
from the file, so it goes back to its default (or, in a profile, to the
default profile's value). Its **Keys** section records a shortcut when you
click a command and press the keys.

**Open Settings File** in the command palette, or **Edit config.toml…** in
the settings window, opens the file itself, creating it with every setting
listed, commented out, with its default. Remove the `# ` in front of a line to
change it.

hideTerm reloads the file as soon as it is saved. If the new file has a
mistake, the window says what and where, and the last good settings stay in
use until it is fixed.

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
env = { EDITOR = "vim" }
```

If the font family is not installed, hideTerm uses the system's monospace
font instead and logs a warning, so the text stays aligned.

With `inherit_directory`, a new tab or split of the same profile starts in
the directory of the pane in focus. hideTerm knows it when the shell reports
it (OSC 7, which hideTerm's [shell integration](#shell-integration) makes
bash, zsh and fish do); on Linux it also asks the system, so it works with
any shell.

Programs can still change the cursor and colors; they go back to these
settings when the program resets them or the terminal is reset.

A see-through window (`opacity` below 1) with `blur` shows what is behind
it blurred: on macOS as much as `blur_radius` says, like iTerm2's "Blur
radius"; an acrylic blur on Windows, or Windows 11's Mica with
`blur_material`. On Linux it depends on the compositor.

A tab's icon is its handle: drag it along the tab bar to reorder the tabs,
onto another window's tab bar to move the tab there, or anywhere else to
give it a window of its own. Its shells keep running through the move.
Dragging the rest of a tab bar in the title bar moves the window, with all
its tabs. **Merge All Windows** brings every window's tabs into the current
one. On Wayland, which keeps where windows are from applications, a tab
dragged out always gets a window of its own: bring it back with Merge All
Windows.

On Windows and Linux, where there is no menu bar, the button at the right of
the tab bar (☰) opens the application menu: new tabs and windows, splits,
the command palette, settings, updates, the documentation and About.

A window opens where the last one was, at the size it had (`columns` and
`rows` only size the first one); windows that come back with persistent
sessions each return to their own place. A place on a display that is no
longer there, or too far off screen to grab, opens centered instead.

The background picture sits under the text of every pane, blended into the
theme's background so the text stays readable: `background_image_opacity`
is how much of the picture shows. PNG, JPEG, GIF, BMP and WebP work. In the settings
window, **Appearance** has a **Choose…** button for it.

## Shell integration

With `shell_integration` on (the default), hideTerm loads a small script
into bash, zsh and fish when it starts them, without touching your startup
files: those still run as usual. The shell then tells hideTerm where each
prompt is, when each command runs and how it ended (OSC 133), and which
directory it is in (OSC 7). With that:

- A dot beside each prompt shows how its command ended: green when it
  succeeded, red when it failed. It goes in the window's padding, so it needs
  some.
- **Jump to Previous Command** and **Jump to Next Command** scroll from
  prompt to prompt.
- **Copy Last Command's Output** selects and copies what the last command
  printed (passing over commands that printed nothing).
- New tabs and splits know which directory to open in, on every system.
- hideTerm can [notify you](#notifications) when a long command ends.
- Each command and its output form a block: a thin line separates one
  command from the next, and with the mouse over one, it lights up and a
  toolbar shows how the command ended and how long it took, with **Copy
  Output**, **Copy Command**, **Rerun** (while the shell waits at a prompt)
  and **Select**. `command_blocks = false` under `[terminal]` turns blocks
  off.

![A failed command's block under the mouse: a red bar beside it, its exit status and time, and buttons to copy its output or command, rerun it or select it](assets/command-blocks.png)

The scripts are in [`shell-integration/`](../shell-integration). To use them
where hideTerm cannot load them itself, such as on a server you reach over
ssh, source the one for your shell at the end of its startup file; each
script explains how.

bash needs version 4 or later. The bash that comes with macOS is 3.2, too
old for hideTerm to load the integration into; zsh, the default shell on
macOS, and a newer bash from Homebrew both work. bash 4.0 to 4.3 cannot say
when a command starts, so only their prompts are marked.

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

Double-click a tab, or use **Rename Tab** in the command palette or the
menu, to give it a name of your own; an empty name goes back to the
template. A renamed tab keeps its name when hideTerm restarts.

With `activity`, a tab in the background shows a dot when its output
changes and a bell when the bell rings in it, until you go to it.

## Notifications

hideTerm shows desktop notifications while you are not looking at the pane
they are about: its window is in the background, or another pane has the
focus.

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
- **When a program asks**: `printf '\e]9;Build done\a'` (iTerm2's form) or
  `printf '\e]777;notify;Title;Body\a'` (rxvt's). ConEmu's OSC 9 progress
  codes are not notifications.

Notifications carry hideTerm's name and icon and play the system's
notification sound, unless `sound = false`; the system's own settings for
hideTerm (Notifications, on macOS and Windows) still decide whether they
show and sound. **Send Test Notification**, in the Notifications section of
the settings window, sends one at once.

## Hotkey window

The hotkey window is a terminal that drops down from the top of the screen
when you press a shortcut, from any application, and goes away when you
press it again. Its tabs keep running while it is hidden, so it comes back
as you left it. Set it up in the **Hotkey Window** section of the settings
window, or in the file:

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

Global shortcuts need X11 on Linux; on Wayland the hotkey window is not
available yet, and the settings window says so.

## Triggers

A trigger runs a regular expression over each line of output as it ends,
and acts on what it matches, as in iTerm2. Add as many as you like:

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
| `notify` | Shows a desktop notification. | `message` (defaults to the line) |
| `bell` | Rings the bell (with the visual bell, the pane flashes). | |
| `run` | Runs a command, in the pane's directory. | `command` |

In `message` and `command`, `\0` is the whole match and `\1` to `\9` its
groups. A command gets them as the variables `HIDETERM_0` to `HIDETERM_9`,
and `\N` stands for those: what a program printed is never read as shell
code. Commands run with `sh` (PowerShell on Windows).

The syntax is Rust's [`regex`](https://docs.rs/regex/latest/regex/#syntax).
Triggers belong to a profile: a profile's `triggers` replace the top
level's. A line that a pattern cannot compile in shows as a config error.

## Instant replay

Instant replay shows the screen as it was moments ago, as in iTerm2: output
that scrolled by, a screen a program cleared, a progress bar that is gone.
Press Cmd-Alt-B (Ctrl-Shift-B on Linux and Windows) or pick **Instant
Replay** in the command palette. Then:

| Key | Does |
|---|---|
| ← → | One step back or forward: each step is a piece of output |
| Shift-← → | Five seconds back or forward |
| Home, End | The oldest moment kept, the latest |
| The wheel | Back (up) and forward (down) |
| Esc | Back to the present |

Click or drag along the timeline to go anywhere. Typing goes back to the
present and sends the keys as usual. Output keeps coming while you look.

Each pane keeps its recent output for this, 8 MB by default; the oldest goes
first:

```toml
[terminal]
instant_replay_memory = 8  # Megabytes per pane; 0 turns it off.
```

## Quick select

Quick select copies what is on screen without the mouse, as kitty's hints
and WezTerm's quick select do. Press Cmd-Shift-Space (Ctrl-Shift-Space on
Linux and Windows) and every URL, file path, git hash, UUID, IP address and
long number in view gets a label of one or two letters; the ones nearest the
bottom get the shortest to reach.

| Key | Does |
|---|---|
| A label | Copies that text |
| A label with Shift | Opens a URL in the browser or a file in your [editor](#opening-files); types anything else at the prompt |
| Backspace | Takes back a letter of a two-letter label |
| Esc, or any other key | Puts the labels away |

![Quick select's labels over git hashes, a URL, a UUID, an address and a file path](assets/quick-select.png)

## tmux integration

Run tmux with `-CC` and hideTerm shows its windows as tabs and its panes as
splits, as iTerm2 does: on your machine, or on a server through ssh.

```sh
tmux -CC                  # A new session.
tmux -CC attach -t work   # A session that is already running.
ssh server -t tmux -CC attach
```

- Each tmux window opens as a tab, and each pane as a split, showing what
  it showed when you attached. Typing goes to the pane in focus.
- hideTerm's own commands work on tmux: a split (Cmd-D, Ctrl-Shift-E on
  Linux and Windows) splits the tmux pane, a new tab opens a tmux window,
  and closing a pane or a tab closes it in tmux.
- Panes are sized to the window: tmux gets the size that fits them.
- The tab tmux runs in says it is attached. Press **Esc** there to detach:
  the tabs close and the session keeps running, for the next `attach`.
  Closing that tab detaches too.

Dragging a divider between tmux panes only moves it in hideTerm for now;
tmux keeps its own sizes.

## Opening files

Hold Cmd (Ctrl on Linux and Windows) and file paths in the output are
underlined, like links, when the file is there: relative paths are looked up
from the shell's directory. Click one to open it, at the line and column
printed after it, as compilers, linters and `grep -n` print them
(`src/main.rs:12:5`).

```toml
[terminal]
editor = "code"
```

- **Unset**, the file opens in the app the system picks for it.
- **An editor's name**, and hideTerm knows how to send it the line: `code`,
  `cursor`, `windsurf`, `zed`, `subl`, the JetBrains IDEs (`idea`,
  `rustrover`, `pycharm`...), `emacs`, `vim`, `nvim`, `hx`, `nano`, `micro`
  and more. Arguments can follow (`"zed -n"`).
- **A command** with `{file}`, `{line}` and `{column}` where they go:
  `"my-editor --open {file} --line {line}"`.
- **`"$EDITOR"`** takes the editor from that environment variable.

Editors that run in a terminal (`vim`, `nvim`, `hx`, `nano`, `emacs -nw`...)
open in a new tab. Folders open in the file manager. The **Terminal** section
of the settings window has the same setting.

## Running a command from another program

Other programs can have hideTerm run something, in a new tab of the window in
front, or in a new window when none is open:

```bash
hideterm -e <program> [arguments...]
```

Everything after `-e` goes to the program as it is, with no shell in between.
It starts in the directory `hideterm` was called from. If hideTerm is already
open, that one runs it and the new `hideterm` exits at once with status 0,
without waiting for the program; otherwise hideTerm opens and stays.
On macOS the executable is `hideTerm.app/Contents/MacOS/hideterm`.

The program gets the default profile's look and `env`, and the environment of
the running hideTerm rather than that of the caller: pass what it needs as
arguments. The tab closes when the program ends, like any other.

`hideterm --version` prints the version (`hideterm 0.1.18`) and exits. Both
came with 0.1.18: older versions ignore them and open a window.

On macOS, hideTerm also runs scripts (`.command` files) opened with it, from
**Open With** in the Finder or `open -a hideTerm <file>`. The file must be
executable and starts in the profile's directory. Terminal stays the default
app for them. A downloaded script that you have not allowed to run does not.

A command runs once: windows shown again at the next start show the programs
still running, and do not start any over.

## Inline images

Programs can show pictures right in the terminal, with any of the three
common ways of asking:

- **iTerm2's** (OSC 1337 `File=`, including the multipart form), which
  `imgcat` uses. Width and height take cells, pixels (`100px`), a share of
  the terminal (`50%`) or `auto`, and `preserveAspectRatio` is honored.
- **kitty's** graphics protocol, which `kitten icat` and many TUI apps use:
  sending and placing images, chunked transfers, PNG and raw RGB/RGBA pixels,
  zlib compression, queries and deletion. Images can also come from a file
  or a temporary file, as the protocol allows. Shared memory, animation,
  Unicode placeholders and relative placements are not supported yet.
- **Sixel**, which `img2sixel`, `chafa` and many plotting tools use.

Images scroll with the text, go into the scrollback and are erased with the
lines under them. An image wider than the terminal is scaled down to fit,
and images larger than 8192 pixels on a side are refused. Programs can ask
for the size of a cell in pixels (`CSI 16 t`) to size their pictures.

## Updates

hideTerm looks for a new version on its
[GitHub releases](https://github.com/youhide/hideTerm/releases) ten seconds
after it starts, then every hour and when the computer wakes. When there is one, a notice in the corner
of the window shows the version, a link to what changed, and **Install**.
Install downloads the package for your system, puts the new version in place of
the running one and offers to restart. With [persistent sessions](#sessions),
your shells keep running through the restart.
**×** hides the notice until the next version.

```toml
[updates]
check = true   # false: never look on its own
```

**Check for Updates…** (`check_for_updates`, in the command palette, the macOS
menu and the Updates page of the settings window) looks right away and always
answers, even when you are up to date.

hideTerm installs in place only where it can replace itself: the macOS `.app`,
and the Windows and Linux binaries from the `.zip` and `.tar.gz` when their
folder is writable. A copy installed by a package manager (the `.deb`, for
example) shows **Download** instead and leaves the update to that package
manager. Only GitHub is contacted, and only to read the latest release and to
download it.

## Sessions

Your shells keep running when hideTerm quits, crashes or restarts for an
update, and the next start shows every window as it was: its tabs, its splits
and each shell with its screen and scrollback. Closing a pane, tab or window
still ends its shells, as before.

```toml
[sessions]
persistent = true   # false: shells end with the app
```

The shells live in a small background process, the session server, which
hideTerm starts when needed and which ends on its own once it has had no shell
and no window for 30 seconds. Turning this off takes effect at the next start.
The hotkey window and tmux tabs are not kept. Opening hideTerm a second time
while it runs opens a new window rather than the ones already shown.

**Quit hideTerm** keeps the shells: `cmd-q` or **Quit** in the Dock on macOS, `ctrl-alt-shift-q` on
Windows and Linux, or **Quit hideTerm** in the menu. Closing the last window
closes its shells.

## Themes

`theme` is one theme name, or one for light mode and one for dark mode:
hideTerm follows the system's appearance as it changes. Out of the box it is
Dracula in dark mode and Alucard, its official light variant, in light mode.

Built in: Alucard, Catppuccin Latte, Catppuccin Mocha, Dracula, Gruvbox Dark, iTerm2
Default, Nord, One Dark, Solarized Dark, Solarized Light, Tokyo Night.

Your own themes go in a `[themes]` table, or as files in the `themes` folder
next to `config.toml`:

- `<name>.itermcolors`: a color preset exported from iTerm2, or downloaded
  from [iTerm2-Color-Schemes](https://github.com/mbadolato/iTerm2-Color-Schemes).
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

The command palette lists every theme; picking one switches to it until
hideTerm quits, to try it before writing it in the file.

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

| Command | Name in `[keys]` | macOS | Linux and Windows |
|---|---|---|---|
| New Tab | `new_tab` | `cmd-t` | `ctrl-shift-t` |
| New Window | `new_window` | `cmd-n` | `ctrl-shift-n` |
| Split Right | `split_right` | `cmd-d` | `ctrl-shift-e` |
| Split Down | `split_down` | `cmd-shift-d` | `ctrl-shift-o` |
| Close Pane | `close_pane` | `cmd-w` | `ctrl-shift-w` |
| Close Tab | `close_tab` | `cmd-shift-w` | `ctrl-shift-q` |
| Merge All Windows | `merge_all_windows` | | |
| Next Tab | `next_tab` | `cmd-shift-]`, `ctrl-tab` | `ctrl-tab`, `ctrl-pagedown` |
| Previous Tab | `previous_tab` | `cmd-shift-[`, `ctrl-shift-tab` | `ctrl-shift-tab`, `ctrl-pageup` |
| Go to Tab 1 | `select_tab_1` | `cmd-1` | `alt-1` |
| Go to Tab 2 | `select_tab_2` | `cmd-2` | `alt-2` |
| Go to Tab 3 | `select_tab_3` | `cmd-3` | `alt-3` |
| Go to Tab 4 | `select_tab_4` | `cmd-4` | `alt-4` |
| Go to Tab 5 | `select_tab_5` | `cmd-5` | `alt-5` |
| Go to Tab 6 | `select_tab_6` | `cmd-6` | `alt-6` |
| Go to Tab 7 | `select_tab_7` | `cmd-7` | `alt-7` |
| Go to Tab 8 | `select_tab_8` | `cmd-8` | `alt-8` |
| Go to Last Tab | `select_last_tab` | `cmd-9` | `alt-9` |
| Focus Pane Left | `focus_pane_left` | `cmd-alt-left` | `ctrl-alt-left` |
| Focus Pane Right | `focus_pane_right` | `cmd-alt-right` | `ctrl-alt-right` |
| Focus Pane Above | `focus_pane_up` | `cmd-alt-up` | `ctrl-alt-up` |
| Focus Pane Below | `focus_pane_down` | `cmd-alt-down` | `ctrl-alt-down` |
| Focus Next Pane | `focus_next_pane` | `cmd-]` | `ctrl-shift-]` |
| Focus Previous Pane | `focus_previous_pane` | `cmd-[` | `ctrl-shift-[` |
| Move Divider Left | `resize_pane_left` | `cmd-ctrl-left` | `ctrl-alt-shift-left` |
| Move Divider Right | `resize_pane_right` | `cmd-ctrl-right` | `ctrl-alt-shift-right` |
| Move Divider Up | `resize_pane_up` | `cmd-ctrl-up` | `ctrl-alt-shift-up` |
| Move Divider Down | `resize_pane_down` | `cmd-ctrl-down` | `ctrl-alt-shift-down` |
| Make Panes the Same Size | `equalize_panes` | `cmd-ctrl-=` | `ctrl-alt-=` |
| Zoom Pane | `toggle_zoom` | `cmd-shift-enter` | `ctrl-shift-x` |
| Copy | `copy` | `cmd-c` | `ctrl-shift-c` |
| Paste | `paste` | `cmd-v` | `ctrl-shift-v`, `shift-insert` |
| Select All | `select_all` | `cmd-a` | `ctrl-shift-a` |
| Clear Scrollback | `clear_scrollback` | `cmd-k` | `ctrl-shift-k` |
| Find | `find` | `cmd-f` | `ctrl-shift-f` |
| Find Next (Older) | `find_next` | `cmd-g` | `f3` |
| Find Previous (Newer) | `find_previous` | `cmd-shift-g` | `shift-f3` |
| Jump to Previous Command | `previous_prompt` | `cmd-shift-up` | `ctrl-shift-up` |
| Jump to Next Command | `next_prompt` | `cmd-shift-down` | `ctrl-shift-down` |
| Copy Last Command's Output | `select_last_output` | `cmd-shift-a` | `ctrl-alt-shift-a` |
| Instant Replay | `instant_replay` | `cmd-alt-b` | `ctrl-shift-b` |
| Quick Select | `quick_select` | `cmd-shift-space` | `ctrl-shift-space` |
| Make Text Bigger | `increase_font_size` | `cmd-=`, `cmd-+` | `ctrl-=`, `ctrl-+` |
| Make Text Smaller | `decrease_font_size` | `cmd--` | `ctrl--` |
| Reset Text Size | `reset_font_size` | `cmd-0` | `ctrl-0` |
| Command Palette | `command_palette` | `cmd-shift-p` | `ctrl-shift-p` |
| About hideTerm | `about` | — | — |
| Documentation | `open_docs` | — | — |
| Settings | `open_settings` | `cmd-,` | `ctrl-,` |
| Open Settings File | `open_config` | — | — |
| Reload Settings | `reload_config` | — | — |
| Check for Updates | `check_for_updates` | — | — |
| Hide hideTerm (macOS) | `hide` | `cmd-h` | — |
| Hide Others (macOS) | `hide_others` | `cmd-alt-h` | — |
| Show All (macOS) | `show_all` | — | — |
| Quit hideTerm | `quit` | `cmd-q` | `ctrl-alt-shift-q` |

Panes are split with a 1-pixel divider you can drag. "Move Divider" moves the
divider nearest to the focused pane in that direction; "Zoom Pane" makes the
focused pane fill the tab until it is pressed again or focus moves.
