# Working with text

## Select and copy

Drag to select. Double-click selects a word, and a third click the whole line.
Dragging past the top or the bottom of the pane scrolls as you select.

What you select is copied right away. If you would rather copy yourself, turn
off **Copy on select** in the **Terminal** section of the settings and use
Cmd-C (Ctrl-Shift-C on Windows and Linux).

Some programs, such as `vim`, `htop` or `tmux`, use the mouse themselves. Hold
**Shift** while you drag to select text there.

## Paste

Paste with Cmd-V (Ctrl-Shift-V or Shift-Insert on Windows and Linux). A middle
click pastes too: on Linux, the text you selected last; on macOS and Windows,
the clipboard.

## Scroll

Scroll with the trackpad or the wheel to see what went by. hideTerm keeps
10,000 lines in each pane; **Scrollback** in the **Terminal** section of the
settings changes that.

**Clear Scrollback**, Cmd-K (Ctrl-Shift-K), throws away the lines above the
screen.

## Find

Press Cmd-F (Ctrl-Shift-F) and type. Every match is highlighted, on the screen
and in the lines above it, and the bar shows how many there are. If you had
something selected, the search starts with it.

| To | Press |
|---|---|
| Go to the match before (older) | Enter, or Cmd-G (F3 on Windows and Linux) |
| Go to the match after (newer) | Shift-Enter, or Cmd-Shift-G (Shift-F3) |
| Tell capital letters apart | The **Aa** button |
| Close the bar | Esc |

## Open links and files

Hold **Cmd** (**Ctrl** on Windows and Linux) and the links under the mouse are
underlined. Click one to open it. A web address opens in your browser.

A program can hide any address behind any text, so hideTerm asks before it
opens a link meant for another app, or a file that can run as a program.

File paths work too, when the file exists. If a line number follows the path,
as in `src/main.rs:12:5` in a compiler's error, your editor opens right at
that line.

![Search results with a file path underlined, ready to open in the editor](../assets/open-file.webp)

To choose the editor, write its name in **Open files with**, in the
**Terminal** section of the settings: `code`, `cursor`, `zed`, `subl`,
`idea`, `nvim`, `vim` and others. Left empty, the file opens in the app your
system picks. An editor that runs in the terminal, such as `nvim`, opens in a
new tab. See [every way to set it](../CONFIGURATION.md#opening-files).

## Copy without the mouse

**Quick Select** puts a label on everything on the screen that is worth
copying: web addresses, file paths, git hashes, IP addresses, UUIDs and long
numbers. Press Cmd-Shift-Space (Ctrl-Shift-Space), then type a label:

- **the label** copies the text;
- **the label with Shift** opens a web address or a file, and types anything
  else at the prompt.

Esc, or any key that is no label, puts the labels away.

![Quick Select's labels over git hashes, web addresses and file paths](../assets/quick-select.webp)

## Look back in time

**Instant Replay** shows the screen as it was moments ago, even after a
program cleared it. Press Cmd-Alt-B (Ctrl-Shift-B), then:

| Press | To go |
|---|---|
| ← → | One step back or forward |
| Shift-← Shift-→ | Five seconds back or forward |
| Home, End | To the oldest moment, or the latest |
| Esc | Back to now |

The wheel and the timeline at the bottom work too. Nothing stops while you
look, and typing brings you back to now.

![Instant Replay showing a screen from seconds ago, with a timeline along the bottom](../assets/instant-replay.webp)

Each pane remembers its last 8 MB of output. **Instant replay**, in the
**Terminal** section of the settings, keeps more, less or nothing.

## Pictures

Programs that draw pictures in the terminal work in hideTerm, among them
`imgcat`, `kitten icat`, `chafa` and `img2sixel`. The pictures scroll with the
text.

![The hideTerm logo and a colorful wave drawn in the terminal](../assets/images.webp)

## Make the text bigger or smaller

Cmd-= and Cmd-- (Ctrl-= and Ctrl--) change the size of the text until you
quit, and Cmd-0 (Ctrl-0) goes back. To change it for good, use **Size** in the
**Text** section of the settings.
