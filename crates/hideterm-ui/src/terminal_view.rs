use gpui::{Context, IntoElement, Render, Window, div, prelude::*, px, rgb};
use hideterm_core::Terminal;

// TODO(M3): take colors and font from the user's profile.
const BACKGROUND: u32 = 0x1e1e2e;
const FOREGROUND: u32 = 0xcdd6f4;
const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = 18.;

#[cfg(target_os = "macos")]
const FONT_FAMILY: &str = "Menlo";
#[cfg(target_os = "windows")]
const FONT_FAMILY: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const FONT_FAMILY: &str = "DejaVu Sans Mono";

/// Draws a [`Terminal`]'s grid, one text line per row.
// TODO(M1): draw cells directly (colors, cursor, selection) instead of whole lines.
pub struct TerminalView {
    terminal: Terminal,
}

impl TerminalView {
    pub fn new(terminal: Terminal) -> Self {
        Self { terminal }
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let grid = self.terminal.grid();
        div()
            .size_full()
            .p_2()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(FOREGROUND))
            .font_family(FONT_FAMILY)
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .children((0..grid.rows()).map(|y| {
                div()
                    .h(px(LINE_HEIGHT))
                    .whitespace_nowrap()
                    .child(grid.row_text(y))
            }))
    }
}
