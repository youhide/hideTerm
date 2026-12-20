//! hideTerm: a GPU-accelerated, cross-platform terminal.

mod input;
mod terminal_view;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, TitlebarOptions, WindowBounds, WindowOptions, actions,
    prelude::*, px, size,
};
use gpui_platform::application;
use hideterm_mux::{Pane, PtySize};

use crate::terminal_view::TerminalView;

actions!(hideterm, [Quit]);

/// The size the shell starts with; the window corrects it on the first frame.
const INITIAL_SIZE: PtySize = PtySize { cols: 80, rows: 24 };

fn main() {
    env_logger::init();

    application().run(|cx: &mut App| {
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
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
