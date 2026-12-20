use std::borrow::Cow;
use std::cell::Cell as StdCell;
use std::ops::Range;
use std::rc::Rc;

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, BorderStyle, Bounds, ClipboardItem, Context, DispatchPhase, ElementInputHandler,
    EntityInputHandler, FocusHandle, Font, FontStyle, FontWeight, Hsla, IntoElement, KeyDownEvent,
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, Rgba,
    ScrollEvent, StrikethroughStyle, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle,
    WeakEntity, Window, actions, canvas, div, fill, font, outline, point, prelude::*, px, size,
};
use hideterm_core::{
    Cell, Color, CursorShape, Flags, Modes, MouseAction, MouseMode, MouseReport, Palette, Rgb, Row,
    SelectionKind, Side, Style, Terminal, Width,
};
use hideterm_mux::{Pane, PaneEvent, PtySize};

use crate::input::{KeyOptions, key_to_bytes};

// TODO(M3): take the font from the user's profile.
const FONT_SIZE: f32 = 14.;
const LINE_HEIGHT: f32 = 18.;
const PADDING: f32 = 8.;
/// How much of the text color dim (faint) text keeps.
const DIM_OPACITY: f32 = 0.6;
/// Selecting text copies it, as in iTerm2.
// TODO(M3): make this a setting.
const COPY_ON_SELECT: bool = true;
/// Whether Option is Meta on macOS. Off, as in iTerm2, so Option types
/// accented and special characters.
// TODO(M3): make this a profile setting.
const OPTION_AS_META: bool = false;

actions!(terminal, [Copy, Paste, SelectAll]);

/// The key context terminal shortcuts are bound in.
pub const KEY_CONTEXT: &str = "Terminal";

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
    /// Where the grid was last drawn, to turn mouse positions into cells.
    layout: Rc<StdCell<Option<GridLayout>>>,
    /// Scroll distance not yet turned into whole lines.
    pending_scroll: Pixels,
    /// The left button is down and dragging out a selection.
    selecting: bool,
    /// The button held down while the program receives mouse events.
    reported_button: Option<hideterm_core::MouseButton>,
    /// Text an input method is still composing, shown at the cursor.
    marked_text: Option<String>,
    _events: Task<()>,
}

/// Where the grid is in the window.
#[derive(Clone, Copy)]
struct GridLayout {
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    cols: usize,
    rows: usize,
}

/// A position over the grid: a cell, and which half of it.
#[derive(Clone, Copy)]
struct GridPosition {
    col: usize,
    row: usize,
    side: Side,
    /// Lines above (negative) or below (positive) the grid, when the mouse
    /// has left it.
    outside: isize,
}

impl GridLayout {
    fn position(&self, mouse: gpui::Point<Pixels>) -> GridPosition {
        let x = (mouse.x - self.origin.x) / self.cell.width;
        let y = (mouse.y - self.origin.y) / self.cell.height;
        let (col, side) = if x < 0. {
            (0, Side::Left)
        } else if x >= self.cols as f32 {
            (self.cols - 1, Side::Right)
        } else {
            let side = if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            };
            (x as usize, side)
        };
        let outside = if y < 0. {
            y.floor() as isize
        } else if y >= self.rows as f32 {
            (y - self.rows as f32).floor() as isize + 1
        } else {
            0
        };
        let row = (y.max(0.) as usize).min(self.rows - 1);
        GridPosition {
            col,
            row,
            side,
            outside,
        }
    }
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
            layout: Rc::default(),
            pending_scroll: px(0.),
            selecting: false,
            reported_button: None,
            marked_text: None,
            _events: events_task,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // While an input method composes, keys are its own.
        if self.marked_text.is_some() {
            return;
        }
        let keystroke = &event.keystroke;
        let options = KeyOptions {
            app_cursor: self.pane.terminal().modes().contains(Modes::APP_CURSOR),
            option_as_meta: OPTION_AS_META,
        };
        let Some(bytes) = key_to_bytes(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            keystroke.modifiers,
            options,
        ) else {
            // Plain text arrives through `replace_text_in_range`.
            return;
        };
        cx.stop_propagation();
        self.send_input(&bytes, cx);
    }

    /// Sends what the user typed, bringing the view back to the live screen.
    fn send_input(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        {
            let mut terminal = self.pane.terminal();
            terminal.scroll_to_bottom();
            terminal.clear_selection();
        }
        self.write(bytes);
        cx.notify();
    }

    /// Where the cursor is drawn, for the input method's candidate window.
    fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.layout.get()?;
        let cursor = self.pane.terminal().cursor();
        let origin = layout.origin
            + point(
                layout.cell.width * cursor.x as f32,
                layout.cell.height * cursor.y as f32,
            );
        Some(Bounds::new(origin, layout.cell))
    }

    // ----- Clipboard -----

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.pane.terminal().selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.pane.terminal().select_all();
        self.copy_selection_on_select(cx);
        cx.notify();
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = self.pane.terminal().paste_bytes(text);
        self.send_input(&bytes, cx);
    }

    /// Pastes the primary selection on Linux, the clipboard elsewhere.
    fn paste_primary(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let item = cx.read_from_primary();
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let item = cx.read_from_clipboard();
        if let Some(text) = item.and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    /// Puts what was just selected on the primary selection (Linux) and,
    /// with copy on select, on the clipboard.
    fn copy_selection_on_select(&self, cx: &mut Context<Self>) {
        let Some(text) = self.pane.terminal().selection_text() else {
            return;
        };
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        cx.write_to_primary(ClipboardItem::new_string(text.clone()));
        if COPY_ON_SELECT {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    // ----- Mouse -----

    /// Whether mouse events go to the program rather than selecting text.
    /// Holding Shift selects anyway, as in other terminals.
    fn reports_mouse(&self, modifiers: Modifiers) -> bool {
        !modifiers.shift && self.pane.terminal().mouse_mode() != MouseMode::None
    }

    fn report_mouse(
        &self,
        button: hideterm_core::MouseButton,
        action: MouseAction,
        position: GridPosition,
        modifiers: Modifiers,
    ) {
        let report = MouseReport {
            button,
            action,
            col: position.col,
            row: position.row,
            shift: modifiers.shift,
            alt: modifiers.alt,
            ctrl: modifiers.control,
        };
        let bytes = self.pane.terminal().mouse_report(&report);
        if let Some(bytes) = bytes {
            self.write(&bytes);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        let Some(layout) = self.layout.get() else {
            return;
        };
        let position = layout.position(event.position);

        if self.reports_mouse(event.modifiers) {
            let Some(button) = core_button(event.button) else {
                return;
            };
            self.reported_button = Some(button);
            self.report_mouse(button, MouseAction::Press, position, event.modifiers);
            return;
        }
        match event.button {
            MouseButton::Left => {
                let kind = match event.click_count {
                    0 | 1 => SelectionKind::Simple,
                    2 => SelectionKind::Word,
                    _ => SelectionKind::Line,
                };
                self.pane.terminal().start_selection(
                    kind,
                    position.col,
                    position.row,
                    position.side,
                );
                self.selecting = true;
                if kind != SelectionKind::Simple {
                    self.copy_selection_on_select(cx);
                }
                cx.notify();
            }
            MouseButton::Middle => self.paste_primary(cx),
            // TODO(M4): a context menu.
            _ => {}
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.get() else {
            return;
        };
        let position = layout.position(event.position);

        if self.selecting {
            let mut terminal = self.pane.terminal();
            // Dragging past the top or bottom scrolls.
            if position.outside != 0 {
                terminal.scroll_display(-position.outside.signum());
            }
            terminal.update_selection(position.col, position.row, position.side);
            drop(terminal);
            cx.notify();
            return;
        }
        if let Some(button) = self.reported_button {
            self.report_mouse(button, MouseAction::Move, position, event.modifiers);
        } else if position.outside == 0
            && event.pressed_button.is_none()
            && self.reports_mouse(event.modifiers)
        {
            let none = hideterm_core::MouseButton::None;
            self.report_mouse(none, MouseAction::Move, position, event.modifiers);
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.selecting && event.button == MouseButton::Left {
            self.selecting = false;
            self.copy_selection_on_select(cx);
            return;
        }
        let Some(button) = self.reported_button else {
            return;
        };
        if core_button(event.button) != Some(button) {
            return;
        }
        self.reported_button = None;
        if let Some(layout) = self.layout.get() {
            let position = layout.position(event.position);
            self.report_mouse(button, MouseAction::Release, position, event.modifiers);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line_height = px(LINE_HEIGHT);
        self.pending_scroll += event.delta.pixel_delta(line_height).y;
        let lines = (self.pending_scroll / line_height) as isize;
        if lines == 0 {
            return;
        }
        self.pending_scroll -= line_height * lines as f32;

        if self.reports_mouse(event.modifiers) {
            if let Some(layout) = self.layout.get() {
                let position = layout.position(event.position);
                let button = if lines > 0 {
                    hideterm_core::MouseButton::WheelUp
                } else {
                    hideterm_core::MouseButton::WheelDown
                };
                for _ in 0..lines.unsigned_abs() {
                    self.report_mouse(button, MouseAction::Press, position, event.modifiers);
                }
            }
            return;
        }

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

/// Text from the keyboard: plain typing, dead keys and input methods. The
/// terminal has no editable text of its own, so only the text being composed
/// (the marked text) is tracked.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let marked = self.marked_text.as_deref()?;
        let utf16: Vec<u16> = marked.encode_utf16().collect();
        let range = range.start.min(utf16.len())..range.end.min(utf16.len());
        *adjusted_range = Some(range.clone());
        Some(String::from_utf16_lossy(&utf16[range]))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self
            .marked_text
            .as_deref()
            .map_or(0, |text| text.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked_text.as_deref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        if !text.is_empty() {
            self.send_input(text.as_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = (!new_text.is_empty()).then(|| new_text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds()
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus_handle.is_focused(window);
        let pane = self.pane.clone();
        let background = to_hsla(effective_palette(&pane.terminal()).background);
        let style = TextStyle::new(font(FONT_FAMILY));
        let entity = cx.entity();
        let view = entity.downgrade();
        let layout = self.layout.clone();
        let focus_handle = self.focus_handle.clone();
        let marked_text = self.marked_text.clone();

        div()
            .track_focus(&self.focus_handle)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .cursor_text()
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
                        listen_to_mouse(view, window);
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, entity),
                            cx,
                        );
                        let terminal = pane.terminal();
                        layout.set(Some(GridLayout {
                            origin: bounds.origin,
                            cell,
                            cols: terminal.cols(),
                            rows: terminal.rows(),
                        }));
                        let palette = effective_palette(&terminal);
                        let painter = Painter {
                            terminal: &terminal,
                            palette: &palette,
                            style: &style,
                            origin: bounds.origin,
                            cell,
                        };
                        painter.paint(focused, marked_text.as_deref(), window, cx);
                    },
                )
                .size_full(),
            )
    }
}

/// Follows the mouse while a button is held, even outside the window, so
/// drags keep selecting and programs get their release.
fn listen_to_mouse(view: WeakEntity<TerminalView>, window: &mut Window) {
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseMoveEvent, phase, _, cx: &mut App| {
            if phase == DispatchPhase::Bubble {
                let _ = view.update(cx, |view, cx| view.on_mouse_move(event, cx));
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            let _ = view.update(cx, |view, cx| view.on_mouse_up(event, cx));
        }
    });
}

fn core_button(button: MouseButton) -> Option<hideterm_core::MouseButton> {
    match button {
        MouseButton::Left => Some(hideterm_core::MouseButton::Left),
        MouseButton::Middle => Some(hideterm_core::MouseButton::Middle),
        MouseButton::Right => Some(hideterm_core::MouseButton::Right),
        _ => None,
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

/// The terminal's palette, with the default colors swapped when the program
/// turned the screen to reverse video.
fn effective_palette(terminal: &Terminal) -> Cow<'_, Palette> {
    let palette = terminal.palette();
    if terminal.reverse_video() {
        let mut swapped = palette.clone();
        std::mem::swap(&mut swapped.foreground, &mut swapped.background);
        Cow::Owned(swapped)
    } else {
        Cow::Borrowed(palette)
    }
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
    /// The colors to draw with (see [`effective_palette`]).
    palette: &'a Palette,
    style: &'a TextStyle,
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
}

impl Painter<'_> {
    fn paint(&self, focused: bool, marked: Option<&str>, window: &mut Window, cx: &mut gpui::App) {
        let selection = to_hsla(self.palette.selection);
        for y in 0..self.terminal.rows() {
            let row = self.terminal.visible_row(y);
            self.paint_backgrounds(row, y, window);
            if let Some(columns) = self.terminal.selected_columns(y) {
                let width = self.cell.width * columns.len() as f32;
                let origin = self.cell_origin(columns.start, y);
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, self.cell.height)),
                    selection,
                ));
            }
            self.paint_text(row, y, window, cx);
        }
        if let Some(marked) = marked {
            self.paint_marked_text(marked, window, cx);
        } else if self.terminal.cursor_visible() {
            self.paint_cursor(focused, window, cx);
        }
    }

    /// Draws text an input method is composing over the cursor, underlined,
    /// as text editors do.
    fn paint_marked_text(&self, marked: &str, window: &mut Window, cx: &mut gpui::App) {
        let palette = self.palette;
        let cursor = self.terminal.cursor();
        let run = TextRun {
            len: marked.len(),
            font: self.style.font.clone(),
            color: to_hsla(palette.foreground),
            background_color: None,
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(to_hsla(palette.cursor)),
                wavy: false,
            }),
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            marked.to_owned().into(),
            self.style.font_size,
            &[run],
            None,
        );
        let origin = self.cell_origin(cursor.x, cursor.y);
        window.paint_quad(fill(
            Bounds::new(origin, size(line.width, self.cell.height)),
            to_hsla(palette.background),
        ));
        if let Err(error) = line.paint(origin, self.cell.height, TextAlign::Left, None, window, cx)
        {
            log::warn!("failed to draw composed text: {error:#}");
        }
    }

    fn cell_origin(&self, x: usize, y: usize) -> gpui::Point<Pixels> {
        self.origin + point(self.cell.width * x as f32, self.cell.height * y as f32)
    }

    /// Fills each run of cells that share a non-default background.
    fn paint_backgrounds(&self, row: &Row, y: usize, window: &mut Window) {
        let palette = self.palette;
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
        let palette = self.palette;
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
        let palette = self.palette;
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
