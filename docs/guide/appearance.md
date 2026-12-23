# Themes and appearance

Everything here is in the settings: Cmd-, on macOS, Ctrl-, on Windows and
Linux. Changes apply at once.

## Themes

The **Appearance** section shows each theme as a small terminal. Click one to
use it.

![The gallery of themes in the settings](../assets/settings.webp)

With **Match System**, you pick one theme for light mode and one for dark mode,
and hideTerm changes with your system. **Always the Same** keeps one theme.

These come with hideTerm: Alucard, Catppuccin Latte, Catppuccin Mocha, Dracula,
Gruvbox Dark, iTerm2 Default, Nord, One Dark, Solarized Dark, Solarized Light
and Tokyo Night.

To try a theme without changing your settings, open the command palette and
type "theme". It lasts until you quit.

### Add a theme

hideTerm reads `.itermcolors` files, a common format for terminal colors. Use
one you already have, or choose among the hundreds in
[this collection](https://github.com/mbadolato/iTerm2-Color-Schemes), and put
the file in the `themes` folder:

| System | Folder |
|---|---|
| macOS and Linux | `~/.config/hideterm/themes` |
| Windows | `%APPDATA%\hideterm\themes` |

Create the folder if it is not there. The theme shows up in the gallery with
the file's name. You can also [write a theme](../CONFIGURATION.md#themes).

## Font

In the **Text** section, choose among the monospace fonts on your computer, the
size and the space between lines. A preview shows the result.

![The Text section of the settings, with a preview](../assets/settings-text.webp)

**Ligatures** draws combinations such as `->` and `!=` as single symbols, if
the font has them. It is off to begin with.

If icons in your prompt show as empty boxes, the font does not have them: see
[Troubleshooting](troubleshooting.md#symbols-show-as-boxes).

## Transparency and blur

In the **Appearance** section:

- **Background opacity** lets you see through the window. The text stays solid.
- **Blur behind the window** blurs what shows through. macOS has a **Blur
  radius**, and Windows a **Blur material**: Acrylic or, on Windows 11, Mica.
  On Linux it depends on your desktop.

## A picture behind the text

Under **Background picture**, click **Choose…** and pick an image. **Picture
strength** sets how much of it shows, and **Picture fit** how it fills the
pane. PNG, JPEG, GIF, BMP and WebP files work.

## Cursor

The **Cursor** section has its shape (block, bar or underline), whether it
blinks, and whether it glides to where it goes or jumps there. Programs can
change the cursor while they run, as `vim` does.
