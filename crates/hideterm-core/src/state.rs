//! The terminal's mutable state and how each escape sequence changes it.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use unicode_width::UnicodeWidthChar;
use vte::{Params, Perform};

use crate::cell::{Cell, Color, Flags, Style, Width};
use crate::grid::{CommandState, Grid, Mark, Row};
use crate::image::{CursorAfter, Geometry, Image, ImageSlice, ItermFile};
use crate::kitty::{Delete, KittyImages};
use crate::modes::{Charset, CursorShape, Modes, MouseEncoding, MouseMode};
use crate::palette::{Palette, format_color_spec, parse_color_spec};
use crate::selection::Selection;
use crate::sixel::SixelDecoder;
use crate::terminal::{Cursor, TerminalEvent};
use crate::triggers::{self, Trigger};

/// Lines kept above the primary screen, unless the user chose otherwise.
pub const DEFAULT_SCROLLBACK: usize = 10_000;

const TAB_WIDTH: usize = 8;
/// Longer hyperlink URLs are ignored, as other terminals do.
const MAX_LINK_LENGTH: usize = 2048;
/// The most lines an image takes. Programs can ask for any size, and each
/// line scrolls the screen; the tallest image kept needs fewer.
const MAX_IMAGE_ROWS: usize = 1024;

/// What DECSC saves and DECRC restores.
#[derive(Clone, Debug, Default)]
pub(crate) struct SavedCursor {
    pub(crate) cursor: Cursor,
    pub(crate) pen: Style,
    wrap_pending: bool,
    origin: bool,
    charsets: [Charset; 4],
    active_charset: usize,
}

/// How many kitty keyboard flag sets a screen keeps; pushing more forgets
/// the oldest.
const KEYBOARD_STACK_DEPTH: usize = 16;

/// The kitty keyboard flags hideTerm knows: disambiguate (1), event types
/// (2), alternate keys (4), all keys as escape codes (8), associated text
/// (16).
const KEYBOARD_FLAGS_KNOWN: u8 = crate::KeyboardFlags::all().bits();

pub(crate) struct State {
    pub(crate) primary: Grid,
    pub(crate) alternate: Grid,
    pub(crate) alt_active: bool,
    /// The kitty keyboard protocol's flags pushed by programs: one stack
    /// for each screen, the top in use.
    pub(crate) keyboard_flags: [Vec<u8>; 2],

    pub(crate) cursor: Cursor,
    /// The style printed characters get.
    pub(crate) pen: Style,
    /// Set after printing in the last column: like xterm, the cursor stays
    /// there and the line wraps only when the next character arrives.
    pub(crate) wrap_pending: bool,
    pub(crate) saved_primary: SavedCursor,
    saved_alternate: SavedCursor,

    /// The scroll region: lines `scroll_top..scroll_bottom`.
    pub(crate) scroll_top: usize,
    pub(crate) scroll_bottom: usize,

    pub(crate) modes: Modes,
    pub(crate) mouse_mode: MouseMode,
    pub(crate) mouse_encoding: MouseEncoding,
    pub(crate) cursor_shape: CursorShape,
    /// The cursor the user chose, which programs return to with DECSCUSR 0
    /// and resets.
    pub(crate) default_cursor: (CursorShape, bool),
    tab_stops: Vec<bool>,
    charsets: [Charset; 4],
    active_charset: usize,
    last_printed: Option<char>,

    pub(crate) title: String,
    /// The directory the shell reported with OSC 7.
    pub(crate) working_directory: Option<String>,
    /// The shell said a command started (OSC 133 C) and not yet that it
    /// ended. Kept apart from the marks, which `clear` can erase.
    pub(crate) command_running: bool,
    /// Every hyperlink URL programs have used (OSC 8); a cell's link id is
    /// its index plus one.
    pub(crate) links: Vec<String>,
    link_ids: HashMap<String, u32>,
    /// The link printed text gets, or 0.
    current_link: u32,
    pub(crate) palette: Palette,
    /// The colors the user chose, which programs return to with OSC 104,
    /// 110, 111 and 112.
    pub(crate) base_palette: Palette,
    /// How many lines the view is scrolled back into the scrollback.
    pub(crate) display_offset: usize,
    /// What the user selected with the mouse, if anything.
    pub(crate) selection: Option<Selection>,

    /// A cell's size in pixels, as the front end draws it, for sizing images
    /// and answering programs that ask.
    pub(crate) cell_pixels: (f32, f32),
    /// Images kitty's protocol sent, kept for later placement.
    pub(crate) kitty: KittyImages,
    /// A sixel image being received.
    sixel: Option<SixelDecoder>,
    /// An iTerm2 image sent in parts (`MultipartFile`).
    iterm_parts: Option<ItermFile>,

    /// Patterns run over each line as it ends.
    pub(crate) triggers: Vec<Trigger>,

    /// Answers to queries, waiting to be written back to the program.
    pub(crate) responses: Vec<u8>,
    pub(crate) events: Vec<TerminalEvent>,
}

impl State {
    /// A copy of what is on the screens and how the terminal is set, for
    /// replaying output on: no scrollback, triggers, selection or
    /// unfinished images, and nothing waiting for the front end.
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            primary: self.primary.screen_copy(),
            alternate: self.alternate.screen_copy(),
            alt_active: self.alt_active,
            keyboard_flags: self.keyboard_flags.clone(),
            cursor: self.cursor,
            pen: self.pen,
            wrap_pending: self.wrap_pending,
            saved_primary: self.saved_primary.clone(),
            saved_alternate: self.saved_alternate.clone(),
            scroll_top: self.scroll_top,
            scroll_bottom: self.scroll_bottom,
            modes: self.modes,
            mouse_mode: self.mouse_mode,
            mouse_encoding: self.mouse_encoding,
            cursor_shape: self.cursor_shape,
            default_cursor: self.default_cursor,
            tab_stops: self.tab_stops.clone(),
            charsets: self.charsets,
            active_charset: self.active_charset,
            last_printed: self.last_printed,
            title: self.title.clone(),
            working_directory: self.working_directory.clone(),
            command_running: self.command_running,
            links: self.links.clone(),
            link_ids: self.link_ids.clone(),
            current_link: self.current_link,
            palette: self.palette.clone(),
            base_palette: self.base_palette.clone(),
            display_offset: 0,
            selection: None,
            cell_pixels: self.cell_pixels,
            kitty: self.kitty.snapshot(),
            sixel: None,
            iterm_parts: None,
            triggers: Vec::new(),
            responses: Vec::new(),
            events: Vec::new(),
        }
    }

    pub(crate) fn new(cols: usize, rows: usize) -> Self {
        let primary = Grid::new(cols, rows, DEFAULT_SCROLLBACK);
        let (cols, rows) = (primary.cols(), primary.rows());
        Self {
            alternate: Grid::new(cols, rows, 0),
            primary,
            alt_active: false,
            keyboard_flags: Default::default(),
            cursor: Cursor::default(),
            pen: Style::default(),
            wrap_pending: false,
            saved_primary: SavedCursor::default(),
            saved_alternate: SavedCursor::default(),
            scroll_top: 0,
            scroll_bottom: rows,
            modes: Modes::default(),
            mouse_mode: MouseMode::None,
            mouse_encoding: MouseEncoding::Default,
            cursor_shape: CursorShape::Block,
            default_cursor: (CursorShape::Block, false),
            tab_stops: default_tab_stops(cols),
            charsets: [Charset::Ascii; 4],
            active_charset: 0,
            last_printed: None,
            title: String::new(),
            working_directory: None,
            command_running: false,
            links: Vec::new(),
            link_ids: HashMap::new(),
            current_link: 0,
            palette: Palette::default(),
            base_palette: Palette::default(),
            display_offset: 0,
            selection: None,
            cell_pixels: (10., 20.),
            kitty: KittyImages::default(),
            sixel: None,
            iterm_parts: None,
            responses: Vec::new(),
            triggers: Vec::new(),
            events: Vec::new(),
        }
    }

    pub(crate) fn grid(&self) -> &Grid {
        if self.alt_active {
            &self.alternate
        } else {
            &self.primary
        }
    }

    fn grid_mut(&mut self) -> &mut Grid {
        if self.alt_active {
            &mut self.alternate
        } else {
            &mut self.primary
        }
    }

    fn cols(&self) -> usize {
        self.grid().cols()
    }

    fn rows(&self) -> usize {
        self.grid().rows()
    }

    pub(crate) fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        let alt_active = self.alt_active;
        // The primary screen rewraps its lines. Full-screen programs redraw
        // the alternate one, so it is only cut or padded.
        if alt_active {
            let saved = &mut self.saved_primary.cursor;
            *saved = self.primary.reflow(cols, *saved);
            saved.y = self.primary.resize_rows(rows, saved.y);
            self.alternate.resize_cols(cols);
            self.cursor.y = self.alternate.resize_rows(rows, self.cursor.y);
        } else {
            self.cursor = self.primary.reflow(cols, self.cursor);
            self.cursor.y = self.primary.resize_rows(rows, self.cursor.y);
            self.alternate.resize_cols(cols);
            self.alternate.resize_rows(rows, 0);
        }
        let saved = &mut self.saved_primary.cursor;
        saved.x = saved.x.min(cols - 1);
        saved.y = saved.y.min(rows - 1);
        self.cursor.x = self.cursor.x.min(cols - 1);
        self.cursor.y = self.cursor.y.min(rows - 1);
        self.wrap_pending = false;
        self.scroll_top = 0;
        self.scroll_bottom = rows;
        self.tab_stops = default_tab_stops(cols);
        self.display_offset = self.display_offset.min(self.grid().scrollback_len());
        // Lines were renumbered.
        self.selection = None;
    }

    // ----- Cursor movement -----

    /// Moves the cursor, clamped to the screen.
    fn move_to(&mut self, x: usize, y: usize) {
        self.cursor.x = x.min(self.cols() - 1);
        self.cursor.y = y.min(self.rows() - 1);
        self.wrap_pending = false;
    }

    /// Moves to a line given by a program: relative to the scroll region and
    /// kept inside it when origin mode is on.
    fn move_to_line(&mut self, x: usize, line: usize) {
        if self.modes.contains(Modes::ORIGIN) {
            let y = (self.scroll_top + line).min(self.scroll_bottom - 1);
            self.move_to(x, y);
        } else {
            self.move_to(x, line);
        }
    }

    /// Moves up, stopping at the top margin if the cursor starts below it.
    fn move_up(&mut self, n: usize) {
        let limit = if self.cursor.y >= self.scroll_top {
            self.scroll_top
        } else {
            0
        };
        let y = self.cursor.y.saturating_sub(n).max(limit);
        self.move_to(self.cursor.x, y);
    }

    /// Moves down, stopping at the bottom margin if the cursor starts above it.
    fn move_down(&mut self, n: usize) {
        let limit = if self.cursor.y < self.scroll_bottom {
            self.scroll_bottom - 1
        } else {
            self.rows() - 1
        };
        let y = (self.cursor.y + n).min(limit);
        self.move_to(self.cursor.x, y);
    }

    fn carriage_return(&mut self) {
        self.cursor.x = 0;
        self.wrap_pending = false;
    }

    fn line_feed(&mut self) {
        if self.cursor.y + 1 == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor.y + 1 < self.rows() {
            self.cursor.y += 1;
        }
        self.wrap_pending = false;
    }

    fn reverse_index(&mut self) {
        if self.cursor.y == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor.y > 0 {
            self.cursor.y -= 1;
        }
        self.wrap_pending = false;
    }

    fn tab_forward(&mut self, n: usize) {
        for _ in 0..n {
            let next = (self.cursor.x + 1..self.cols()).find(|&x| self.tab_stops[x]);
            self.cursor.x = next.unwrap_or(self.cols() - 1);
        }
        self.wrap_pending = false;
    }

    fn tab_backward(&mut self, n: usize) {
        for _ in 0..n {
            let previous = (0..self.cursor.x).rev().find(|&x| self.tab_stops[x]);
            self.cursor.x = previous.unwrap_or(0);
        }
        self.wrap_pending = false;
    }

    // ----- Scrolling -----

    fn scroll_up(&mut self, n: usize) {
        let (top, bottom, bg) = (self.scroll_top, self.scroll_bottom, self.pen.bg);
        let kept = self.grid_mut().scroll_up(top, bottom, n, bg);
        // Keep the view still while the user reads the scrollback.
        if self.display_offset > 0 {
            self.display_offset = (self.display_offset + kept).min(self.grid().scrollback_len());
        }
    }

    fn scroll_down(&mut self, n: usize) {
        let (top, bottom, bg) = (self.scroll_top, self.scroll_bottom, self.pen.bg);
        self.grid_mut().scroll_down(top, bottom, n, bg);
    }

    fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        let bottom = bottom.min(self.rows());
        if top + 1 >= bottom {
            return;
        }
        self.scroll_top = top;
        self.scroll_bottom = bottom;
        self.move_to_line(0, 0);
    }

    /// IL/DL: insert or delete lines at the cursor, inside the scroll region.
    fn insert_lines(&mut self, n: usize) {
        let y = self.cursor.y;
        if (self.scroll_top..self.scroll_bottom).contains(&y) {
            let (bottom, bg) = (self.scroll_bottom, self.pen.bg);
            self.grid_mut().scroll_down(y, bottom, n, bg);
            self.carriage_return();
        }
    }

    fn delete_lines(&mut self, n: usize) {
        let y = self.cursor.y;
        if (self.scroll_top..self.scroll_bottom).contains(&y) {
            let (bottom, bg) = (self.scroll_bottom, self.pen.bg);
            self.grid_mut().scroll_up(y, bottom, n, bg);
            self.carriage_return();
        }
    }

    // ----- Erasing -----

    /// Blanks cells `from..to` of line `y`, splitting wide characters cut in half.
    fn erase_cells(&mut self, y: usize, from: usize, to: usize) {
        let to = to.min(self.cols());
        if from >= to {
            return;
        }
        self.fix_wide_char_at(from, y);
        self.fix_wide_char_at(to - 1, y);
        let blank = Cell::blank(self.pen.bg);
        let row = self.grid_mut().row_mut(y);
        for x in from..to {
            row[x] = blank.clone();
        }
        row.erase_images(from, to);
    }

    fn erase_lines(&mut self, from: usize, to: usize) {
        let bg = self.pen.bg;
        for y in from..to.min(self.rows()) {
            self.grid_mut().row_mut(y).reset(bg);
        }
    }

    /// If `(x, y)` holds half of a wide character, blanks the other half, so
    /// that overwriting one half never leaves the other dangling.
    #[inline]
    fn fix_wide_char_at(&mut self, x: usize, y: usize) {
        let cols = self.cols();
        let row = self.grid_mut().row_mut(y);
        match row[x].width {
            Width::Single => return,
            Width::Wide if x + 1 < cols => row[x + 1] = Cell::default(),
            Width::Spacer if x > 0 => row[x - 1] = Cell::default(),
            _ => {}
        }
        row[x].width = Width::Single;
    }

    /// DCH: deletes characters at the cursor, pulling the rest of the line left.
    fn delete_chars(&mut self, n: usize) {
        let Cursor { x, y } = self.cursor;
        let cols = self.cols();
        let n = n.min(cols - x);
        self.fix_wide_char_at(x, y);
        let bg = self.pen.bg;
        let row = self.grid_mut().row_mut(y);
        for column in x..cols - n {
            row[column] = row[column + n].clone();
        }
        for column in cols - n..cols {
            row[column] = Cell::blank(bg);
        }
    }

    /// ICH: inserts blanks at the cursor, pushing the rest of the line right.
    fn insert_blanks(&mut self, n: usize) {
        let Cursor { x, y } = self.cursor;
        let cols = self.cols();
        let n = n.min(cols - x);
        self.fix_wide_char_at(x, y);
        let bg = self.pen.bg;
        let row = self.grid_mut().row_mut(y);
        for column in (x + n..cols).rev() {
            row[column] = row[column - n].clone();
        }
        for column in x..x + n {
            row[column] = Cell::blank(bg);
        }
        row.resize(cols);
    }

    // ----- Printing -----

    fn print_char(&mut self, c: char) {
        let c = self.charsets[self.active_charset].map(c);
        // Printable ASCII, by far the most common, is one column and never
        // joins the character before it.
        let width = if c.is_ascii() {
            1
        } else {
            let width = c.width().unwrap_or(0);
            if width == 0 {
                self.attach_zerowidth(c);
                return;
            }
            if self.join_previous(c) {
                return;
            }
            width
        };
        let cols = self.cols();
        if width > cols {
            return;
        }

        if self.wrap_pending && self.modes.contains(Modes::AUTOWRAP) {
            self.wrap_line();
        }
        // A wide character that does not fit wraps whole (or, without
        // autowrap, overwrites the last two columns).
        if self.cursor.x + width > cols {
            if self.modes.contains(Modes::AUTOWRAP) {
                self.wrap_line();
            } else {
                self.cursor.x = cols - width;
            }
        }

        if self.modes.contains(Modes::INSERT) {
            self.insert_blanks(width);
        }

        let Cursor { x, y } = self.cursor;
        self.fix_wide_char_at(x, y);
        if width == 2 {
            self.fix_wide_char_at(x + 1, y);
        }
        let (pen, link) = (self.pen, self.current_link);
        let row = self.grid_mut().row_mut(y);
        if width == 2 {
            row[x] = Cell::new(c, pen, Width::Wide);
            row[x + 1] = Cell::new(' ', pen, Width::Spacer);
            row[x].link = link;
            row[x + 1].link = link;
        } else {
            row[x] = Cell::new(c, pen, Width::Single);
            row[x].link = link;
        }

        if x + width >= cols {
            self.cursor.x = cols - 1;
            self.wrap_pending = true;
        } else {
            self.cursor.x = x + width;
            self.wrap_pending = false;
        }
        self.last_printed = Some(c);
    }

    /// The program ended the cursor's line (LF, IND, NEL): runs the
    /// triggers over it.
    fn line_ended(&mut self) {
        if self.triggers.is_empty() {
            return;
        }
        let y = self.cursor.y;
        if self.grid().row(y).is_wrapped() {
            return;
        }
        let line = self.grid().line_of_row(y);
        let triggers = std::mem::take(&mut self.triggers);
        let found = triggers::run(&triggers, self.grid_mut(), line);
        self.triggers = triggers;
        self.events
            .extend(found.into_iter().map(TerminalEvent::Triggered));
    }

    /// Ends the current line as a soft wrap and moves to the next one.
    fn wrap_line(&mut self) {
        let y = self.cursor.y;
        self.grid_mut().row_mut(y).wrapped = true;
        self.carriage_return();
        self.line_feed();
    }

    /// The cell of the character printed just before the cursor, if it is
    /// on this line.
    fn previous_cell(&self) -> Option<(usize, usize)> {
        let Cursor { x, y } = self.cursor;
        let target = if self.wrap_pending {
            x
        } else {
            x.checked_sub(1)?
        };
        let row = self.grid().row(y);
        let target = if row[target].width == Width::Spacer && target > 0 {
            target - 1
        } else {
            target
        };
        Some((target, y))
    }

    /// Puts a zero-width character (combining accent, variation selector,
    /// zero-width joiner...) on the character printed just before it.
    fn attach_zerowidth(&mut self, c: char) {
        if let Some((x, y)) = self.previous_cell() {
            self.grid_mut().cell_mut(x, y).push_zerowidth(c);
        }
    }

    /// Joins `c` to the character before it when together they make one
    /// symbol: emoji joined with a zero-width joiner (👩‍💻), an emoji and
    /// its skin tone (👍🏽), or two regional indicators (a flag, 🇧🇷).
    /// Returns whether it did.
    fn join_previous(&mut self, c: char) -> bool {
        let Some((x, y)) = self.previous_cell() else {
            return false;
        };
        let cols = self.cols();
        let previous = &self.grid().row(y)[x];
        let after_joiner = previous.zerowidth().last() == Some(&'\u{200D}');
        let skin_tone = is_skin_tone(c) && previous.width == Width::Wide;
        let flag = is_regional_indicator(c)
            && is_regional_indicator(previous.c)
            && previous.width == Width::Single
            && previous.zerowidth().is_empty();
        if !(after_joiner || skin_tone || flag) {
            return false;
        }
        if flag {
            // The flag takes two columns, like other emoji, if they fit.
            if x + 1 >= cols {
                return false;
            }
            self.fix_wide_char_at(x + 1, y);
            let row = self.grid_mut().row_mut(y);
            row[x].width = Width::Wide;
            row[x + 1] = Cell::new(' ', row[x].style, Width::Spacer);
            if x + 2 >= cols {
                self.cursor.x = cols - 1;
                self.wrap_pending = true;
            } else {
                self.cursor.x = x + 2;
                self.wrap_pending = false;
            }
        }
        self.grid_mut().cell_mut(x, y).push_zerowidth(c);
        true
    }

    // ----- Saving, modes, screens -----

    fn save_cursor(&mut self) {
        let saved = SavedCursor {
            cursor: self.cursor,
            pen: self.pen,
            wrap_pending: self.wrap_pending,
            origin: self.modes.contains(Modes::ORIGIN),
            charsets: self.charsets,
            active_charset: self.active_charset,
        };
        if self.alt_active {
            self.saved_alternate = saved;
        } else {
            self.saved_primary = saved;
        }
    }

    fn restore_cursor(&mut self) {
        let saved = if self.alt_active {
            &self.saved_alternate
        } else {
            &self.saved_primary
        }
        .clone();
        self.pen = saved.pen;
        self.modes.set(Modes::ORIGIN, saved.origin);
        self.charsets = saved.charsets;
        self.active_charset = saved.active_charset;
        self.move_to(saved.cursor.x, saved.cursor.y);
        self.wrap_pending = saved.wrap_pending;
    }

    /// The kitty keyboard protocol's flags in use on the active screen.
    pub(crate) fn keyboard_flags(&self) -> u8 {
        self.keyboard_flags[usize::from(self.alt_active)]
            .last()
            .copied()
            .unwrap_or(0)
    }

    fn enter_alternate_screen(&mut self, save_cursor: bool, clear: bool) {
        if self.alt_active {
            return;
        }
        if save_cursor {
            self.save_cursor();
        }
        self.alt_active = true;
        self.display_offset = 0;
        self.selection = None;
        if clear {
            let rows = self.rows();
            self.erase_lines(0, rows);
        }
        self.scroll_top = 0;
        self.scroll_bottom = self.rows();
    }

    fn leave_alternate_screen(&mut self, restore_cursor: bool) {
        if !self.alt_active {
            return;
        }
        self.alt_active = false;
        self.selection = None;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows();
        if restore_cursor {
            self.restore_cursor();
        }
    }

    fn set_private_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.modes.set(Modes::APP_CURSOR, on),
            6 => {
                self.modes.set(Modes::ORIGIN, on);
                self.move_to_line(0, 0);
            }
            5 => {
                self.modes.set(Modes::REVERSE_VIDEO, on);
                self.events.push(TerminalEvent::PaletteChanged);
            }
            7 => self.modes.set(Modes::AUTOWRAP, on),
            12 => self.modes.set(Modes::CURSOR_BLINK, on),
            25 => self.modes.set(Modes::CURSOR_VISIBLE, on),
            47 => {
                if on {
                    self.enter_alternate_screen(false, false);
                } else {
                    self.leave_alternate_screen(false);
                }
            }
            1047 => {
                if on {
                    self.enter_alternate_screen(false, false);
                } else {
                    if self.alt_active {
                        let rows = self.rows();
                        self.erase_lines(0, rows);
                    }
                    self.leave_alternate_screen(false);
                }
            }
            1048 => {
                if on {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if on {
                    self.enter_alternate_screen(true, true);
                } else {
                    self.leave_alternate_screen(true);
                }
            }
            1000 | 1002 | 1003 => {
                self.mouse_mode = match (on, mode) {
                    (false, _) => MouseMode::None,
                    (true, 1000) => MouseMode::Click,
                    (true, 1002) => MouseMode::Drag,
                    (true, _) => MouseMode::Motion,
                };
            }
            1004 => self.modes.set(Modes::FOCUS_EVENTS, on),
            1006 => {
                self.mouse_encoding = if on {
                    MouseEncoding::Sgr
                } else {
                    MouseEncoding::Default
                };
            }
            1007 => self.modes.set(Modes::ALTERNATE_SCROLL, on),
            2004 => self.modes.set(Modes::BRACKETED_PASTE, on),
            2026 => self.modes.set(Modes::SYNC_OUTPUT, on),
            _ => {}
        }
    }

    /// DECRQM answer for a private mode: 1 set, 2 reset, 0 not recognized.
    fn private_mode_state(&self, mode: u16) -> u8 {
        let flag = match mode {
            1 => Modes::APP_CURSOR,
            5 => Modes::REVERSE_VIDEO,
            6 => Modes::ORIGIN,
            7 => Modes::AUTOWRAP,
            12 => Modes::CURSOR_BLINK,
            25 => Modes::CURSOR_VISIBLE,
            1004 => Modes::FOCUS_EVENTS,
            1007 => Modes::ALTERNATE_SCROLL,
            2004 => Modes::BRACKETED_PASTE,
            2026 => Modes::SYNC_OUTPUT,
            47 | 1047 | 1049 => return if self.alt_active { 1 } else { 2 },
            1000 => {
                return if self.mouse_mode == MouseMode::Click {
                    1
                } else {
                    2
                };
            }
            1002 => {
                return if self.mouse_mode == MouseMode::Drag {
                    1
                } else {
                    2
                };
            }
            1003 => {
                return if self.mouse_mode == MouseMode::Motion {
                    1
                } else {
                    2
                };
            }
            1006 => {
                return if self.mouse_encoding == MouseEncoding::Sgr {
                    1
                } else {
                    2
                };
            }
            _ => return 0,
        };
        if self.modes.contains(flag) { 1 } else { 2 }
    }

    fn set_ansi_mode(&mut self, mode: u16, on: bool) {
        match mode {
            4 => self.modes.set(Modes::INSERT, on),
            20 => self.modes.set(Modes::LINE_FEED_NEW_LINE, on),
            _ => {}
        }
    }

    /// DECSTR: a soft reset that keeps the screen contents.
    fn soft_reset(&mut self) {
        self.pen = Style::default();
        self.modes = Modes::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows();
        self.charsets = [Charset::Ascii; 4];
        self.active_charset = 0;
        self.saved_primary = SavedCursor::default();
        self.saved_alternate = SavedCursor::default();
        self.wrap_pending = false;
        self.reset_cursor_style();
    }

    /// Back to the cursor shape and blinking the user chose.
    pub(crate) fn reset_cursor_style(&mut self) {
        let (shape, blink) = self.default_cursor;
        self.cursor_shape = shape;
        self.modes.set(Modes::CURSOR_BLINK, blink);
    }

    /// RIS: back to the state of a new terminal, keeping its size and the
    /// user's settings. Colors the program changed go back to the user's.
    fn full_reset(&mut self) {
        let (cols, rows) = (self.cols(), self.rows());
        let palette = std::mem::take(&mut self.base_palette);
        let scrollback = self.primary.max_scrollback();
        let default_cursor = self.default_cursor;
        // `reset` does not move the shell: its directory still holds. The
        // scrollback keeps its links.
        let working_directory = self.working_directory.take();
        let command_running = self.command_running;
        let links = std::mem::take(&mut self.links);
        let link_ids = std::mem::take(&mut self.link_ids);
        let cell_pixels = self.cell_pixels;
        let triggers = std::mem::take(&mut self.triggers);
        *self = Self::new(cols, rows);
        self.cell_pixels = cell_pixels;
        self.triggers = triggers;
        self.working_directory = working_directory;
        self.command_running = command_running;
        self.links = links;
        self.link_ids = link_ids;
        self.primary.set_max_scrollback(scrollback);
        self.palette = palette.clone();
        self.base_palette = palette;
        self.default_cursor = default_cursor;
        self.reset_cursor_style();
        self.events.push(TerminalEvent::PaletteChanged);
        self.events.push(TerminalEvent::TitleChanged);
    }

    // ----- Images -----

    /// What image sizes are worked out from.
    fn geometry(&self) -> Geometry {
        Geometry {
            cell_width: self.cell_pixels.0.max(1.),
            cell_height: self.cell_pixels.1.max(1.),
            cols: self.cols(),
            rows: self.rows(),
        }
    }

    /// Shows `image` at the cursor over `width` by `height` cells, moving
    /// down a line for each of its rows after the first (scrolling if need
    /// be), and leaves the cursor as `after` says. The cells it covers are
    /// cleared.
    pub(crate) fn place_image(
        &mut self,
        image: Arc<Image>,
        width: f32,
        height: f32,
        after: CursorAfter,
        kitty: Option<(u32, u32)>,
    ) {
        let x = self.cursor.x;
        let start_line = self.grid().line_of_row(self.cursor.y);
        let rows = (height.ceil() as usize).clamp(1, MAX_IMAGE_ROWS);
        let slice = ImageSlice {
            image,
            col: x,
            row: 0,
            width,
            height,
            kitty,
        };
        let end = x.saturating_add(slice.columns()).min(self.cols());
        for row in 0..rows {
            if row > 0 {
                self.line_feed();
            }
            let y = self.cursor.y;
            self.erase_cells(y, x, end);
            self.grid_mut().row_mut(y).push_image(ImageSlice {
                row,
                ..slice.clone()
            });
        }
        match after {
            CursorAfter::Right => {
                if end >= self.cols() {
                    self.cursor.x = self.cols() - 1;
                    self.wrap_pending = true;
                } else {
                    self.cursor.x = end;
                    self.wrap_pending = false;
                }
            }
            CursorAfter::NextLine => {
                self.line_feed();
                self.cursor.x = x;
            }
            CursorAfter::Stay => {
                // Back to the line it started on, wherever scrolling took it.
                let top = self.grid().line_of_row(0);
                self.cursor = Cursor {
                    x,
                    y: start_line.saturating_sub(top),
                };
                self.wrap_pending = false;
            }
        }
    }

    /// An APC string: kitty's graphics protocol, if it starts with `G`.
    pub(crate) fn apc(&mut self, payload: &[u8]) {
        let Some(command) = payload.strip_prefix(b"G") else {
            return;
        };
        let geometry = self.geometry();
        let outcome = self.kitty.handle(command, &geometry);
        if let Some(response) = outcome.response {
            self.respond(&response);
        }
        if let Some(delete) = outcome.delete {
            let rows = self.rows();
            for y in 0..rows {
                let row = self.grid_mut().row_mut(y);
                match delete {
                    Delete::All => row.retain_images(|slice| slice.kitty.is_none()),
                    Delete::Image { id, placement } => row.retain_images(|slice| {
                        slice.kitty.is_none_or(|(image, p)| {
                            image != id || (placement != 0 && p != placement)
                        })
                    }),
                }
            }
        }
        if let Some(place) = outcome.place {
            self.place_image(
                place.image,
                place.width,
                place.height,
                place.after,
                Some(place.ids),
            );
        }
    }

    /// iTerm2's OSC 1337: `File=args:base64` sends a whole file;
    /// `MultipartFile=args`, `FilePart=base64`... `FileEnd` sends it in parts.
    fn iterm_osc(&mut self, params: &[&[u8]]) {
        let text = params[1..].join(&b';');
        let geometry = self.geometry();
        let finished = if let Some(rest) = text.strip_prefix(b"File=") {
            let (args, data) = match rest.iter().position(|&b| b == b':') {
                Some(i) => (&rest[..i], &rest[i + 1..]),
                None => return,
            };
            let mut file = ItermFile::parse_args(&String::from_utf8_lossy(args));
            if !file.push_base64(data) {
                return;
            }
            file
        } else if let Some(args) = text.strip_prefix(b"MultipartFile=") {
            self.iterm_parts = Some(ItermFile::parse_args(&String::from_utf8_lossy(args)));
            return;
        } else if let Some(data) = text.strip_prefix(b"FilePart=") {
            if let Some(file) = &mut self.iterm_parts
                && !file.push_base64(data)
            {
                self.iterm_parts = None;
            }
            return;
        } else if text == b"FileEnd" {
            match self.iterm_parts.take() {
                Some(file) => file,
                None => return,
            }
        } else {
            return;
        };
        if let Some((image, width, height)) = finished.into_image(&geometry) {
            self.place_image(Arc::new(image), width, height, CursorAfter::Right, None);
        }
    }

    // ----- Queries and OSC -----

    /// The id of `url` in the list of links, adding it if it is new.
    fn link_id(&mut self, url: String) -> u32 {
        if let Some(&id) = self.link_ids.get(&url) {
            return id;
        }
        self.links.push(url.clone());
        let id = self.links.len() as u32;
        self.link_ids.insert(url, id);
        id
    }

    fn respond(&mut self, answer: &str) {
        self.responses.extend_from_slice(answer.as_bytes());
    }

    fn set_title(&mut self, title: String) {
        if self.title != title {
            self.title = title;
            self.events.push(TerminalEvent::TitleChanged);
        }
    }

    /// OSC 4, 10, 11, 12: set or query palette colors. `?` queries.
    fn color_osc(&mut self, params: &[&[u8]], terminator: &str) {
        let code = params[0];
        let respond_color = |state: &mut Self, prefix: String, rgb| {
            let spec = format_color_spec(rgb);
            state.respond(&format!("\x1b]{prefix};{spec}{terminator}"));
        };
        match code {
            b"4" => {
                for pair in params[1..].chunks(2) {
                    let [index, spec] = pair else { break };
                    let Some(index) = parse_number(index).filter(|&i| i < 256) else {
                        continue;
                    };
                    if *spec == b"?" {
                        let rgb = self.palette.colors[index];
                        respond_color(self, format!("4;{index}"), rgb);
                    } else if let Some(rgb) = parse_color_spec(spec) {
                        self.palette.colors[index] = rgb;
                        self.events.push(TerminalEvent::PaletteChanged);
                    }
                }
            }
            b"10" | b"11" | b"12" => {
                let Some(spec) = params.get(1) else { return };
                let slot = match code {
                    b"10" => &mut self.palette.foreground,
                    b"11" => &mut self.palette.background,
                    _ => &mut self.palette.cursor,
                };
                if *spec == b"?" {
                    let rgb = *slot;
                    let code = String::from_utf8_lossy(code).into_owned();
                    respond_color(self, code, rgb);
                } else if let Some(rgb) = parse_color_spec(spec) {
                    *slot = rgb;
                    self.events.push(TerminalEvent::PaletteChanged);
                }
            }
            _ => {}
        }
    }

    /// OSC 104 (palette entries, or all of them), 110 (foreground), 111
    /// (background), 112 (cursor): back to the user's colors.
    fn reset_color_osc(&mut self, params: &[&[u8]]) {
        let base = &self.base_palette;
        match params[0] {
            b"104" => {
                let indices: Vec<usize> = params[1..]
                    .iter()
                    .filter_map(|index| parse_number(index))
                    .filter(|&i| i < 256)
                    .collect();
                if params[1..].iter().all(|p| p.is_empty()) {
                    self.palette.colors = base.colors;
                } else {
                    for i in indices {
                        self.palette.colors[i] = base.colors[i];
                    }
                }
            }
            b"110" => self.palette.foreground = base.foreground,
            b"111" => self.palette.background = base.background,
            _ => self.palette.cursor = base.cursor,
        }
        self.events.push(TerminalEvent::PaletteChanged);
    }

    /// OSC 52: the program puts text on the clipboard. Reading the clipboard
    /// (`?`) is refused: it would let any program read it silently.
    fn clipboard_osc(&mut self, params: &[&[u8]]) {
        let Some(data) = params.get(2) else { return };
        if *data == b"?" {
            return;
        }
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
            return;
        };
        if let Ok(text) = String::from_utf8(bytes) {
            self.events.push(TerminalEvent::ClipboardStore(text));
        }
    }

    // ----- SGR -----

    fn select_graphic_rendition(&mut self, params: &Params) {
        let mut groups = params.iter().peekable();
        if groups.peek().is_none() {
            self.pen = Style::default();
            return;
        }
        while let Some(group) = groups.next() {
            let pen = &mut self.pen;
            match group {
                [0] => *pen = Style::default(),
                [1] => pen.flags.insert(Flags::BOLD),
                [2] => pen.flags.insert(Flags::DIM),
                [3] => pen.flags.insert(Flags::ITALIC),
                [4] => set_underline(pen, Flags::UNDERLINE),
                [4, style, ..] => set_underline(
                    pen,
                    match style {
                        0 => Flags::empty(),
                        2 => Flags::DOUBLE_UNDERLINE,
                        3 => Flags::CURLY_UNDERLINE,
                        4 => Flags::DOTTED_UNDERLINE,
                        5 => Flags::DASHED_UNDERLINE,
                        _ => Flags::UNDERLINE,
                    },
                ),
                [5] | [6] => pen.flags.insert(Flags::BLINK),
                [7] => pen.flags.insert(Flags::INVERSE),
                [8] => pen.flags.insert(Flags::HIDDEN),
                [9] => pen.flags.insert(Flags::STRIKETHROUGH),
                [21] => set_underline(pen, Flags::DOUBLE_UNDERLINE),
                [22] => pen.flags.remove(Flags::BOLD | Flags::DIM),
                [23] => pen.flags.remove(Flags::ITALIC),
                [24] => set_underline(pen, Flags::empty()),
                [25] => pen.flags.remove(Flags::BLINK),
                [27] => pen.flags.remove(Flags::INVERSE),
                [28] => pen.flags.remove(Flags::HIDDEN),
                [29] => pen.flags.remove(Flags::STRIKETHROUGH),
                [n @ 30..=37] => pen.fg = Color::Indexed((n - 30) as u8),
                [39] => pen.fg = Color::Default,
                [n @ 40..=47] => pen.bg = Color::Indexed((n - 40) as u8),
                [49] => pen.bg = Color::Default,
                [59] => pen.underline_color = Color::Default,
                [n @ 90..=97] => pen.fg = Color::Indexed((n - 90 + 8) as u8),
                [n @ 100..=107] => pen.bg = Color::Indexed((n - 100 + 8) as u8),
                [n @ (38 | 48 | 58), rest @ ..] => {
                    let target = *n;
                    let color = if rest.is_empty() {
                        // Semicolon form: 38;5;n or 38;2;r;g;b.
                        extended_color_semicolons(&mut groups)
                    } else {
                        extended_color_colons(rest)
                    };
                    if let Some(color) = color {
                        let pen = &mut self.pen;
                        match target {
                            38 => pen.fg = color,
                            48 => pen.bg = color,
                            _ => pen.underline_color = color,
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn set_underline(style: &mut Style, underline: Flags) {
    style.flags.remove(Flags::ALL_UNDERLINES);
    style.flags.insert(underline);
}

/// `38:5:n` or `38:2:r:g:b` (or `38:2::r:g:b`, with an empty color space id).
fn extended_color_colons(rest: &[u16]) -> Option<Color> {
    match rest {
        [5, index, ..] => Some(Color::Indexed(*index as u8)),
        [2, _, r, g, b, ..] => Some(Color::Rgb(*r as u8, *g as u8, *b as u8)),
        [2, r, g, b] => Some(Color::Rgb(*r as u8, *g as u8, *b as u8)),
        _ => None,
    }
}

/// `38;5;n` or `38;2;r;g;b`: the color's values come as separate parameters.
fn extended_color_semicolons<'a>(
    groups: &mut std::iter::Peekable<impl Iterator<Item = &'a [u16]>>,
) -> Option<Color> {
    let mut next = || groups.next().and_then(|group| group.first().copied());
    match next()? {
        5 => Some(Color::Indexed(next()? as u8)),
        2 => Some(Color::Rgb(next()? as u8, next()? as u8, next()? as u8)),
        _ => None,
    }
}

fn is_skin_tone(c: char) -> bool {
    ('\u{1F3FB}'..='\u{1F3FF}').contains(&c)
}

fn is_regional_indicator(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

fn default_tab_stops(cols: usize) -> Vec<bool> {
    (0..cols).map(|x| x > 0 && x % TAB_WIDTH == 0).collect()
}

fn parse_number(bytes: &[u8]) -> Option<usize> {
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

impl Perform for State {
    // DCS strings: only sixel images (`DCS P1 ; P2 ; P3 q`).
    fn hook(&mut self, _params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        self.sixel = (action == 'q' && intermediates.is_empty() && !ignore).then(SixelDecoder::new);
    }

    fn put(&mut self, byte: u8) {
        if let Some(sixel) = &mut self.sixel {
            sixel.put(byte);
        }
    }

    fn unhook(&mut self) {
        if let Some(image) = self.sixel.take().and_then(SixelDecoder::finish) {
            let (width, height) = self.geometry().native(image.width(), image.height());
            self.place_image(Arc::new(image), width, height, CursorAfter::NextLine, None);
        }
    }

    fn print(&mut self, c: char) {
        // A C1 control is never a glyph. The parser drops one that arrives
        // whole, but hands over one whose UTF-8 bytes were split between
        // two reads; drop that one too, or the screen depends on how the
        // output was cut.
        if ('\u{80}'..='\u{9f}').contains(&c) {
            return;
        }
        self.print_char(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            // BEL
            0x07 => self.events.push(TerminalEvent::Bell),
            // BS
            0x08 => {
                self.cursor.x = self.cursor.x.saturating_sub(1);
                self.wrap_pending = false;
            }
            // HT
            0x09 => self.tab_forward(1),
            // LF, VT, FF
            0x0a..=0x0c => {
                self.line_ended();
                self.line_feed();
                if self.modes.contains(Modes::LINE_FEED_NEW_LINE) {
                    self.carriage_return();
                }
            }
            // CR
            0x0d => self.carriage_return(),
            // SO, SI: switch between the G1 and G0 character sets.
            0x0e => self.active_charset = 1,
            0x0f => self.active_charset = 0,
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let values: Vec<u16> = params
            .iter()
            .map(|p| p.first().copied().unwrap_or(0))
            .collect();
        let first = values.first().copied();
        let second = values.get(1).copied();
        // Counts and 1-based positions treat a missing or zero value as 1.
        let count = usize::from(first.unwrap_or(0).max(1));
        let Cursor { x, y } = self.cursor;
        let (cols, rows) = (self.cols(), self.rows());

        match (action, intermediates) {
            // CUU, CUD, CUF, CUB, and HPR/VPR.
            ('A', []) => self.move_up(count),
            ('B' | 'e', []) => self.move_down(count),
            ('C' | 'a', []) => self.move_to(x + count, y),
            ('D', []) => self.move_to(x.saturating_sub(count), y),
            // CNL, CPL.
            ('E', []) => {
                self.move_down(count);
                self.carriage_return();
            }
            ('F', []) => {
                self.move_up(count);
                self.carriage_return();
            }
            // CHA, HPA: column. VPA: line.
            ('G' | '`', []) => self.move_to(count - 1, y),
            ('d', []) => self.move_to_line(x, count - 1),
            // CUP, HVP.
            ('H' | 'f', []) => {
                let column = usize::from(second.unwrap_or(0).max(1));
                self.move_to_line(column - 1, count - 1);
            }
            // CHT, CBT: tab forward and backward.
            ('I', []) => self.tab_forward(count),
            ('Z', []) => self.tab_backward(count),
            // ED: erase in display.
            ('J', [] | [b'?']) => match first.unwrap_or(0) {
                0 => {
                    self.erase_cells(y, x, cols);
                    self.erase_lines(y + 1, rows);
                }
                1 => {
                    self.erase_lines(0, y);
                    self.erase_cells(y, 0, x + 1);
                }
                2 => {
                    self.erase_lines(0, rows);
                    self.selection = None;
                }
                3 => {
                    self.grid_mut().clear_scrollback();
                    self.display_offset = 0;
                    self.selection = None;
                }
                _ => {}
            },
            // EL: erase in line.
            ('K', [] | [b'?']) => match first.unwrap_or(0) {
                0 => self.erase_cells(y, x, cols),
                1 => self.erase_cells(y, 0, x + 1),
                2 => self.erase_cells(y, 0, cols),
                _ => {}
            },
            // IL, DL: insert and delete lines.
            ('L', []) => self.insert_lines(count),
            ('M', []) => self.delete_lines(count),
            // SU, SD: scroll the region.
            ('S', []) => self.scroll_up(count),
            ('T', []) => self.scroll_down(count),
            // ECH, DCH, ICH.
            ('X', []) => self.erase_cells(y, x, x + count),
            ('P', []) => self.delete_chars(count),
            ('@', []) => self.insert_blanks(count),
            // REP: repeat the last printed character.
            ('b', []) => {
                if let Some(c) = self.last_printed {
                    for _ in 0..count.min(cols * rows) {
                        self.print_char(c);
                    }
                }
            }
            // TBC: clear tab stops.
            ('g', []) => match first.unwrap_or(0) {
                0 => self.tab_stops[x] = false,
                3 => self.tab_stops.fill(false),
                _ => {}
            },
            // DECSTBM: set the scroll region.
            ('r', []) => {
                let top = usize::from(first.unwrap_or(1).max(1)) - 1;
                let bottom = match second {
                    Some(n) if n > 0 => usize::from(n),
                    _ => rows,
                };
                self.set_scroll_region(top, bottom);
            }
            // SCOSC, SCORC: save and restore the cursor.
            ('s', []) => self.save_cursor(),
            ('u', []) => self.restore_cursor(),
            // The kitty keyboard protocol: query, push, pop and set the
            // flags of how keys are reported.
            ('u', [b'?']) => {
                let flags = self.keyboard_flags();
                self.respond(&format!("\x1b[?{flags}u"));
            }
            ('u', [b'>']) => {
                let stack = &mut self.keyboard_flags[usize::from(self.alt_active)];
                if stack.len() == KEYBOARD_STACK_DEPTH {
                    stack.remove(0);
                }
                stack.push(first.unwrap_or(0) as u8 & KEYBOARD_FLAGS_KNOWN);
            }
            ('u', [b'<']) => {
                let stack = &mut self.keyboard_flags[usize::from(self.alt_active)];
                let count = usize::from(first.unwrap_or(1).max(1)).min(stack.len());
                stack.truncate(stack.len() - count);
            }
            ('u', [b'=']) => {
                let flags = first.unwrap_or(0) as u8 & KEYBOARD_FLAGS_KNOWN;
                let stack = &mut self.keyboard_flags[usize::from(self.alt_active)];
                if stack.is_empty() {
                    stack.push(0);
                }
                let top = stack.last_mut().expect("the stack was just filled");
                match second.unwrap_or(1) {
                    1 => *top = flags,
                    2 => *top |= flags,
                    3 => *top &= !flags,
                    _ => {}
                }
            }
            // SGR: colors and attributes.
            ('m', []) => self.select_graphic_rendition(params),
            // SM/RM and DECSET/DECRST.
            ('h', []) => values.iter().for_each(|&m| self.set_ansi_mode(m, true)),
            ('l', []) => values.iter().for_each(|&m| self.set_ansi_mode(m, false)),
            ('h', [b'?']) => values.iter().for_each(|&m| self.set_private_mode(m, true)),
            ('l', [b'?']) => values.iter().for_each(|&m| self.set_private_mode(m, false)),
            // DECRQM: is this private mode set?
            ('p', [b'?', b'$']) => {
                let mode = first.unwrap_or(0);
                let state = self.private_mode_state(mode);
                self.respond(&format!("\x1b[?{mode};{state}$y"));
            }
            // DSR: device status report.
            ('n', []) => match first {
                Some(5) => self.respond("\x1b[0n"),
                Some(6) => {
                    let line = if self.modes.contains(Modes::ORIGIN) {
                        y - self.scroll_top
                    } else {
                        y
                    };
                    self.respond(&format!("\x1b[{};{}R", line + 1, x + 1));
                }
                _ => {}
            },
            // DA1: primary device attributes, like a VT220 with ANSI color.
            // DA1: primary device attributes, like a VT220 with ANSI color
            // and sixel graphics.
            ('c', []) if matches!(first, None | Some(0)) => self.respond("\x1b[?62;4;22c"),
            // XTWINOPS: the text area's size in pixels, and a cell's.
            ('t', []) if first == Some(14) => {
                let (cw, ch) = self.cell_pixels;
                let (w, h) = ((cols as f32 * cw) as u32, (rows as f32 * ch) as u32);
                self.respond(&format!("\x1b[4;{h};{w}t"));
            }
            ('t', []) if first == Some(16) => {
                let (cw, ch) = self.cell_pixels;
                self.respond(&format!("\x1b[6;{};{}t", ch as u32, cw as u32));
            }
            ('t', []) if first == Some(18) => self.respond(&format!("\x1b[8;{rows};{cols}t")),
            // XTSMGRAPHICS: how many sixel colors, and the largest image.
            ('S', [b'?']) => {
                let action = second.unwrap_or(0);
                let answer = match (first, action) {
                    (Some(1), 1 | 4) => "\x1b[?1;0;256S".to_owned(),
                    (Some(2), 1 | 4) => {
                        let max = crate::image::MAX_SIDE;
                        format!("\x1b[?2;0;{max};{max}S")
                    }
                    (Some(item), _) => format!("\x1b[?{item};3;0S"),
                    (None, _) => return,
                };
                self.respond(&answer);
            }
            // DA2: secondary device attributes.
            ('c', [b'>']) if matches!(first, None | Some(0)) => self.respond("\x1b[>0;10;1c"),
            // XTVERSION: the terminal's name and version.
            ('q', [b'>']) => {
                self.respond(concat!(
                    "\x1bP>|hideTerm ",
                    env!("CARGO_PKG_VERSION"),
                    "\x1b\\"
                ));
            }
            // DECSCUSR: cursor shape.
            ('q', [b' ']) => {
                let style = first.unwrap_or(0);
                if style == 0 {
                    self.reset_cursor_style();
                } else {
                    self.cursor_shape = match style {
                        3 | 4 => CursorShape::Underline,
                        5 | 6 => CursorShape::Bar,
                        _ => CursorShape::Block,
                    };
                    self.modes
                        .set(Modes::CURSOR_BLINK, matches!(style, 1 | 3 | 5));
                }
            }
            // DECSTR: soft reset.
            ('p', [b'!']) => self.soft_reset(),
            // XTWINOPS 18: report the size in characters.
            ('t', []) if first == Some(18) => self.respond(&format!("\x1b[8;{rows};{cols}t")),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        match (byte, intermediates) {
            (b'7', []) => self.save_cursor(),
            (b'8', []) => self.restore_cursor(),
            // IND, NEL, RI.
            (b'D', []) => {
                self.line_ended();
                self.line_feed();
            }
            (b'E', []) => {
                self.line_ended();
                self.line_feed();
                self.carriage_return();
            }
            (b'M', []) => self.reverse_index(),
            // HTS: set a tab stop.
            (b'H', []) => {
                let x = self.cursor.x;
                self.tab_stops[x] = true;
            }
            (b'c', []) => self.full_reset(),
            (b'=', []) => self.modes.insert(Modes::APP_KEYPAD),
            (b'>', []) => self.modes.remove(Modes::APP_KEYPAD),
            // Designate G0–G3: `0` is DEC line drawing, `B` is ASCII.
            (charset @ (b'0' | b'B'), [slot @ (b'(' | b')' | b'*' | b'+')]) => {
                let index = usize::from(slot - b'(');
                self.charsets[index] = if charset == b'0' {
                    Charset::DecLineDrawing
                } else {
                    Charset::Ascii
                };
            }
            // DECALN: fill the screen with E, a test pattern.
            (b'8', [b'#']) => {
                let (cols, rows) = (self.cols(), self.rows());
                self.scroll_top = 0;
                self.scroll_bottom = rows;
                for y in 0..rows {
                    for x in 0..cols {
                        *self.grid_mut().cell_mut(x, y) =
                            Cell::new('E', Style::default(), Width::Single);
                    }
                }
                self.move_to(0, 0);
            }
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], bell_terminated: bool) {
        let terminator = if bell_terminated { "\x07" } else { "\x1b\\" };
        match params.first().copied() {
            // Window title (0 also sets the icon name, which we ignore).
            Some(b"0" | b"2") => {
                let title = params[1..]
                    .iter()
                    .map(|part| String::from_utf8_lossy(part))
                    .collect::<Vec<_>>()
                    .join(";");
                self.set_title(title);
            }
            Some(b"4" | b"10" | b"11" | b"12") => self.color_osc(params, terminator),
            Some(b"104" | b"110" | b"111" | b"112") => self.reset_color_osc(params),
            Some(b"52") => self.clipboard_osc(params),
            // The working directory, as a `file://host/path` URL.
            Some(b"7") => {
                let url = params[1..]
                    .iter()
                    .map(|part| String::from_utf8_lossy(part))
                    .collect::<Vec<_>>()
                    .join(";");
                if let Some(path) = path_of_file_url(&url)
                    && self.working_directory.as_deref() != Some(path.as_str())
                {
                    self.working_directory = Some(path);
                    self.events.push(TerminalEvent::WorkingDirectoryChanged);
                }
            }
            // A hyperlink: `8;params;url` starts one, an empty url ends it.
            Some(b"8") => {
                let url = params
                    .get(2..)
                    .unwrap_or_default()
                    .iter()
                    .map(|part| String::from_utf8_lossy(part))
                    .collect::<Vec<_>>()
                    .join(";");
                self.current_link = if url.is_empty() || url.len() > MAX_LINK_LENGTH {
                    0
                } else {
                    self.link_id(url)
                };
            }
            // Shell integration: where prompts, commands and their output
            // are (FinalTerm's marks, as iTerm2, kitty and others use them).
            Some(b"133") => self.shell_mark(params),
            Some(b"1337") => self.iterm_osc(params),
            // iTerm2's notification, `9;body`. ConEmu uses OSC 9 too, for
            // progress and other things, as `9;<number>;...`: those are not
            // notifications.
            Some(b"9") => {
                let conemu = params.len() > 2
                    && std::str::from_utf8(params[1])
                        .ok()
                        .and_then(|code| code.parse::<u8>().ok())
                        .is_some_and(|code| (1..=12).contains(&code));
                if !conemu {
                    self.notify(None, &params[1..]);
                }
            }
            // rxvt's notification, `777;notify;title;body`.
            Some(b"777") if params.get(1).copied() == Some(b"notify") && params.len() > 2 => {
                let title = String::from_utf8_lossy(params[2]).into_owned();
                self.notify(Some(title), params.get(3..).unwrap_or_default());
            }
            _ => {}
        }
    }
}

/// The longest notification text kept, in characters.
const MAX_NOTIFICATION_LENGTH: usize = 1024;

/// Notification text without control characters, and not too long.
fn clean_notification_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_NOTIFICATION_LENGTH)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl State {
    /// Queues a notification whose body is `parts` joined by `;`.
    fn notify(&mut self, title: Option<String>, parts: &[&[u8]]) {
        let body = parts
            .iter()
            .map(|part| String::from_utf8_lossy(part))
            .collect::<Vec<_>>()
            .join(";");
        let title = title
            .map(|title| clean_notification_text(&title))
            .filter(|t| !t.is_empty());
        let body = clean_notification_text(&body);
        if title.is_none() && body.is_empty() {
            return;
        }
        self.events
            .push(TerminalEvent::Notification { title, body });
    }

    /// `133;A` a prompt starts, `133;B` the command line starts, `133;C` the
    /// command runs and its output starts, `133;D;status` it ended. Programs
    /// on the alternate screen have no prompts; marks there are ignored.
    fn shell_mark(&mut self, params: &[&[u8]]) {
        if self.alt_active {
            return;
        }
        let y = self.cursor.y;
        match params.get(1).and_then(|kind| kind.first()) {
            Some(b'A') => {
                let row = self.grid_mut().row_mut(y);
                row.mark = Some(Mark::Prompt(CommandState::Waiting));
                row.command = None;
            }
            Some(b'C') => {
                // `C;cmdline_url=<percent-encoded command>`, as kitty's and
                // hideTerm's shell integrations send it.
                let command = params
                    .get(2..)
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|param| param.strip_prefix(b"cmdline_url="))
                    .find_map(|url| percent_decode(&String::from_utf8_lossy(url)))
                    .map(|command| clean_notification_text(&command))
                    .filter(|command| !command.is_empty());
                self.events.push(TerminalEvent::CommandStarted {
                    command: command.clone(),
                });
                self.command_running = true;
                if let Some(prompt) = self.last_prompt() {
                    prompt.mark = Some(Mark::Prompt(CommandState::Running));
                    prompt.command = Some(Box::new(crate::CommandInfo {
                        text: command,
                        started: std::time::Instant::now(),
                        duration: None,
                    }));
                }
                let row = self.grid_mut().row_mut(y);
                if row.mark.is_none() {
                    row.mark = Some(Mark::Output);
                }
            }
            Some(b'D') => {
                let status = params
                    .get(2)
                    .and_then(|code| std::str::from_utf8(code).ok())
                    .and_then(|code| code.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                if let Some(prompt) = self.last_prompt()
                    && prompt.mark == Some(Mark::Prompt(CommandState::Running))
                {
                    prompt.mark = Some(Mark::Prompt(if status == 0 {
                        CommandState::Succeeded
                    } else {
                        CommandState::Failed(status)
                    }));
                    if let Some(info) = &mut prompt.command {
                        // hideTerm's own dumps say how long it ran.
                        let restored = params
                            .get(3..)
                            .unwrap_or_default()
                            .iter()
                            .filter_map(|param| param.strip_prefix(b"hideterm_duration_ms="))
                            .find_map(|ms| std::str::from_utf8(ms).ok()?.parse::<u64>().ok())
                            .map(std::time::Duration::from_millis);
                        info.duration = Some(restored.unwrap_or_else(|| info.started.elapsed()));
                    }
                }
                if std::mem::take(&mut self.command_running) {
                    self.events.push(TerminalEvent::CommandFinished { status });
                }
            }
            _ => {}
        }
    }

    /// The line of the latest prompt, at or above the cursor.
    fn last_prompt(&mut self) -> Option<&mut Row> {
        let grid = &self.primary;
        let mut line = grid.line_of_row(self.cursor.y);
        let found = loop {
            if matches!(grid.line(line)?.mark, Some(Mark::Prompt(_))) {
                break line;
            }
            if line == grid.first_line() {
                return None;
            }
            line -= 1;
        };
        self.primary.line_mut(found)
    }
}

/// `file://host/some%20dir` → `/some dir`. The host is dropped: whether the
/// path is on this machine is for the caller to find out. Also takes kitty's
/// `kitty-shell-cwd://` URLs.
/// `make%20test` → `make test`. None if the text is not valid UTF-8 or an
/// escape is broken.
fn percent_decode(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut iter = text.bytes();
    while let Some(byte) = iter.next() {
        if byte == b'%' {
            let hex = [iter.next()?, iter.next()?];
            let hex = std::str::from_utf8(&hex).ok()?;
            bytes.push(u8::from_str_radix(hex, 16).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

/// Whether opening `path` on Windows would ask another computer for it
/// (`\\host\share`) or reach a device (`\\.\pipe\name`). Windows signs in to
/// that computer by itself, so a program in the terminal must not be able to
/// make hideTerm look at one. WSL's files, on this computer, are fine.
pub fn leaves_this_computer(path: &str) -> bool {
    cfg!(windows) && is_network_path(path)
}

fn is_network_path(path: &str) -> bool {
    let separator = ['/', '\\'];
    let Some(rest) = path
        .strip_prefix(separator)
        .and_then(|rest| rest.strip_prefix(separator))
    else {
        return false;
    };
    let host = rest.split(separator).next().unwrap_or_default();
    !["wsl$", "wsl.localhost"]
        .iter()
        .any(|wsl| host.eq_ignore_ascii_case(wsl))
}

/// The path a `file://` URL names, whatever its host. None if looking at it
/// would reach another computer.
pub fn path_of_file_url(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("file://")
        .or_else(|| url.strip_prefix("kitty-shell-cwd://"))?;
    let path = percent_decode(&rest[rest.find('/')?..])?;
    // `/C:/Users/me` on Windows is `C:/Users/me`.
    let windows_drive =
        path.len() >= 3 && path.as_bytes()[2] == b':' && path.as_bytes()[1].is_ascii_alphabetic();
    let path = if windows_drive {
        path[1..].to_owned()
    } else {
        path
    };
    (!leaves_this_computer(&path)).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_paths_are_told_apart() {
        for path in [
            r"\\evil.example\share\a.png",
            "//evil.example/share",
            r"\/evil\share",
            r"\\.\pipe\name",
            r"\\?\UNC\evil\share",
        ] {
            assert!(is_network_path(path), "{path}");
        }
        for path in [
            r"C:\Users\me",
            "/usr/bin",
            r"\\wsl.localhost\Ubuntu\home",
            "//wsl$/Ubuntu",
            "",
            "a//b",
        ] {
            assert!(!is_network_path(path), "{path}");
        }
        let url = "file://host//evil.example/share";
        assert_eq!(path_of_file_url(url).is_none(), cfg!(windows));
    }
}
