# Hotkey window

The hotkey window is a terminal that drops down from the top of the screen
when you press a shortcut, whatever app you are in. Press the shortcut again
and it goes away, with everything in it still running.

## Set it up

1. Open the settings and go to **Hotkey Window**.
2. Click **Set Shortcut…** and press the keys you want, such as Alt-Space.
   They need Ctrl, Alt or Cmd, unless you use an F key.
3. Press the shortcut to try it.

To turn the hotkey window off, click the shortcut and press Backspace.

## Change how it behaves

| Setting | What it does |
|---|---|
| **Height** | How much of the screen it covers |
| **Hide when you click elsewhere** | Turn it off to keep the window up until you press the shortcut again |
| **Profile** | The [profile](settings.md#profiles) its tabs open with |

## Good to know

- It is a terminal like the others: it has tabs, splits and the same
  shortcuts.
- While a shortcut is set, hideTerm keeps running after you close its last
  window, so that the shortcut goes on working.
- What runs in it ends when you quit hideTerm, unlike in the other windows.
- On Linux it needs X11. With Wayland it is not available yet, and the
  settings say so.
