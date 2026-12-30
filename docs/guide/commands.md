# Commands and notifications

hideTerm knows where each command you run starts and ends, and how it ended.
It works by itself with **zsh**, **fish** and **bash 4 or later**. This is the
*shell integration*, and it does not touch your shell's own files.

The bash that comes with macOS is too old for it. zsh, the default shell
there, works, and so does a newer bash from Homebrew.

## See how a command ended

A dot beside each prompt is **green** when its command succeeded and **red**
when it failed.

![Commands in zsh, each prompt marked with a green or a red dot](../assets/shell-integration.webp)

Put the mouse over a command or its output to see its *block*: how it ended,
how long it took, and buttons to:

- **Copy Output**, without selecting anything;
- **Copy Command**;
- **Rerun** it, when the shell is waiting for a command;
- **Select** all of it.

![A failed command's block, with its status, its time and its buttons](../assets/command-blocks.webp)

To hide the blocks and keep the rest, turn off **Command blocks** in the
**Terminal** section of the settings.

## Move between commands

| To | macOS | Windows and Linux |
|---|---|---|
| Jump to the command before | Cmd-Shift-↑ | Ctrl-Shift-↑ |
| Jump to the command after | Cmd-Shift-↓ | Ctrl-Shift-↓ |
| Copy what the last command printed | Cmd-Shift-A | Ctrl-Alt-Shift-A |

## Be told when a command ends

Start something long and go do something else: when a command that ran for 10
seconds or more ends, hideTerm shows a notification saying whether it worked.
It only does so when you are not looking at that pane. Click the notification
to go to it.

When a pane sends many in a row, the first ones show and the rest become one,
which says how many there were.

The **Notifications** section of the settings has these choices:

| Setting | What it does |
|---|---|
| **When a long command finishes** | How long a command has to run to count, or **Off** |
| **When a program asks** | Lets programs notify you, such as a build or an assistant that needs you |
| **When the bell rings** | Notifies you of the bell as well; off to begin with |
| **Play a sound** | The sound of the notifications |

**Send Test Notification** shows one right away. If nothing appears, see
[Troubleshooting](troubleshooting.md#notifications-do-not-show).

To send a notification from your own script:

```bash
printf '\e]9;Build done\a'
```

## The bell

When a program rings the bell, hideTerm plays the system's alert sound and
flashes the pane. Your shell does it too, for instance when you press
Backspace and there is nothing left to delete. Turn off **Sound** or **Flash**
under **Bell**, in the **Notifications** section.

## React to what programs print

A *trigger* watches the output for a pattern and acts when it shows up: it
colors the text, notifies you, rings the bell or runs a command.

![Build output where triggers color errors in red and a warning in yellow](../assets/triggers.webp)

Triggers are written in the [settings file](settings.md#the-settings-file).
This one paints the word "error" red:

```toml
[[triggers]]
regex = '\berror\b'
action = "highlight"
foreground = "#ff5555"
```

And this one tells you when a deploy is over:

```toml
[[triggers]]
regex = 'deployed (\S+)'
action = "notify"
message = 'Deployed \1'
```

See [everything a trigger can do](../CONFIGURATION.md#triggers).
