//! hideTerm: a GPU-accelerated, cross-platform terminal.

mod input;
mod terminal_view;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions,
    prelude::*, px, size,
};
use gpui_platform::application;
use hideterm_mux::{Pane, PtySize};

use crate::terminal_view::{Copy, KEY_CONTEXT, Paste, SelectAll, TerminalView};

actions!(hideterm, [Quit]);

/// The size the shell starts with; the window corrects it on the first frame.
const INITIAL_SIZE: PtySize = PtySize { cols: 80, rows: 24 };

/// Copy, paste and select all. Elsewhere than macOS they take Shift as well,
/// because Ctrl+C and Ctrl+V belong to the program in the terminal.
// TODO(M3): let the user change key bindings.
fn bind_terminal_keys(cx: &mut App) {
    let context = Some(KEY_CONTEXT);
    if cfg!(target_os = "macos") {
        cx.bind_keys([
            KeyBinding::new("cmd-c", Copy, context),
            KeyBinding::new("cmd-v", Paste, context),
            KeyBinding::new("cmd-a", SelectAll, context),
        ]);
    } else {
        cx.bind_keys([
            KeyBinding::new("ctrl-shift-c", Copy, context),
            KeyBinding::new("ctrl-shift-v", Paste, context),
            KeyBinding::new("shift-insert", Paste, context),
            KeyBinding::new("ctrl-shift-a", SelectAll, context),
        ]);
    }
}

fn main() {
    env_logger::init();

    application().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        bind_terminal_keys(cx);
        cx.set_menus([Menu::new("hideTerm").items([MenuItem::action("Quit hideTerm", Quit)])]);

        // Closing the last window quits, on every platform.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let (events_tx, events_rx) = futures::channel::mpsc::unbounded();
        let pane = match Pane::spawn(None, INITIAL_SIZE, move |event| {
            let _ = events_tx.unbounded_send(event);
        }) {
            Ok(pane) => pane,
            Err(error) => {
                eprintln!("hideterm: could not start the shell: {error:#}");
                cx.quit();
                return;
            }
        };

        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("hideTerm".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| TerminalView::new(pane, events_rx, window, cx)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
