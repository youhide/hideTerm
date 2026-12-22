# Settings and profiles

## The settings window

Open it with Cmd-, on macOS or Ctrl-, on Windows and Linux. Each change
applies at once, in every window, and is saved for you. A **Reset** button
shows beside what you changed, to go back to the default.

| Section | What is there |
|---|---|
| **Appearance** | Theme, transparency, blur and background picture |
| **Text** | Font, size, line height and ligatures |
| **Window** | Room around the text, size of new windows, tabs in the title bar |
| **Cursor** | Shape, blinking and gliding |
| **Terminal** | What new tabs run and where, your editor, scrollback, selection, command blocks, keeping shells running |
| **Tabs** | What each tab is called and what it shows |
| **Notifications** | What to tell you about, and the bell |
| **Keys** | Every shortcut |
| **Hotkey Window** | The terminal that drops down from the top of the screen |
| **Updates** | Your version, and whether to look for new ones |

## Profiles

A profile is a set of settings with a name. Use them to tell things apart: a
red theme for the production server, a bigger font for presentations, a tab
that starts in your project's folder.

1. In the settings window, click **New Profile** and type a name.
2. With the profile selected, change what you want in any section. What you do
   not change stays as in the Default profile, even if you change that later.
3. To open a tab with it, type its name in the command palette and pick **New
   Tab with Profile**.

**Use for New Tabs** makes a profile the one that new tabs and windows open
with. **Delete Profile** removes it. A split keeps the profile of the pane you
split.

Shortcuts, the hotkey window and updates are the same for all profiles.

## What new tabs run

In the **Terminal** section:

- **Command** is the program that new tabs run. Empty, it is your usual shell.
  On Windows, for instance, write `pwsh` or `wsl`.
- **Working directory** is where they start.
- **Open new tabs where you are** starts them in the current folder instead,
  when you already have a tab open.
- **Option as Meta**, on macOS, is for Emacs and for shell shortcuts such as
  Option-B and Option-F: Option stops typing symbols.

Press Enter to save what you write in the first two.

## Change a shortcut

In the **Keys** section, look for the command, click its shortcut and press the
new keys. If another command had them, hideTerm tells you which.

- **Esc** leaves it as it was.
- **Backspace** removes the shortcut.
- **Reset All** brings back every default.

[Keyboard shortcuts](shortcuts.md) lists them all.

## The settings file

Everything you change goes to a text file, `config.toml`, that you can also
edit, copy to another computer or keep with your dotfiles. **Edit
config.toml…** in the settings window opens it, with every setting explained.

| System | Where it is |
|---|---|
| macOS and Linux | `~/.config/hideterm/config.toml` |
| Windows | `%APPDATA%\hideterm\config.toml` |

hideTerm applies the file as soon as you save it. If there is a mistake, a
notice says what and where, and the last good settings stay until you fix it.

A few things are only in the file: triggers, environment variables, extra
fonts for missing characters and themes you write yourself. The
[settings file reference](../CONFIGURATION.md) explains every line.
