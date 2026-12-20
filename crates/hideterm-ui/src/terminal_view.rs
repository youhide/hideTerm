use std::rc::Rc;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    BorderStyle, Bounds, Context, FocusHandle, Font, Hsla, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, Pixels, Render, Task, TextAlign, TextRun, Window, canvas, div, fill, font,
    outline, point, prelude::*, px, rgb, size,
};
use hideterm_mux::{Pane, PaneEvent, PtySize};

use crate::input::key_to_bytes;

// TODO(M3): take colors and font from the user's profile.
const BACKGROUND: u32 = 0x1e1e2e;
const FOREGROUND: u32 = 0xcdd6f4;
const CURSOR: u32 = 0xf5e0dc;
const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = 18.;
const PADDING: f32 = 8.;

#[cfg(target_os = "macos")]
const FONT_FAMILY: &str = "Menlo";
#[cfg(target_os = "windows")]
const FONT_FAMILY: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const FONT_FAMILY: &str = "DejaVu Sans Mono";

/// A terminal pane in a window: draws the screen, sends keys to the process,
/// and keeps the PTY's size in step with the window.
pub struct TerminalView {
    pane: Rc<Pane>,
    focus_handle: FocusHandle,
    _events: Task<()>,
}

impl TerminalView {
    /// Shows `pane`, redrawing whenever `events` reports a change and closing
    /// the window when the process exits.
    pub fn new(
        pane: Pane,
        mut events: UnboundedReceiver<PaneEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let events_task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                // Coalesce whatever else is pending into a single redraw.
                let mut exited = event == PaneEvent::Exited;
                while let Ok(event) = events.try_recv() {
                    exited |= event == PaneEvent::Exited;
                }
                let updated = this.update_in(cx, |_, window, cx| {
                    if exited {
                        window.remove_window();
                    } else {
                        cx.notify();
                    }
                });
                if exited || updated.is_err() {
                    break;
                }
            }
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            pane: Rc::new(pane),
            focus_handle,
            _events: events_task,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let Some(bytes) = key_to_bytes(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            keystroke.modifiers,
        ) else {
            return;
        };
        cx.stop_propagation();
        if let Err(error) = self.pane.write(&bytes) {
            log::warn!("failed to send input to the terminal: {error:#}");
        }
    }

    fn on_mouse_down(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let pane = self.pane.clone();
        let style = TextStyle::new(font(FONT_FAMILY));

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .size_full()
            .p(px(PADDING))
            .bg(rgb(BACKGROUND))
            .child(
                canvas(
                    {
                        let pane = pane.clone();
                        let style = style.clone();
                        move |bounds, window, _| {
                            let cell = style.cell_size(window);
                            pane_size_fits(&pane, bounds, cell);
                            cell
                        }
                    },
                    move |bounds, cell, window, cx| {
                        paint_screen(&pane, &style, bounds, cell, focused, window, cx);
                    },
                )
                .size_full(),
            )
    }
}

/// Font and colors for drawing the grid.
#[derive(Clone)]
struct TextStyle {
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
    foreground: Hsla,
    background: Hsla,
    cursor: Hsla,
}

impl TextStyle {
    fn new(font: Font) -> Self {
        Self {
            font,
            font_size: px(FONT_SIZE),
            line_height: px(LINE_HEIGHT),
            foreground: rgb(FOREGROUND).into(),
            background: rgb(BACKGROUND).into(),
            cursor: rgb(CURSOR).into(),
        }
    }

    /// The size of one grid cell: the font's advance width by the line height.
    fn cell_size(&self, window: &Window) -> gpui::Size<Pixels> {
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&self.font);
        let width = text_system
            .advance(font_id, self.font_size, 'm')
            .map(|advance| advance.width)
            .unwrap_or(self.font_size * 0.6);
        size(width, self.line_height)
    }

    fn run(&self, len: usize, color: Hsla) -> TextRun {
        TextRun {
            len,
            font: self.font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        }
    }
}

/// Resizes the pane to as many cells as fit in `bounds`.
fn pane_size_fits(pane: &Pane, bounds: Bounds<Pixels>, cell: gpui::Size<Pixels>) {
    let cols = (bounds.size.width / cell.width).floor().max(1.) as u16;
    let rows = (bounds.size.height / cell.height).floor().max(1.) as u16;
    if let Err(error) = pane.resize(PtySize { cols, rows }) {
        log::warn!("failed to resize the terminal: {error:#}");
    }
}

// TODO(M2): colors and attributes per cell, wide characters, selection.
fn paint_screen(
    pane: &Pane,
    style: &TextStyle,
    bounds: Bounds<Pixels>,
    cell: gpui::Size<Pixels>,
    focused: bool,
    window: &mut Window,
    cx: &mut gpui::App,
) {
    let terminal = pane.terminal();
    let grid = terminal.grid();
    let cell_origin =
        |x: usize, y: usize| bounds.origin + point(cell.width * x as f32, cell.height * y as f32);
    let mut paint_text = |text: String, x: usize, y: usize, color: Hsla, window: &mut Window| {
        let run = style.run(text.len(), color);
        let line =
            window
                .text_system()
                .shape_line(text.into(), style.font_size, &[run], Some(cell.width));
        if let Err(error) = line.paint(
            cell_origin(x, y),
            cell.height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            log::warn!("failed to draw a line: {error:#}");
        }
    };

    for y in 0..grid.rows() {
        let text: String = grid.row(y).iter().map(|cell| cell.c).collect();
        if !text.trim_end().is_empty() {
            paint_text(text, 0, y, style.foreground, window);
        }
    }

    let cursor = terminal.cursor();
    let cursor_bounds = Bounds::new(cell_origin(cursor.x, cursor.y), cell);
    if focused {
        // A block cursor, with the character under it drawn in the
        // background color so it stays readable.
        window.paint_quad(fill(cursor_bounds, style.cursor));
        let c = grid.row(cursor.y)[cursor.x].c;
        if c != ' ' {
            paint_text(c.to_string(), cursor.x, cursor.y, style.background, window);
        }
    } else {
        window.paint_quad(outline(cursor_bounds, style.cursor, BorderStyle::Solid));
    }
}
