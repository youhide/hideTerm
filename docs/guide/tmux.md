# tmux and SSH

## Use tmux with real tabs and splits

If you use [tmux](https://github.com/tmux/tmux), start it with `-CC`. Its
windows become tabs in hideTerm, and its panes become splits: no prefix key,
and your usual shortcuts work.

```bash
tmux -CC
```

To go back to a session that is already running:

```bash
tmux -CC attach
```

And to one on a server:

```bash
ssh server -t tmux -CC attach
```

![A tmux session whose windows are tabs and whose two panes are a split](../assets/tmux.webp)

- A new tab opens a tmux window, and a split splits the tmux pane.
- Closing a pane or a tab closes it in tmux too.
- The tab where you ran `tmux` stays open and says that the session is
  attached. Press **Esc** there to detach: the tabs close and the session
  keeps running, ready for the next `attach`.

Dragging the line between two tmux panes moves it only in hideTerm for now:
tmux keeps its own sizes.

## See how commands ended on a server

On a server, hideTerm cannot load its [shell integration](commands.md) by
itself. To have the marks, the blocks and the jumps there as well, copy the
file for the server's shell from
[`shell-integration`](https://github.com/youhide/hideTerm/tree/main/shell-integration)
to your home folder on the server, and load it at the end of the shell's
startup file:

| Shell | File | Startup file | Line to add |
|---|---|---|---|
| bash | `hideterm.bash` | `~/.bashrc` | `source ~/hideterm.bash` |
| zsh | `hideterm.zsh` | `~/.zshrc` | `source ~/hideterm.zsh` |
| fish | `hideterm.fish` | `~/.config/fish/config.fish` | `source ~/hideterm.fish` |

## A profile for a server

A [profile](settings.md#profiles) can connect by itself: create one, and write
`ssh server` in **Command**, in its **Terminal** section. Then pick **New Tab
with Profile** in the command palette. Give it a theme of its own and you will
always know which tab is the server.
