//! hideTerm: a GPU-accelerated, cross-platform terminal.

mod terminal_view;

use gpui::{
    App, Bounds, KeyBinding, Menu, MenuItem, WindowBounds, WindowOptions, actions, prelude::*, px,
    size,
};
use gpui_platform::application;
use hideterm_core::Terminal;

use crate::terminal_view::TerminalView;

actions!(hideterm, [Quit]);

const COLS: usize = 100;
const ROWS: usize = 30;

/// Shown until milestone M1 connects the window to a real shell.
const BANNER: &str = concat!(
    "hideTerm ",
    env!("CARGO_PKG_VERSION"),
    "\r\n\r\n",
    "M0: the window, the GPU renderer and the terminal core are wired together.\r\n",
    "M1 connects this grid to your shell.\r\n",
);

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

        let mut terminal = Terminal::new(COLS, ROWS);
        terminal.advance(BANNER.as_bytes());

        let bounds = Bounds::centered(None, size(px(900.), px(600.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| cx.new(|_| TerminalView::new(terminal)),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
