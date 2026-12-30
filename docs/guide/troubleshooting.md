# Troubleshooting

## A notice says "Settings not applied"

The [settings file](settings.md#the-settings-file) has a mistake. The notice
says what is wrong and on which line. Until you fix it, hideTerm keeps the last
settings that worked.

To start over, quit hideTerm, rename `config.toml` and open it again: without
the file, everything has its default.

## Symbols show as boxes

Some prompts and tools use icons that most fonts do not have. Install a
[Nerd Font](https://www.nerdfonts.com) and choose it in the **Text** section of
the settings. To keep your font and take only the missing characters from
another, add this to the settings file, with the name of the font you
installed:

```toml
[font]
fallback = ["Symbols Nerd Font Mono"]
```

## The font I chose is not used

When a font in the settings file is not installed, hideTerm uses the system's
monospace font. Check the name in the **Text** section, which lists the fonts
it found. Restart hideTerm if you have just installed the font.

## No dots beside my prompts, and no command blocks

- Check that **Shell integration** is on, in the **Terminal** section, and open
  a new tab: it loads when the shell starts.
- It works with zsh, fish and bash 4 or later. The bash that comes with macOS
  is older than that; `bash --version` tells yours.
- The dots go in the room around the text. If **Padding**, in the **Window**
  section, is 0, there is no place for them.
- On a server, you have to [load it yourself](tmux.md#see-how-commands-ended-on-a-server).

## Notifications do not show

hideTerm only notifies you when you are *not* looking at the pane: its window
is behind another app, or you are in another pane. **Send Test Notification**,
in the **Notifications** section, always sends one.

If the test does not show either, allow hideTerm in your system's own
notification settings, and check that no focus or do-not-disturb mode is on.

On Linux with Wayland, a click on a notification goes to the pane, but some
desktops do not bring the window to the front: they only mark it.

## The hotkey does nothing

- Another program may have taken the same keys. hideTerm shows a notice when it
  cannot have them; choose others.
- hideTerm has to be running.
- On Linux it needs X11. With Wayland the hotkey window is not available yet.

## I cannot select text in a program

The program is using the mouse. Hold **Shift** while you drag.

## Option types symbols instead of moving by words

On macOS, turn on **Option as Meta** in the **Terminal** section.

## A tab closes as soon as it opens

A tab closes when what it runs ends. Check **Command**, in the **Terminal**
section: if it is a program that ends right away, clear it to go back to your
shell.

## Clicking a file path does nothing

- Hold **Cmd** (**Ctrl** on Windows and Linux) as you click. If the path is not
  underlined, hideTerm did not find the file from the folder the shell is in.
- If it opens in the wrong app, set **Open files with** in the **Terminal**
  section.

## Windows says it protected my PC

The Windows installer is not signed yet. In the SmartScreen notice, choose
**More info**, then **Run anyway**.

## An update could not be installed

Choose **Download** in the notice, get the package for your system and install
it over the one you have. Your settings stay.

## Report a problem

Open an [issue on GitHub](https://github.com/youhide/hideTerm/issues). Say what
you did, what you expected and what happened, with your system and the version
in **About hideTerm**.

If you can, open hideTerm from another terminal and add what it prints there:

```bash
RUST_LOG=info /Applications/hideTerm.app/Contents/MacOS/hideterm
```

On Linux, it is `RUST_LOG=info hideterm`.
