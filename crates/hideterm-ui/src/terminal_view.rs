use std::rc::Rc;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    BorderStyle, Bounds, ClipboardItem, Context, FocusHandle, Font, FontStyle, FontWeight, Hsla,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, Pixels, Render, Rgba, ScrollEvent,
    StrikethroughStyle, Task, TextAlign, TextRun, UnderlineStyle, Window, canvas, div, fill, font,
    outline, point, prelude::*, px, size,
};
use hideterm_core::{
    Cell, Color, CursorShape, Flags, Modes, MouseMode, Palette, Rgb, Row, Style, Terminal, Width,
};
use hideterm_mux::{Pane, PaneEvent, PtySize};

use crate::input::key_to_bytes;

// TODO(M3): take the font from the user's profile.
const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = 18.;
const PADDING: f32 = 8.;
/// How much of the text color dim (faint) text keeps.
const DIM_OPACITY: f32 = 0.6;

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
    /// Scroll distance not yet turned into whole lines.
    pending_scroll: Pixels,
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
            while let Some(first) = events.next().await {
                // Handle everything pending at once, with a single redraw.
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let exited = batch.contains(&PaneEvent::Exited);
                let updated = this.update_in(cx, |_, window, cx| {
                    for event in batch {
                        match event {
                            PaneEvent::TitleChanged(title) => {
                                let title = if title.is_empty() { "hideTerm" } else { &title };
                                window.set_window_title(title);
                            }
                            PaneEvent::ClipboardStore(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                            // TODO(M4): visual bell and notifications.
                            PaneEvent::Bell | PaneEvent::Changed | PaneEvent::Exited => {}
                        }
                    }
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
            pending_scroll: px(0.),
            _events: events_task,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let app_cursor = self.pane.terminal().modes().contains(Modes::APP_CURSOR);
        let Some(bytes) = key_to_bytes(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            keystroke.modifiers,
            app_cursor,
        ) else {
            return;
        };
        cx.stop_propagation();
        // Typing brings the view back to the live screen.
        self.pane.terminal().scroll_to_bottom();
        self.write(&bytes);
        cx.notify();
    }

    fn on_mouse_down(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_handle.focus(window, cx);
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_height = px(LINE_HEIGHT);
        self.pending_scroll += event.delta.pixel_delta(line_height).y;
        let lines = (self.pending_scroll / line_height) as isize;
        if lines == 0 {
            return;
        }
        self.pending_scroll -= line_height * lines as f32;

        let mut terminal = self.pane.terminal();
        let modes = terminal.modes();
        if terminal.is_alternate_screen()
            && terminal.mouse_mode() == MouseMode::None
            && modes.contains(Modes::ALTERNATE_SCROLL)
        {
            // Full-screen programs without mouse support (less, man) get
            // arrow keys instead.
            let key: &[u8] = match (lines > 0, modes.contains(Modes::APP_CURSOR)) {
                (true, false) => b"\x1b[A",
                (true, true) => b"\x1bOA",
                (false, false) => b"\x1b[B",
                (false, true) => b"\x1bOB",
            };
            drop(terminal);
            self.write(&key.repeat(lines.unsigned_abs()));
        } else {
            // TODO(M2): report the wheel to programs that ask for mouse events.
            terminal.scroll_display(lines);
            drop(terminal);
            cx.notify();
        }
    }

    fn write(&self, bytes: &[u8]) {
        if let Err(error) = self.pane.write(bytes) {
            log::warn!("failed to send input to the terminal: {error:#}");
        }
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let pane = self.pane.clone();
        let background = to_hsla(pane.terminal().palette().background);
        let style = TextStyle::new(font(FONT_FAMILY));

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .size_full()
            .p(px(PADDING))
            .bg(background)
            .child(
                canvas(
                    {
                        let pane = pane.clone();
                        let style = style.clone();
                        move |bounds, window, _| {
                            let cell = style.cell_size(window);
                            fit_pane_to(&pane, bounds, cell);
                            cell
                        }
                    },
                    move |bounds, cell, window, cx| {
                        let terminal = pane.terminal();
                        let painter = Painter {
                            terminal: &terminal,
                            style: &style,
                            origin: bounds.origin,
                            cell,
                        };
                        painter.paint(focused, window, cx);
                    },
                )
                .size_full(),
            )
    }
}

/// The font and metrics for drawing the grid.
#[derive(Clone)]
struct TextStyle {
    font: Font,
    font_size: Pixels,
    line_height: Pixels,
}

impl TextStyle {
    fn new(font: Font) -> Self {
        Self {
            font,
            font_size: px(FONT_SIZE),
            line_height: px(LINE_HEIGHT),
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
}

/// Resizes the pane to as many cells as fit in `bounds`.
fn fit_pane_to(pane: &Pane, bounds: Bounds<Pixels>, cell: gpui::Size<Pixels>) {
    let cols = (bounds.size.width / cell.width).floor().max(1.) as u16;
    let rows = (bounds.size.height / cell.height).floor().max(1.) as u16;
    if let Err(error) = pane.resize(PtySize { cols, rows }) {
        log::warn!("failed to resize the terminal: {error:#}");
    }
}

fn to_hsla(rgb: Rgb) -> Hsla {
    Rgba {
        r: f32::from(rgb.r) / 255.,
        g: f32::from(rgb.g) / 255.,
        b: f32::from(rgb.b) / 255.,
        a: 1.,
    }
    .into()
}

/// The colors a cell is actually drawn with, after inverse, hidden and dim.
struct CellColors {
    fg: Hsla,
    bg: Option<Hsla>,
    underline: Hsla,
}

fn cell_colors(style: &Style, palette: &Palette) -> CellColors {
    let mut fg = palette.resolve(style.fg, palette.foreground);
    let mut bg = palette.resolve(style.bg, palette.background);
    let mut has_bg = style.bg != Color::Default;
    if style.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
        has_bg = true;
    }
    if style.flags.contains(Flags::HIDDEN) {
        fg = bg;
    }
    let mut fg = to_hsla(fg);
    if style.flags.contains(Flags::DIM) {
        fg = fg.opacity(DIM_OPACITY);
    }
    let underline = match style.underline_color {
        Color::Default => fg,
        color => to_hsla(palette.resolve(color, palette.foreground)),
    };
    CellColors {
        fg,
        bg: has_bg.then(|| to_hsla(bg)),
        underline,
    }
}

/// Draws one frame of a terminal.
struct Painter<'a> {
    terminal: &'a Terminal,
    style: &'a TextStyle,
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
}

impl Painter<'_> {
    fn paint(&self, focused: bool, window: &mut Window, cx: &mut gpui::App) {
        for y in 0..self.terminal.rows() {
            let row = self.terminal.visible_row(y);
            self.paint_backgrounds(row, y, window);
            self.paint_text(row, y, window, cx);
        }
        if self.terminal.cursor_visible() {
            self.paint_cursor(focused, window, cx);
        }
    }

    fn cell_origin(&self, x: usize, y: usize) -> gpui::Point<Pixels> {
        self.origin + point(self.cell.width * x as f32, self.cell.height * y as f32)
    }

    /// Fills each run of cells that share a non-default background.
    fn paint_backgrounds(&self, row: &Row, y: usize, window: &mut Window) {
        let palette = self.terminal.palette();
        let cells = row.cells();
        let mut x = 0;
        while x < cells.len() {
            let Some(bg) = cell_colors(&cells[x].style, palette).bg else {
                x += 1;
                continue;
            };
            let start = x;
            while x < cells.len() && cell_colors(&cells[x].style, palette).bg == Some(bg) {
                x += 1;
            }
            let width = self.cell.width * (x - start) as f32;
            let bounds = Bounds::new(self.cell_origin(start, y), size(width, self.cell.height));
            window.paint_quad(fill(bounds, bg));
        }
    }

    /// Draws the row's text. Single-width cells are shaped together, with one
    /// run per style; each wide character is drawn on its own, so it can take
    /// two cells.
    fn paint_text(&self, row: &Row, y: usize, window: &mut Window, cx: &mut gpui::App) {
        let cells = row.cells();
        let mut x = 0;
        while x < cells.len() {
            if cells[x].width == Width::Wide {
                self.paint_cells(&cells[x..=x], x, y, Some(self.cell.width * 2.), window, cx);
                x += 1;
                continue;
            }
            if cells[x].width == Width::Spacer {
                x += 1;
                continue;
            }
            let start = x;
            while x < cells.len() && cells[x].width == Width::Single {
                x += 1;
            }
            if cells[start..x]
                .iter()
                .any(|cell| cell.c != ' ' || !cell.style.flags.is_empty())
            {
                self.paint_cells(
                    &cells[start..x],
                    start,
                    y,
                    Some(self.cell.width),
                    window,
                    cx,
                );
            }
        }
    }

    fn paint_cells(
        &self,
        cells: &[Cell],
        x: usize,
        y: usize,
        force_width: Option<Pixels>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let palette = self.terminal.palette();
        let mut text = String::new();
        let mut runs: Vec<TextRun> = Vec::new();
        for cell in cells {
            let start = text.len();
            cell.push_text(&mut text);
            let run = self.text_run(&cell.style, palette, text.len() - start);
            match runs.last_mut() {
                Some(last) if same_look(last, &run) => last.len += run.len,
                _ => runs.push(run),
            }
        }
        let line =
            window
                .text_system()
                .shape_line(text.into(), self.style.font_size, &runs, force_width);
        if let Err(error) = line.paint(
            self.cell_origin(x, y),
            self.cell.height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            log::warn!("failed to draw a line: {error:#}");
        }
    }

    // TODO(M2): draw double, dotted and dashed underlines as such.
    fn text_run(&self, style: &Style, palette: &Palette, len: usize) -> TextRun {
        let colors = cell_colors(style, palette);
        let flags = style.flags;
        let mut font = self.style.font.clone();
        if flags.contains(Flags::BOLD) {
            font.weight = FontWeight::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: colors.fg,
            background_color: None,
            underline: flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(colors.underline),
                    wavy: flags.contains(Flags::CURLY_UNDERLINE),
                }),
            strikethrough: flags
                .contains(Flags::STRIKETHROUGH)
                .then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(colors.fg),
                }),
        }
    }

    fn paint_cursor(&self, focused: bool, window: &mut Window, cx: &mut gpui::App) {
        let cursor = self.terminal.cursor();
        let row = self.terminal.grid().row(cursor.y);
        let cell = &row[cursor.x];
        let width = if cell.width == Width::Wide {
            self.cell.width * 2.
        } else {
            self.cell.width
        };
        let origin = self.cell_origin(cursor.x, cursor.y);
        let palette = self.terminal.palette();
        let color = to_hsla(palette.cursor);

        if !focused {
            let bounds = Bounds::new(origin, size(width, self.cell.height));
            window.paint_quad(outline(bounds, color, BorderStyle::Solid));
            return;
        }
        match self.terminal.cursor_shape() {
            CursorShape::Block => {
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, self.cell.height)),
                    color,
                ));
                // Redraw the character on top in the background color, so it
                // stays readable.
                if cell.c != ' ' {
                    let mut style = cell.style;
                    style.fg = Color::Rgb(
                        palette.background.r,
                        palette.background.g,
                        palette.background.b,
                    );
                    style
                        .flags
                        .remove(Flags::INVERSE | Flags::HIDDEN | Flags::DIM);
                    let cursor_cell = Cell::new(cell.c, style, cell.width);
                    let force = Some(width);
                    self.paint_cells(
                        std::slice::from_ref(&cursor_cell),
                        cursor.x,
                        cursor.y,
                        force,
                        window,
                        cx,
                    );
                }
            }
            CursorShape::Underline => {
                let bar = Bounds::new(
                    origin + point(px(0.), self.cell.height - px(2.)),
                    size(width, px(2.)),
                );
                window.paint_quad(fill(bar, color));
            }
            CursorShape::Bar => {
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(2.), self.cell.height)),
                    color,
                ));
            }
        }
    }
}

/// Whether two runs can be merged into one: everything but the length matches.
fn same_look(a: &TextRun, b: &TextRun) -> bool {
    a.font == b.font
        && a.color == b.color
        && a.underline == b.underline
        && a.strikethrough == b.strikethrough
}
