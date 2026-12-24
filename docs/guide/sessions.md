# Quitting and updates

## Quit without losing your work

Quit hideTerm with Cmd-Q (Ctrl-Alt-Shift-Q on Windows and Linux) and your
shells keep running, with everything in them. Open it again and every window
is back as it was: its tabs, its splits and the text in each one. The same
happens if hideTerm crashes, or restarts for an update.

Closing is different from quitting:

| What you do | What happens to your shells |
|---|---|
| Quit hideTerm | They keep running |
| Close a pane, a tab or a window | The ones in it end |
| Close the last window | They end, and hideTerm quits |
| Restart or shut down the computer | They end |

Two things are not kept when you quit: the
[hotkey window](hotkey-window.md) and the tabs of a [tmux](tmux.md) session.
The tmux session itself goes on running.

If you prefer that quitting ends everything, turn off **Keep shells running
after quitting** in the **Terminal** section of the settings. It applies from
the next start.

## Updates

hideTerm looks for a new version when it starts, every hour and when the
computer wakes. When there is one, a notice shows in the corner of the window:

- **Install** downloads it and puts it in place. Then **Restart Now** opens
  the new version, with your shells still running, or **Later** leaves it for
  the next start. hideTerm checks the download against the release's checksum
  and, on macOS, that its author signed it; if not, nothing is installed.
- **What's New** shows what changed.
- **×** hides the notice until you open hideTerm again or look for updates
  yourself.

To look right away, use **Check for Updates** in the menu or the command
palette. To stop looking, turn off **Check for updates** in the **Updates**
section of the settings.

If you installed the `.deb` or the `.rpm`, the notice shows **Download**
instead: get the new package and install it as you did the first time.

To see which version you have, open **About hideTerm** in the menu, or the
**Updates** section.
