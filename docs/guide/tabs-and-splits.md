# Windows, tabs and splits

A window holds tabs, and a tab can be split into panes. Each pane is a
terminal of its own.

## Tabs

Open a tab with Cmd-T (Ctrl-Shift-T on Windows and Linux) or the **+** at the
end of the tab bar. It starts in the folder you are in. To always start in the
same place instead, turn off **Open new tabs where you are** in the
**Terminal** section of the settings.

| To | macOS | Windows and Linux |
|---|---|---|
| Go to the next or previous tab | Ctrl-Tab, Ctrl-Shift-Tab | Ctrl-Tab, Ctrl-Shift-Tab |
| Go to a tab by its place, 1 to 8 | Cmd-1 to Cmd-8 | Alt-1 to Alt-8 |
| Go to the last tab | Cmd-9 | Alt-9 |
| Close the tab | Cmd-Shift-W | Ctrl-Shift-Q |

You can also close a tab with the × that shows when the mouse is over it, or
with a middle click. A tab closes by itself when its shell ends.

### Rename a tab

Double-click the tab, type a name and press Enter. Esc leaves the name as it
was, and an empty name goes back to the automatic one. **Rename Tab** in the
menu and the command palette does the same.

### What a tab shows

- **An icon** for what runs in it: an editor, ssh, git, a build and so on.
- **Its name**: the title the program gives it, or else the program and the
  folder.
- **A dot**, on a tab in the background, when its output changed, and **a
  bell** when the bell rang in it. They go away when you open the tab.
- **Its shortcut**, on the first nine tabs.

The icon, the marks and the shortcuts can be turned off in the **Tabs** section
of the settings, where you can also pick another kind of name: the program and the folder, only the
folder, or a [template of your own](../CONFIGURATION.md#tabs).

### Move a tab

A tab's icon is its handle. Drag it:

- **along the tab bar**, to put the tab somewhere else;
- **onto another window's tab bar**, to move the tab there;
- **anywhere else**, to give the tab a window of its own.

What runs in the tab keeps running. To bring every window's tabs together, use
**Merge All Windows**, in the menu or the command palette.

On Linux with Wayland, a tab cannot be dropped on another window: it gets a
window of its own, and Merge All Windows brings it back.

## Splits

Split the pane you are in with Cmd-D for a new one at its right, or
Cmd-Shift-D for one below it (Ctrl-Shift-E and Ctrl-Shift-O on Windows and
Linux). Split as many times as you need.

| To | macOS | Windows and Linux |
|---|---|---|
| Go to the pane in a direction | Cmd-Alt-arrow | Ctrl-Alt-arrow |
| Go to the next or previous pane | Cmd-], Cmd-[ | Ctrl-Shift-], Ctrl-Shift-[ |
| Move the divider | Cmd-Ctrl-arrow | Ctrl-Alt-Shift-arrow |
| Make the panes the same size | Cmd-Ctrl-= | Ctrl-Alt-= |
| Fill the tab with this pane, and back | Cmd-Shift-Enter | Ctrl-Shift-X |
| Close the pane | Cmd-W | Ctrl-Shift-W |

You can also click a pane to go to it, and drag the line between two panes to
resize them. The panes you are not in are dimmed.

## Windows

Open a window with Cmd-N (Ctrl-Shift-N on Windows and Linux). It opens where
the last one was, at the size it had. The size of the very first one is set
in the **Window** section of the settings.

On macOS and Windows the tabs take the title bar's place. Drag an empty part
of the bar, or the name of a tab, to move the window. If you prefer a title
bar above the tabs, turn off **Tabs in the title bar** in the same section;
it applies to new windows.

Closing a window ends what runs in it. Quitting hideTerm does not: see
[Quitting and updates](sessions.md).
