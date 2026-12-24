use vte::Parser;

use crate::grid::{CommandInfo, CommandState, Grid, Mark, Row};
use crate::links::{self, Link};
use crate::modes::{CursorShape, Modes, MouseEncoding, MouseMode};
use crate::mouse::{self, MouseReport};
use crate::palette::Palette;
use crate::search::SearchMatch;
use crate::selection::{Point, Selection, SelectionKind, SelectionRange, Side};
use crate::state::State;
use crate::triggers::{Trigger, Triggered};

/// Where the next printed character goes. `x` is the column, `y` the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: usize,
    pub y: usize,
}

/// A command and its output, as shell integration marks them: lines of
/// the grid, as [`Terminal::line_of_view_row`] numbers them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandBlock {
    /// Where its prompt starts.
    pub prompt: usize,
    /// Where its output starts, if it printed anything.
    pub output: Option<usize>,
    /// Its last line.
    pub end: usize,
    pub state: CommandState,
    /// The command, once it ran.
    pub command: Option<CommandInfo>,
}

/// Something the program asked for that the front end must act on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The window title changed; read it with [`Terminal::title`].
    TitleChanged,
    /// The program rang the bell.
    Bell,
    /// The program wants this text on the clipboard (OSC 52).
    ClipboardStore(String),
    /// The program changed the palette; redraw everything.
    PaletteChanged,
    /// The shell reported a new working directory; read it with
    /// [`Terminal::working_directory`].
    WorkingDirectoryChanged,
    /// The program asked for a desktop notification (OSC 9, OSC 777).
    Notification { title: Option<String>, body: String },
    /// tmux started control mode (`tmux -CC`): read its lines with
    /// [`Terminal::take_tmux_output`].
    TmuxStarted,
    /// tmux left control mode.
    TmuxEnded,
    /// The shell started running a command line (OSC 133 C). The command
    /// is known when the shell integration reports it.
    CommandStarted { command: Option<String> },
    /// The command the shell was running ended with this status (OSC 133 D).
    CommandFinished { status: i32 },
    /// A line matched a reporting trigger (see [`Terminal::set_triggers`]).
    Triggered(Triggered),
}

/// A terminal screen driven by the bytes a program writes to it.
///
/// Feed program output to [`Terminal::advance`], then:
/// - collect answers to the program's queries with [`Terminal::take_responses`]
///   and write them back to it;
/// - handle requests such as title changes from [`Terminal::take_events`];
/// - draw [`Terminal::visible_row`] for each line of the screen.
pub struct Terminal {
    parser: Parser,
    pub(crate) state: State,
    /// vte drops APC strings, which kitty's graphics protocol uses, so they
    /// are taken out of the stream before it: this is the one being read.
    apc: Option<Vec<u8>>,
    /// The last byte fed was ESC, held back until the next one says
    /// whether an APC starts (or, inside one, ends).
    held_escape: bool,
    /// After ESC P: the bytes so far, while they could still be the start
    /// of tmux's control mode (`ESC P 1000 p`).
    dcs_prefix: Option<Vec<u8>>,
    /// In tmux's control mode: its lines, not yet taken. They bypass vte,
    /// which would drop their non-ASCII bytes.
    tmux: Option<Vec<u8>>,
    /// Control mode ended; `tmux` goes once its last lines are taken.
    tmux_ended: bool,
}

/// How tmux starts control mode (`tmux -CC`), after ESC P.
const TMUX_START: &[u8] = b"1000p";

/// The longest APC string kept; longer ones are dropped. Kitty's protocol
/// sends images in chunks of 4096 bytes, so this is plenty.
const MAX_APC: usize = 1 << 20;

impl Terminal {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            parser: Parser::new(),
            state: State::new(cols, rows),
            apc: None,
            held_escape: false,
            dcs_prefix: None,
            tmux: None,
            tmux_ended: false,
        }
    }

    /// A copy of the screen as it is now, to replay later output on: see
    /// [`State::snapshot`] for what it leaves out. Take it between
    /// sequences, as it starts with a fresh parser.
    pub fn snapshot(&self) -> Self {
        Self {
            parser: Parser::new(),
            state: self.state.snapshot(),
            apc: None,
            held_escape: false,
            dcs_prefix: None,
            tmux: None,
            tmux_ended: false,
        }
    }

    /// Bytes that rebuild this terminal when fed to a fresh one of the same
    /// size: the scrollback and both screens, the cursor, the modes programs
    /// set, the title, the directory and shell integration's marks. Images
    /// are left out. Events the rebuilding raises (commands that start and
    /// end again) are better discarded.
    pub fn dump(&self) -> Vec<u8> {
        self.state.dump()
    }

    /// Feeds output from the program. Sequences may be split across calls.
    pub fn advance(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.held_escape {
                self.held_escape = false;
                bytes = self.after_escape(bytes);
                continue;
            }
            if let Some(prefix) = &mut self.dcs_prefix {
                // Is this ESC P the start of tmux's control mode?
                let mut taken = 0;
                let mut matches = true;
                for &byte in bytes {
                    if prefix.len() == TMUX_START.len() {
                        break;
                    }
                    taken += 1;
                    prefix.push(byte);
                    if TMUX_START[prefix.len() - 1] != byte {
                        matches = false;
                        break;
                    }
                }
                bytes = &bytes[taken..];
                if !matches {
                    let prefix = self.dcs_prefix.take().unwrap_or_default();
                    self.parser.advance(&mut self.state, b"\x1bP");
                    self.parser.advance(&mut self.state, &prefix);
                } else if prefix.len() == TMUX_START.len() {
                    self.dcs_prefix = None;
                    self.tmux = Some(Vec::new());
                    self.tmux_ended = false;
                    self.state.events.push(TerminalEvent::TmuxStarted);
                }
                continue;
            }
            if !self.tmux_ended
                && let Some(tmux) = &mut self.tmux
            {
                // Control mode lines escape control characters, so the next
                // ESC is the ST that ends it.
                let end = bytes.iter().position(|&b| b == 0x1b);
                tmux.extend_from_slice(&bytes[..end.unwrap_or(bytes.len())]);
                let Some(end) = end else { return };
                self.held_escape = true;
                bytes = &bytes[end + 1..];
                continue;
            }
            if let Some(apc) = &mut self.apc {
                // Inside an APC: everything up to the next ESC is its text.
                let end = bytes.iter().position(|&b| b == 0x1b);
                let text = &bytes[..end.unwrap_or(bytes.len())];
                if apc.len() + text.len() <= MAX_APC {
                    apc.extend_from_slice(text);
                } else {
                    // Too long: keep a marker no handler takes.
                    apc.clear();
                    apc.push(0);
                }
                let Some(end) = end else { return };
                self.held_escape = true;
                bytes = &bytes[end + 1..];
                continue;
            }
            // Outside: hand vte everything up to an ESC _ (an APC), or up to
            // an ESC at the very end, whose next byte is not known yet.
            let mut from = 0;
            let found = loop {
                let Some(offset) = bytes[from..].iter().position(|&b| b == 0x1b) else {
                    break None;
                };
                let i = from + offset;
                if bytes
                    .get(i + 1)
                    .is_none_or(|&next| next == b'_' || next == b'P')
                {
                    break Some(i);
                }
                from = i + 1;
            };
            let Some(i) = found else {
                self.parser.advance(&mut self.state, bytes);
                return;
            };
            self.parser.advance(&mut self.state, &bytes[..i]);
            self.held_escape = true;
            bytes = &bytes[i + 1..];
        }
    }

    /// Handles the byte after an ESC that was held back; returns the rest.
    fn after_escape<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        let next = bytes[0];
        if self.tmux.is_some() && !self.tmux_ended {
            // The ST after `%exit`: back to a plain terminal. The lines
            // stay until taken.
            self.state.events.push(TerminalEvent::TmuxEnded);
            self.tmux_ended = true;
            return if next == b'\\' {
                &bytes[1..]
            } else {
                self.escape_then(bytes)
            };
        }
        if let Some(apc) = self.apc.take() {
            // ESC \ ends the APC; any other ESC ends it too, and starts
            // something else.
            self.state.apc(&apc);
            // Tell vte the string it was skipping ended.
            self.parser.advance(&mut self.state, b"\x1b\\");
            return if next == b'\\' {
                &bytes[1..]
            } else {
                self.escape_then(bytes)
            };
        }
        if next == b'P' {
            self.dcs_prefix = Some(Vec::new());
            return &bytes[1..];
        }
        if next == b'_' {
            // vte skips the string; it ends when we feed it ST.
            self.parser.advance(&mut self.state, b"\x1b_");
            self.apc = Some(Vec::new());
            return &bytes[1..];
        }
        self.escape_then(bytes)
    }

    /// Feeds vte the held ESC; the bytes after it follow as usual.
    fn escape_then<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        self.parser.advance(&mut self.state, b"\x1b");
        bytes
    }

    /// Takes the answers to queries the program sent, to be written back to it.
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.responses)
    }

    /// Takes what tmux wrote in control mode since the last call: whole
    /// lines and maybe the start of one.
    pub fn take_tmux_output(&mut self) -> Vec<u8> {
        let output = self.tmux.as_mut().map(std::mem::take).unwrap_or_default();
        if self.tmux_ended {
            self.tmux_ended = false;
            self.tmux = None;
        }
        output
    }

    /// Whether tmux's control mode is on: the screen is tmux's to manage.
    pub fn in_tmux_mode(&self) -> bool {
        self.tmux.is_some() && !self.tmux_ended
    }

    /// Sets the triggers run over each line of output as it ends.
    pub fn set_triggers(&mut self, triggers: Vec<Trigger>) {
        self.state.triggers = triggers;
    }

    /// Takes the requests the program made since the last call.
    pub fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.state.events)
    }

    /// Tells the terminal how big a cell is drawn, in pixels, to size images
    /// and answer programs that ask.
    pub fn set_cell_size(&mut self, width: f32, height: f32) {
        self.state.cell_pixels = (width, height);
    }

    /// With `keep`, the temporary files programs send images in (kitty's
    /// `t=t`) stay once read: for a terminal that follows the same output as
    /// another, which reads them too and deletes them.
    pub fn keep_temporary_files(&mut self, keep: bool) {
        self.state.kitty.keep_files = keep;
    }

    /// A cell's size in pixels, as last set.
    pub fn cell_size(&self) -> (f32, f32) {
        self.state.cell_pixels
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        self.state.resize(cols, rows);
    }

    /// The active screen: the primary one or, for full-screen programs, the
    /// alternate one.
    pub fn grid(&self) -> &Grid {
        self.state.grid()
    }

    pub fn cols(&self) -> usize {
        self.grid().cols()
    }

    pub fn rows(&self) -> usize {
        self.grid().rows()
    }

    pub fn cursor(&self) -> Cursor {
        self.state.cursor
    }

    /// Whether to draw the cursor: the program has not hidden it and the view
    /// is not scrolled back.
    pub fn cursor_visible(&self) -> bool {
        self.state.modes.contains(Modes::CURSOR_VISIBLE) && self.state.display_offset == 0
    }

    pub fn cursor_shape(&self) -> CursorShape {
        self.state.cursor_shape
    }

    pub fn modes(&self) -> Modes {
        self.state.modes
    }

    /// How the program wants keys reported, with the kitty keyboard
    /// protocol.
    pub fn keyboard_flags(&self) -> crate::KeyboardFlags {
        crate::KeyboardFlags::from_bits_truncate(self.state.keyboard_flags())
    }

    pub fn mouse_mode(&self) -> MouseMode {
        self.state.mouse_mode
    }

    pub fn mouse_encoding(&self) -> MouseEncoding {
        self.state.mouse_encoding
    }

    pub fn is_alternate_screen(&self) -> bool {
        self.state.alt_active
    }

    /// The window title the program set, or `""`.
    pub fn title(&self) -> &str {
        &self.state.title
    }

    /// The directory the shell last reported (OSC 7), if it reports it.
    pub fn working_directory(&self) -> Option<&str> {
        self.state.working_directory.as_deref()
    }

    pub fn palette(&self) -> &Palette {
        &self.state.palette
    }

    /// Whether the program turned the whole screen to reverse video
    /// (DECSCNM): the default foreground and background trade places.
    pub fn reverse_video(&self) -> bool {
        self.state.modes.contains(Modes::REVERSE_VIDEO)
    }

    /// Sets the user's colors. Colors the program changed are replaced too.
    pub fn set_palette(&mut self, palette: Palette) {
        self.state.palette = palette.clone();
        self.state.base_palette = palette;
    }

    /// Sets the cursor the user chose. Programs may change it; a reset or
    /// DECSCUSR 0 brings it back.
    pub fn set_default_cursor(&mut self, shape: CursorShape, blink: bool) {
        let changed_by_program =
            (self.state.cursor_shape, self.cursor_blinks()) != self.state.default_cursor;
        self.state.default_cursor = (shape, blink);
        if !changed_by_program {
            self.state.reset_cursor_style();
        }
    }

    /// Whether the cursor should blink.
    pub fn cursor_blinks(&self) -> bool {
        self.state.modes.contains(Modes::CURSOR_BLINK)
    }

    /// Forgets the lines above the screen.
    pub fn clear_scrollback(&mut self) {
        self.state.primary.clear_scrollback();
        self.state.display_offset = 0;
        self.state.selection = None;
    }

    /// How many lines the scrollback keeps at most.
    pub fn scrollback_limit(&self) -> usize {
        self.state.primary.max_scrollback()
    }

    /// Changes how many lines the scrollback keeps, dropping the oldest if
    /// there are too many.
    pub fn set_scrollback_limit(&mut self, lines: usize) {
        self.state.primary.set_max_scrollback(lines);
        self.state.display_offset = self
            .state
            .display_offset
            .min(self.state.primary.scrollback_len());
        self.state.selection = None;
    }

    // ----- Viewing the scrollback -----

    /// How many lines the view is scrolled back. `0` shows the live screen.
    pub fn display_offset(&self) -> usize {
        self.state.display_offset
    }

    /// Scrolls the view by `lines`: positive goes back into the scrollback,
    /// negative toward the live screen.
    pub fn scroll_display(&mut self, lines: isize) {
        let max = self.grid().scrollback_len();
        let offset = self.state.display_offset.saturating_add_signed(lines);
        self.state.display_offset = offset.min(max);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.state.display_offset = 0;
    }

    /// Line `y` of the view, taking the scrollback offset into account.
    pub fn visible_row(&self, y: usize) -> &Row {
        let grid = self.grid();
        let offset = self.state.display_offset;
        if y < offset {
            grid.scrollback_row(offset - 1 - y)
        } else {
            grid.row(y - offset)
        }
    }

    /// What quick select offers on the screen as it is shown: URLs, paths,
    /// hashes and more, top to bottom.
    pub fn quick_select_candidates(&self) -> Vec<crate::Candidate> {
        let first = self.line_of_view_row(0);
        crate::quick_select::candidates(self.grid(), first..first + self.rows())
    }

    /// The line number (see [`Grid::line`]) of line `y` of the view.
    pub fn line_of_view_row(&self, y: usize) -> usize {
        self.grid().line_of_row(y) - self.state.display_offset
    }

    /// Scrolls the view so line number `line` (see [`Grid::line`]) is in
    /// sight, near the middle when it is in the scrollback.
    pub fn scroll_to_line(&mut self, line: usize) {
        let grid = self.grid();
        let first_screen_line = grid.line_of_row(0);
        let offset = if line >= first_screen_line {
            0
        } else {
            (first_screen_line + grid.rows() / 2).saturating_sub(line)
        };
        self.state.display_offset = offset.min(grid.scrollback_len());
    }

    // ----- Shell integration -----

    /// The lines where prompts start, oldest first, with how the command
    /// typed at each went. Known only when the shell reports its prompts
    /// (OSC 133).
    pub fn prompts(&self) -> Vec<(usize, CommandState)> {
        let grid = self.grid();
        (grid.first_line()..=grid.last_line())
            .filter_map(|line| match grid.line(line)?.mark() {
                Some(Mark::Prompt(state)) => Some((line, state)),
                _ => None,
            })
            .collect()
    }

    /// How the command at the last prompt goes, looking a thousand lines
    /// up at most: `None` without shell integration, or past that.
    pub fn last_command_state(&self) -> Option<CommandState> {
        let grid = self.grid();
        let first = grid.first_line().max(grid.last_line().saturating_sub(1000));
        (first..=grid.last_line())
            .rev()
            .find_map(|line| match grid.line(line)?.mark() {
                Some(Mark::Prompt(state)) => Some(state),
                _ => None,
            })
    }

    /// Scrolls so the prompt before (`older`) or after the top of the view
    /// is at the top. Past the last prompt, goes back to the live screen.
    /// Returns whether the view moved.
    pub fn jump_to_prompt(&mut self, older: bool) -> bool {
        let top = self.line_of_view_row(0);
        let prompts = self.prompts();
        let target = if older {
            prompts.iter().rev().find(|(line, _)| *line < top)
        } else {
            prompts.iter().find(|(line, _)| *line > top)
        };
        let before = self.state.display_offset;
        match target {
            Some(&(line, _)) => {
                let grid = self.grid();
                let offset = grid.line_of_row(0).saturating_sub(line);
                self.state.display_offset = offset.min(grid.scrollback_len());
            }
            None if !older => self.state.display_offset = 0,
            None => {}
        }
        self.state.display_offset != before
    }

    /// The command block line `line` is in: from a prompt to the line
    /// before the next one, or for the latest, to the cursor. None without
    /// shell integration, on the alternate screen, or above the first
    /// prompt kept.
    pub fn command_block_at(&self, line: usize) -> Option<CommandBlock> {
        if self.state.alt_active {
            return None;
        }
        let grid = self.grid();
        if line > grid.last_line() {
            return None;
        }
        let mut prompt = line;
        let (state, command) = loop {
            let row = grid.line(prompt)?;
            if let Some(Mark::Prompt(state)) = row.mark() {
                break (state, row.command().cloned());
            }
            if prompt == grid.first_line() {
                return None;
            }
            prompt -= 1;
        };
        let mut output = None;
        let mut next = prompt + 1;
        let end = loop {
            if next > grid.last_line() {
                // The latest block: the shell's cursor is at its end.
                break grid.line_of_row(self.state.cursor.y).max(prompt);
            }
            match grid.line(next).and_then(Row::mark) {
                Some(Mark::Prompt(_)) => break next - 1,
                Some(Mark::Output) if output.is_none() => output = Some(next),
                _ => {}
            }
            next += 1;
        };
        (line <= end).then_some(CommandBlock {
            prompt,
            output: output.filter(|&output| output <= end),
            end,
            state,
            command,
        })
    }

    /// What a block's command printed, without the blank lines it ends in.
    pub fn block_output(&self, block: &CommandBlock) -> Option<String> {
        let range = SelectionRange {
            start: Point::new(block.output?, 0),
            end: Point::new(block.end, self.cols()),
        };
        let text = range.text(self.grid());
        let text = text.trim_end_matches(['\n', ' ']);
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// Selects whole lines from `start` to `end`.
    pub fn select_lines(&mut self, start: usize, end: usize) {
        let mut selection = Selection::new(SelectionKind::Line, Point::new(start, 0), Side::Left);
        selection.update(Point::new(end, 0), Side::Right);
        self.state.selection = Some(selection);
    }

    /// Selects the output of the last command that finished and printed
    /// something, scrolls to it, and returns its text.
    pub fn select_last_output(&mut self) -> Option<String> {
        let grid = self.grid();
        // The output runs from its mark to the line before the next prompt.
        let mut end = None;
        let mut line = grid.last_line();
        let start = loop {
            match grid.line(line)?.mark() {
                Some(Mark::Prompt(_)) => end = Some(line),
                Some(Mark::Output) if end.is_some() => break line,
                _ => {}
            }
            if line == grid.first_line() {
                return None;
            }
            line -= 1;
        };
        let end = end? - 1;
        if end < start {
            return None;
        }
        let mut selection = Selection::new(SelectionKind::Line, Point::new(start, 0), Side::Left);
        selection.update(Point::new(end, 0), Side::Right);
        self.state.selection = Some(selection);
        if start < self.line_of_view_row(0) || end > self.line_of_view_row(self.rows() - 1) {
            let grid = self.grid();
            let offset = grid.line_of_row(0).saturating_sub(start);
            self.state.display_offset = offset.min(grid.scrollback_len());
        }
        self.selection_text()
    }

    // ----- Links -----

    /// The link at cell `col` of line `y` of the view: a hyperlink the
    /// program made (OSC 8), or a URL in the text.
    pub fn link_at(&self, col: usize, y: usize) -> Option<Link> {
        let line = self.line_of_view_row(y);
        links::link_at(self.grid(), &self.state.links, line, col)
    }

    // ----- Search -----

    /// Every place `query` appears in the scrollback and on the screen,
    /// oldest first. Letter case is ignored unless `case_sensitive`.
    pub fn search(&self, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
        crate::search::search(self.grid(), query, case_sensitive)
    }

    // ----- Selection -----

    /// Starts a selection at cell `col` of line `y` of the view.
    pub fn start_selection(&mut self, kind: SelectionKind, col: usize, y: usize, side: Side) {
        let point = Point::new(self.line_of_view_row(y), col);
        self.state.selection = Some(Selection::new(kind, point, side));
    }

    /// Moves the dragged end of the selection to cell `col` of line `y` of
    /// the view.
    pub fn update_selection(&mut self, col: usize, y: usize, side: Side) {
        let point = Point::new(self.line_of_view_row(y), col);
        if let Some(selection) = &mut self.state.selection {
            selection.update(point, side);
        }
    }

    pub fn clear_selection(&mut self) {
        self.state.selection = None;
    }

    /// Selects everything: the scrollback and the screen.
    pub fn select_all(&mut self) {
        let grid = self.grid();
        let (first, last) = (grid.first_line(), grid.last_line());
        let mut selection = Selection::new(SelectionKind::Simple, Point::new(first, 0), Side::Left);
        selection.update(Point::new(last, grid.cols() - 1), Side::Right);
        self.state.selection = Some(selection);
    }

    /// The selected cells, if any.
    pub fn selection_range(&self) -> Option<SelectionRange> {
        self.state.selection?.range(self.grid())
    }

    /// The selected columns of line `y` of the view.
    pub fn selected_columns(&self, y: usize) -> Option<std::ops::Range<usize>> {
        self.selection_range()?
            .columns(self.line_of_view_row(y), self.cols())
    }

    /// The selected text, if anything is selected.
    pub fn selection_text(&self) -> Option<String> {
        Some(self.selection_range()?.text(self.grid()))
    }

    // ----- Input -----

    /// The bytes that tell the program about a mouse event, if it asked for
    /// that kind of event.
    pub fn mouse_report(&self, report: &MouseReport) -> Option<Vec<u8>> {
        mouse::encode(report, self.state.mouse_mode, self.state.mouse_encoding)
    }

    /// Prepares pasted text for the program: line breaks become carriage
    /// returns, as if typed, and when the program asked for bracketed paste
    /// the text is marked so it is not run as typed commands.
    ///
    /// Control characters other than tabs and line breaks are left out:
    /// text copied from a web page can hide them, and they would act as keys
    /// pressed, or end the marked text early and let the rest run.
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        let mut text = text.replace("\r\n", "\r").replace('\n', "\r");
        text.retain(|c| !c.is_control() || matches!(c, '\t' | '\r'));
        if self.state.modes.contains(Modes::BRACKETED_PASTE) {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.into_bytes()
        }
    }

    /// Every line of the active screen as text, without trailing blanks.
    pub fn screen_lines(&self) -> Vec<String> {
        let grid = self.grid();
        (0..grid.rows()).map(|y| grid.row_text(y)).collect()
    }

    /// Every line of the view as text, without trailing blanks.
    pub fn visible_lines(&self) -> Vec<String> {
        (0..self.rows())
            .map(|y| self.visible_row(y).text())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeyboardFlags;
    use crate::cell::{Color, Flags, Width};
    use crate::palette::Rgb;

    fn run(cols: usize, rows: usize, input: &str) -> Terminal {
        let mut term = Terminal::new(cols, rows);
        term.advance(input.as_bytes());
        term
    }

    fn style_at(term: &Terminal, x: usize, y: usize) -> crate::Style {
        term.grid().row(y)[x].style
    }

    // ----- Kitty keyboard protocol -----

    #[test]
    fn kitty_keyboard_flags_push_pop_set_and_query() {
        let mut term = run(10, 2, "\x1b[?u");
        assert_eq!(term.take_responses(), b"\x1b[?0u");
        term.advance(b"\x1b[>1u\x1b[>11u");
        assert_eq!(term.keyboard_flags().bits(), 11);
        // Set: replace, or in, or out.
        term.advance(b"\x1b[=4;2u");
        assert_eq!(term.keyboard_flags().bits(), 15);
        term.advance(b"\x1b[=8;3u");
        assert_eq!(term.keyboard_flags().bits(), 7);
        term.advance(b"\x1b[=16u\x1b[?u");
        assert_eq!(term.take_responses(), b"\x1b[?16u");
        term.advance(b"\x1b[<u");
        assert_eq!(term.keyboard_flags(), KeyboardFlags::DISAMBIGUATE);
        // Popping more than there is empties the stack.
        term.advance(b"\x1b[<5u");
        assert!(term.keyboard_flags().is_empty());
        // Plain CSI u still restores the cursor.
        term.advance(b"ab\x1b[s\x1b[1;1H\x1b[u");
        assert_eq!(term.cursor(), Cursor { x: 2, y: 0 });
    }

    #[test]
    fn each_screen_keeps_its_own_keyboard_flags() {
        let mut term = run(10, 2, "\x1b[>1u\x1b[?1049h");
        assert!(term.keyboard_flags().is_empty());
        term.advance(b"\x1b[>31u");
        assert_eq!(term.keyboard_flags(), KeyboardFlags::all());
        term.advance(b"\x1b[?1049l");
        assert_eq!(term.keyboard_flags(), KeyboardFlags::DISAMBIGUATE);
        // A full reset forgets them.
        term.advance(b"\x1bc");
        assert!(term.keyboard_flags().is_empty());
    }

    #[test]
    fn the_keyboard_flag_stack_is_bounded() {
        let mut term = Terminal::new(10, 2);
        for _ in 0..100 {
            term.advance(b"\x1b[>1u");
        }
        term.advance(b"\x1b[<16u");
        assert!(term.keyboard_flags().is_empty());
    }

    // ----- Text and control characters -----

    #[test]
    fn prints_text_and_moves_cursor() {
        let term = run(10, 2, "hi");
        assert_eq!(term.screen_lines(), ["hi", ""]);
        assert_eq!(term.cursor(), Cursor { x: 2, y: 0 });
    }

    #[test]
    fn line_feed_keeps_column_and_carriage_return_resets_it() {
        let term = run(10, 3, "ab\ncd\r\nef");
        assert_eq!(term.screen_lines(), ["ab", "  cd", "ef"]);
    }

    #[test]
    fn wraps_only_when_next_character_arrives() {
        let mut term = run(3, 2, "abc");
        assert_eq!(term.cursor(), Cursor { x: 2, y: 0 });
        term.advance(b"d");
        assert_eq!(term.screen_lines(), ["abc", "d"]);
        assert!(term.grid().row(0).is_wrapped());
    }

    #[test]
    fn autowrap_off_overwrites_last_column() {
        let term = run(3, 2, "\x1b[?7labcd");
        assert_eq!(term.screen_lines(), ["abd", ""]);
    }

    #[test]
    fn scrolls_into_scrollback() {
        let term = run(5, 2, "one\r\ntwo\r\nthree");
        assert_eq!(term.screen_lines(), ["two", "three"]);
        assert_eq!(term.grid().scrollback_len(), 1);
        assert_eq!(term.grid().scrollback_row(0).text(), "one");
    }

    #[test]
    fn backspace_and_tabs() {
        let term = run(20, 1, "abc\x08X\tY");
        assert_eq!(term.screen_lines(), ["abX     Y"]);
        let term = run(20, 1, "\x1b[3g\x1b[4G\x1bH\r\tZ");
        assert_eq!(term.screen_lines(), ["   Z"]);
    }

    #[test]
    fn utf8_split_across_calls() {
        let mut term = Terminal::new(10, 1);
        let bytes = "çã".as_bytes();
        term.advance(&bytes[..1]);
        term.advance(&bytes[1..]);
        assert_eq!(term.screen_lines(), ["çã"]);
    }

    #[test]
    fn a_c1_code_point_reads_the_same_split_or_whole() {
        let mut whole = Terminal::new(10, 1);
        whole.advance(b" \xc2\x80x");
        let mut split = Terminal::new(10, 1);
        split.advance(b" \xc2");
        split.advance(b"\x80x");
        assert_eq!(whole.screen_lines(), split.screen_lines());
    }

    #[test]
    fn line_drawing_charset() {
        let term = run(10, 1, "\x1b(0lqk\x1b(Bq");
        assert_eq!(term.screen_lines(), ["┌─┐q"]);
    }

    // ----- Cursor movement and erasing -----

    #[test]
    fn cursor_movement() {
        let mut term = run(10, 5, "\x1b[3;4H");
        assert_eq!(term.cursor(), Cursor { x: 3, y: 2 });
        term.advance(b"\x1b[A\x1b[2C");
        assert_eq!(term.cursor(), Cursor { x: 5, y: 1 });
        term.advance(b"\x1b[9B\x1b[99D");
        assert_eq!(term.cursor(), Cursor { x: 0, y: 4 });
        term.advance(b"\x1b[7G\x1b[2d");
        assert_eq!(term.cursor(), Cursor { x: 6, y: 1 });
        term.advance(b"\x1b[H");
        assert_eq!(term.cursor(), Cursor::default());
    }

    #[test]
    fn erase_in_line() {
        let term = run(10, 1, "abcdef\x1b[3G\x1b[K");
        assert_eq!(term.screen_lines(), ["ab"]);
        let term = run(10, 1, "abcdef\x1b[3G\x1b[1K");
        assert_eq!(term.screen_lines(), ["   def"]);
        let term = run(10, 1, "abcdef\x1b[2K");
        assert_eq!(term.screen_lines(), [""]);
    }

    #[test]
    fn erase_in_display() {
        let term = run(5, 3, "aaaaa\r\nbbbbb\r\nccccc\x1b[2;3H\x1b[J");
        assert_eq!(term.screen_lines(), ["aaaaa", "bb", ""]);
        let term = run(5, 3, "aaaaa\r\nbbbbb\r\nccccc\x1b[2;3H\x1b[1J");
        assert_eq!(term.screen_lines(), ["", "   bb", "ccccc"]);
        let term = run(5, 3, "aaaaa\r\nbbbbb\x1b[2J");
        assert_eq!(term.screen_lines(), ["", "", ""]);
    }

    #[test]
    fn erase_keeps_background_color() {
        let term = run(4, 1, "\x1b[44m\x1b[2K");
        assert_eq!(style_at(&term, 3, 0).bg, Color::Indexed(4));
    }

    #[test]
    fn delete_insert_and_erase_characters() {
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2P");
        assert_eq!(term.screen_lines(), ["adef"]);
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2@");
        assert_eq!(term.screen_lines(), ["a  bcdef"]);
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2X");
        assert_eq!(term.screen_lines(), ["a  def"]);
    }

    #[test]
    fn insert_mode() {
        let term = run(10, 1, "abc\x1b[2G\x1b[4hX");
        assert_eq!(term.screen_lines(), ["aXbc"]);
    }

    #[test]
    fn repeat_last_character() {
        let term = run(10, 1, "a\x1b[3b");
        assert_eq!(term.screen_lines(), ["aaaa"]);
    }

    #[test]
    fn shell_line_editing() {
        // What bash sends to delete the last character typed: BS, then erase.
        let term = run(20, 1, "$ lss\x08\x1b[K");
        assert_eq!(term.screen_lines(), ["$ ls"]);
    }

    // ----- Scroll regions and line editing -----

    #[test]
    fn scroll_region_limits_scrolling() {
        let term = run(3, 4, "a\r\nb\r\nc\r\nd\x1b[2;3r\x1b[3;1H\nX");
        assert_eq!(term.screen_lines(), ["a", "c", "X", "d"]);
        assert_eq!(term.grid().scrollback_len(), 0);
    }

    #[test]
    fn reverse_index_scrolls_down_at_top() {
        let term = run(3, 3, "a\r\nb\r\nc\x1b[H\x1bM");
        assert_eq!(term.screen_lines(), ["", "a", "b"]);
    }

    #[test]
    fn insert_and_delete_lines() {
        let term = run(3, 4, "a\r\nb\r\nc\r\nd\x1b[2;1H\x1b[L");
        assert_eq!(term.screen_lines(), ["a", "", "b", "c"]);
        let term = run(3, 4, "a\r\nb\r\nc\r\nd\x1b[2;1H\x1b[2M");
        assert_eq!(term.screen_lines(), ["a", "d", "", ""]);
    }

    #[test]
    fn scroll_up_and_down_sequences() {
        let term = run(3, 3, "a\r\nb\r\nc\x1b[S");
        assert_eq!(term.screen_lines(), ["b", "c", ""]);
        let term = run(3, 3, "a\r\nb\r\nc\x1b[T");
        assert_eq!(term.screen_lines(), ["", "a", "b"]);
    }

    #[test]
    fn origin_mode_positions_relative_to_region() {
        let term = run(5, 5, "\x1b[2;4r\x1b[?6h\x1b[1;1HX\x1b[9;1HY");
        assert_eq!(term.screen_lines(), ["", "X", "", "Y", ""]);
    }

    #[test]
    fn save_and_restore_cursor() {
        let term = run(10, 3, "\x1b[2;3H\x1b[31m\x1b7\x1b[H\x1b[0m\x1b8X");
        assert_eq!(term.screen_lines(), ["", "  X", ""]);
        assert_eq!(style_at(&term, 2, 1).fg, Color::Indexed(1));
    }

    // ----- Colors and attributes -----

    #[test]
    fn basic_colors_and_attributes() {
        let term = run(10, 1, "\x1b[1;3;31;42mA\x1b[0mB");
        let a = style_at(&term, 0, 0);
        assert_eq!(a.fg, Color::Indexed(1));
        assert_eq!(a.bg, Color::Indexed(2));
        assert!(a.flags.contains(Flags::BOLD | Flags::ITALIC));
        assert_eq!(style_at(&term, 1, 0), crate::Style::default());
    }

    #[test]
    fn bright_256_and_truecolor() {
        let term = run(
            10,
            1,
            "\x1b[91mA\x1b[38;5;208mB\x1b[48;2;1;2;3mC\x1b[38:2::4:5:6mD\x1b[38:5:99mE",
        );
        assert_eq!(style_at(&term, 0, 0).fg, Color::Indexed(9));
        assert_eq!(style_at(&term, 1, 0).fg, Color::Indexed(208));
        assert_eq!(style_at(&term, 2, 0).bg, Color::Rgb(1, 2, 3));
        assert_eq!(style_at(&term, 3, 0).fg, Color::Rgb(4, 5, 6));
        assert_eq!(style_at(&term, 4, 0).fg, Color::Indexed(99));
    }

    #[test]
    fn underline_styles_and_color() {
        let term = run(10, 1, "\x1b[4:3;58:2::255:0:0mA\x1b[24mB\x1b[21mC");
        let a = style_at(&term, 0, 0);
        assert!(a.flags.contains(Flags::CURLY_UNDERLINE));
        assert_eq!(a.underline_color, Color::Rgb(255, 0, 0));
        assert!(
            !style_at(&term, 1, 0)
                .flags
                .intersects(Flags::ALL_UNDERLINES)
        );
        assert!(
            style_at(&term, 2, 0)
                .flags
                .contains(Flags::DOUBLE_UNDERLINE)
        );
    }

    #[test]
    fn attribute_resets() {
        let term = run(10, 1, "\x1b[1;2;7;9m\x1b[22;27;29mA");
        assert!(style_at(&term, 0, 0).flags.is_empty());
    }

    // ----- Alternate screen and scrollback -----

    #[test]
    fn alternate_screen_saves_and_restores() {
        let mut term = run(5, 2, "main\x1b[?1049h");
        assert!(term.is_alternate_screen());
        assert_eq!(term.screen_lines(), ["", ""]);
        term.advance(b"full\x1b[?1049l");
        assert!(!term.is_alternate_screen());
        assert_eq!(term.screen_lines(), ["main", ""]);
        assert_eq!(term.cursor(), Cursor { x: 4, y: 0 });
    }

    #[test]
    fn alternate_screen_has_no_scrollback() {
        let term = run(3, 2, "\x1b[?1049ha\r\nb\r\nc");
        assert_eq!(term.grid().scrollback_len(), 0);
    }

    #[test]
    fn scrolling_the_view() {
        let mut term = run(5, 2, "1\r\n2\r\n3\r\n4");
        assert_eq!(term.visible_lines(), ["3", "4"]);
        term.scroll_display(1);
        assert_eq!(term.visible_lines(), ["2", "3"]);
        assert!(!term.cursor_visible());
        term.scroll_display(99);
        assert_eq!(term.visible_lines(), ["1", "2"]);
        // New output does not move a view that is scrolled back.
        term.advance(b"\r\n5");
        assert_eq!(term.visible_lines(), ["1", "2"]);
        term.scroll_to_bottom();
        assert_eq!(term.visible_lines(), ["4", "5"]);
    }

    #[test]
    fn erase_scrollback() {
        let term = run(5, 2, "1\r\n2\r\n3\x1b[3J");
        assert_eq!(term.grid().scrollback_len(), 0);
    }

    // ----- Wide and combining characters -----

    #[test]
    fn wide_characters_take_two_cells() {
        let term = run(10, 1, "a日b");
        let row = term.grid().row(0);
        assert_eq!(row[1].width, Width::Wide);
        assert_eq!(row[2].width, Width::Spacer);
        assert_eq!(row[3].c, 'b');
        assert_eq!(term.cursor().x, 4);
        assert_eq!(term.screen_lines(), ["a日b"]);
    }

    #[test]
    fn wide_character_wraps_whole() {
        let term = run(3, 2, "ab日");
        assert_eq!(term.screen_lines(), ["ab", "日"]);
    }

    #[test]
    fn overwriting_half_a_wide_character_clears_the_other_half() {
        let term = run(4, 1, "日\x1b[2GX");
        assert_eq!(term.screen_lines(), [" X"]);
    }

    #[test]
    fn combining_marks_attach_to_previous_character() {
        let term = run(5, 1, "e\u{301}x");
        assert_eq!(term.grid().row(0)[0].zerowidth(), ['\u{301}']);
        assert_eq!(term.screen_lines(), ["e\u{301}x"]);
        assert_eq!(term.cursor().x, 2);
    }

    // ----- Modes -----

    #[test]
    fn private_modes() {
        let term = run(
            5,
            1,
            "\x1b[?1h\x1b[?2004h\x1b[?25l\x1b[?1002h\x1b[?1006h\x1b[5 q",
        );
        assert!(
            term.modes()
                .contains(Modes::APP_CURSOR | Modes::BRACKETED_PASTE)
        );
        assert!(!term.cursor_visible());
        assert_eq!(term.mouse_mode(), MouseMode::Drag);
        assert_eq!(term.mouse_encoding(), MouseEncoding::Sgr);
        assert_eq!(term.cursor_shape(), CursorShape::Bar);
    }

    #[test]
    fn reports_mode_state() {
        let mut term = run(5, 1, "\x1b[?2026h\x1b[?2026$p\x1b[?9999$p");
        assert_eq!(term.take_responses(), b"\x1b[?2026;1$y\x1b[?9999;0$y");
    }

    // ----- Queries and OSC -----

    #[test]
    fn answers_cursor_position_report() {
        let mut term = run(10, 5, "\r\nab\x1b[6n");
        assert_eq!(term.take_responses(), b"\x1b[2;3R");
        assert!(term.take_responses().is_empty());
    }

    #[test]
    fn answers_status_and_device_attributes() {
        let mut term = run(10, 1, "\x1b[5n\x1b[c");
        assert_eq!(term.take_responses(), b"\x1b[0n\x1b[?62;4;22c");
    }

    #[test]
    fn scrolls_to_a_line() {
        let mut term = Terminal::new(10, 4);
        for i in 0..30 {
            term.advance(format!("{i}\r\n").as_bytes());
        }
        let first = term.grid().first_line();
        term.scroll_to_line(first + 3);
        assert!(term.visible_lines()[0..4].iter().any(|line| line == "3"));
        term.scroll_to_line(term.grid().last_line());
        assert_eq!(term.display_offset(), 0);
    }

    /// A prompt, a command typed at it, its output and its exit status, as
    /// a shell with integration writes them.
    fn run_command(term: &mut Terminal, command: &str, output: &str, status: i32) {
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07");
        term.advance(command.as_bytes());
        term.advance(b"\r\n\x1b]133;C\x07");
        term.advance(output.as_bytes());
        term.advance(format!("\x1b]133;D;{status}\x07").as_bytes());
    }

    #[test]
    fn marks_prompts_with_how_their_command_went() {
        let mut term = Terminal::new(20, 10);
        run_command(&mut term, "true", "", 0);
        run_command(&mut term, "ls", "a\r\nb\r\n", 0);
        run_command(&mut term, "false", "", 1);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07");
        let states: Vec<_> = term.prompts().into_iter().map(|(_, state)| state).collect();
        assert_eq!(
            states,
            [
                CommandState::Succeeded,
                CommandState::Succeeded,
                CommandState::Failed(1),
                CommandState::Waiting,
            ]
        );
        let lines: Vec<_> = term.prompts().into_iter().map(|(line, _)| line).collect();
        assert_eq!(lines, [0, 1, 4, 5]);
    }

    #[test]
    fn command_blocks_span_a_prompt_to_the_next() {
        let mut term = Terminal::new(30, 12);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n");
        term.advance(b"\x1b]133;C;cmdline_url=ls\x07a\r\nb\r\n\x1b]133;D;0\x07");
        run_command(&mut term, "false", "", 1);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07");

        let ls = term.command_block_at(2).unwrap();
        assert_eq!((ls.prompt, ls.output, ls.end), (0, Some(1), 2));
        assert_eq!(ls.state, CommandState::Succeeded);
        let info = ls.command.as_ref().unwrap();
        assert_eq!(info.text.as_deref(), Some("ls"));
        assert!(info.duration.is_some());
        assert_eq!(term.block_output(&ls).as_deref(), Some("a\nb"));
        assert_eq!(term.command_block_at(0), Some(ls));

        let failed = term.command_block_at(3).unwrap();
        assert_eq!((failed.prompt, failed.output, failed.end), (3, None, 3));
        assert_eq!(failed.state, CommandState::Failed(1));
        assert_eq!(term.block_output(&failed), None);

        // The latest ends at the cursor; below it is no block.
        let latest = term.command_block_at(4).unwrap();
        assert_eq!((latest.prompt, latest.end), (4, 4));
        assert_eq!(latest.command, None);
        assert_eq!(term.command_block_at(5), None);
    }

    #[test]
    fn no_command_blocks_without_prompts_or_on_the_alternate_screen() {
        let mut term = run(20, 5, "hello\r\n");
        assert_eq!(term.command_block_at(0), None);
        run_command(&mut term, "vim", "", 0);
        assert!(term.command_block_at(1).is_some());
        term.advance(b"\x1b[?1049h");
        assert_eq!(term.command_block_at(1), None);
    }

    #[test]
    fn reports_commands_starting_and_ending() {
        let mut term = Terminal::new(40, 10);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07make test\r\n");
        term.advance(b"\x1b]133;C;cmdline_url=make%20test\x07ok\r\n\x1b]133;D;2\x07");
        assert_eq!(
            term.take_events(),
            [
                TerminalEvent::CommandStarted {
                    command: Some("make test".into())
                },
                TerminalEvent::CommandFinished { status: 2 },
            ]
        );
        // Without the command line, and a D with no command running.
        term.advance(b"\x1b]133;A\x07$ \x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;D;0\x07");
        assert_eq!(
            term.take_events(),
            [
                TerminalEvent::CommandStarted { command: None },
                TerminalEvent::CommandFinished { status: 0 },
            ]
        );
    }

    fn base64(bytes: &[u8]) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    /// `(line, col, row of the image)` for each image slice on screen.
    fn slices(term: &Terminal) -> Vec<(usize, usize, usize)> {
        (0..term.rows())
            .flat_map(|y| {
                term.grid()
                    .row(y)
                    .images()
                    .iter()
                    .map(move |slice| (y, slice.col, slice.row))
            })
            .collect()
    }

    #[test]
    fn shows_iterm2_images_over_the_cells_they_need() {
        let mut term = Terminal::new(20, 6);
        term.set_cell_size(10., 20.);
        term.advance(b"ab");
        let osc = format!(
            "\x1b]1337;File=name=eA==;inline=1:{}\x07",
            base64(&png(30, 50))
        );
        term.advance(osc.as_bytes());
        // 30 by 50 pixels: 3 columns, 2.5 lines, so three lines.
        assert_eq!(slices(&term), [(0, 2, 0), (1, 2, 1), (2, 2, 2)]);
        let slice = &term.grid().row(0).images()[0];
        assert_eq!((slice.width, slice.height), (3., 2.5));
        assert_eq!(term.cursor(), Cursor { x: 5, y: 2 });
        // Not inline: a download, not shown.
        let osc = format!("\x1b]1337;File=size=4:{}\x07", base64(&png(1, 1)));
        term.advance(osc.as_bytes());
        assert_eq!(slices(&term).len(), 3);
    }

    #[test]
    fn iterm2_multipart_files_come_together() {
        let mut term = Terminal::new(20, 6);
        term.set_cell_size(10., 20.);
        let data = base64(&png(10, 20));
        let (a, b) = data.split_at(8);
        term.advance(b"\x1b]1337;MultipartFile=inline=1\x07");
        term.advance(format!("\x1b]1337;FilePart={a}\x07\x1b]1337;FilePart={b}\x07").as_bytes());
        term.advance(b"\x1b]1337;FileEnd\x07");
        assert_eq!(slices(&term), [(0, 0, 0)]);
    }

    #[test]
    fn shows_sixel_images_and_moves_below_them() {
        let mut term = Terminal::new(20, 6);
        term.set_cell_size(10., 20.);
        term.advance(b"\x1b[3G\x1bPq\"1;1;20;30#1;2;100;0;0#1!20~-!20~-!20~-!20~-!20~\x1b\\");
        // 20 by 30 pixels from column 3: 2 columns, 2 lines.
        assert_eq!(slices(&term), [(0, 2, 0), (1, 2, 1)]);
        assert_eq!(term.cursor(), Cursor { x: 2, y: 2 });
    }

    #[test]
    fn shows_kitty_images_even_when_split_across_reads() {
        let mut term = Terminal::new(20, 6);
        term.set_cell_size(10., 20.);
        let command = format!("\x1b_Ga=T,f=100,i=5,c=4;{}\x1b\\", base64(&png(40, 40)));
        for chunk in command.as_bytes().chunks(7) {
            term.advance(chunk);
        }
        assert_eq!(slices(&term), [(0, 0, 0), (1, 0, 1)]);
        assert_eq!(term.take_responses(), b"\x1b_Gi=5;OK\x1b\\");
        // Text after it is printed as usual.
        term.advance(b"x");
        assert_eq!(term.grid().row(1).text(), "    x");
        // Deleted by id.
        term.advance(b"\x1b_Ga=d,d=i,i=5\x1b\\");
        assert!(slices(&term).is_empty());
    }

    #[test]
    fn images_scroll_and_are_erased_with_their_lines() {
        let mut term = Terminal::new(10, 3);
        term.set_cell_size(10., 20.);
        let osc = format!("\x1b]1337;File=inline=1:{}\x07", base64(&png(20, 20)));
        term.advance(osc.as_bytes());
        term.advance(b"\r\n\r\n\r\n");
        // Scrolled into the scrollback.
        assert!(slices(&term).is_empty());
        assert_eq!(term.grid().scrollback_row(0).images().len(), 1);
        term.advance(b"\x1b[H");
        term.advance(osc.as_bytes());
        term.advance(b"\x1b[2J");
        assert!(slices(&term).is_empty());
    }

    #[test]
    fn tmux_control_mode_bypasses_the_screen() {
        let mut term = Terminal::new(20, 3);
        term.take_events();
        // Split at every place a read could end.
        let stream = "hi\x1bP1000p%output %0 ✓ caf\u{e9}\r\n%exit\r\n\x1b\\back".as_bytes();
        for byte in stream {
            term.advance(std::slice::from_ref(byte));
        }
        assert_eq!(
            term.take_events(),
            [TerminalEvent::TmuxStarted, TerminalEvent::TmuxEnded]
        );
        assert_eq!(
            String::from_utf8(term.take_tmux_output()).unwrap(),
            "%output %0 ✓ café\r\n%exit\r\n"
        );
        assert!(!term.in_tmux_mode());
        let row: String = term.visible_row(0).cells().iter().map(|c| c.c).collect();
        assert_eq!(
            row.trim_end(),
            "hiback",
            "the screen got what came around it"
        );
    }

    #[test]
    fn other_dcs_strings_still_reach_the_parser() {
        // Sixel starts with ESC P too, even with a 1 first, as tmux does.
        let mut term = Terminal::new(20, 3);
        for byte in b"\x1bP1;1q#1;2;100;0;0#1!4~\x1b\\ok" {
            term.advance(std::slice::from_ref(byte));
        }
        assert!(!term.in_tmux_mode());
        assert_eq!(term.visible_row(0).images().len(), 1, "the sixel image");
        let row: String = term.visible_row(1).cells().iter().map(|c| c.c).collect();
        assert_eq!(row.trim_end(), "ok");
    }

    #[test]
    fn answers_size_queries_in_pixels() {
        let mut term = Terminal::new(80, 24);
        term.set_cell_size(9., 18.);
        term.advance(b"\x1b[14t\x1b[16t\x1b[?2;1;0S");
        assert_eq!(
            term.take_responses(),
            b"\x1b[4;432;720t\x1b[6;18;9t\x1b[?2;0;8192;8192S"
        );
    }

    #[test]
    fn a_command_that_clears_the_screen_still_finishes() {
        let mut term = Terminal::new(20, 5);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;C\x07\x1b[H\x1b[2J\x1b[3J\x1b]133;D;0\x07");
        assert_eq!(
            term.take_events(),
            [
                TerminalEvent::CommandStarted { command: None },
                TerminalEvent::CommandFinished { status: 0 },
            ]
        );
    }

    #[test]
    fn programs_can_ask_for_notifications() {
        let mut term = Terminal::new(20, 5);
        term.advance(b"\x1b]9;Build done; 3 warnings\x07");
        term.advance(b"\x1b]777;notify;Tests;all passed\x1b\\");
        term.advance(b"\x1b]777;notify;Only a title\x07");
        assert_eq!(
            term.take_events(),
            [
                TerminalEvent::Notification {
                    title: None,
                    body: "Build done; 3 warnings".into()
                },
                TerminalEvent::Notification {
                    title: Some("Tests".into()),
                    body: "all passed".into()
                },
                TerminalEvent::Notification {
                    title: Some("Only a title".into()),
                    body: String::new()
                },
            ]
        );
    }

    #[test]
    fn conemu_progress_and_empty_notifications_are_not_shown() {
        let mut term = Terminal::new(20, 5);
        term.advance(b"\x1b]9;4;1;50\x07\x1b]9;\x07\x1b]9; \x07");
        assert_eq!(term.take_events(), []);
    }

    #[test]
    fn an_empty_command_line_stays_waiting() {
        let mut term = Terminal::new(20, 5);
        term.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07\r\n\x1b]133;D\x07");
        assert_eq!(term.prompts(), [(0, CommandState::Waiting)]);
    }

    #[test]
    fn jumps_between_prompts() {
        let mut term = Terminal::new(20, 4);
        for i in 0..5 {
            run_command(&mut term, "seq 3", &format!("{i}\r\n{i}\r\n{i}\r\n"), 0);
        }
        term.advance(b"\x1b]133;A\x07$ ");
        let prompts: Vec<_> = term.prompts().into_iter().map(|(line, _)| line).collect();
        assert_eq!(prompts, [0, 4, 8, 12, 16, 20]);
        // The screen shows lines 17 to 20; the prompt above them is 16.
        assert!(term.jump_to_prompt(true));
        assert_eq!(term.line_of_view_row(0), 16);
        assert!(term.jump_to_prompt(true));
        assert_eq!(term.line_of_view_row(0), 12);
        assert!(term.jump_to_prompt(false));
        assert_eq!(term.line_of_view_row(0), 16);
        // Past the last prompt that can be at the top: the live screen.
        assert!(term.jump_to_prompt(false));
        assert_eq!(term.display_offset(), 0);
        assert!(!term.jump_to_prompt(false));
    }

    #[test]
    fn selects_the_last_output() {
        let mut term = Terminal::new(20, 10);
        run_command(&mut term, "seq 2", "1\r\n2\r\n", 0);
        run_command(&mut term, "printf", "x\r\ny\r\nz\r\n", 0);
        term.advance(b"\x1b]133;A\x07$ ");
        assert_eq!(term.select_last_output().as_deref(), Some("x\ny\nz"));
        // Commands that printed nothing are passed over.
        term.advance(b"\x1b]133;B\x07true\r\n\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07$ ");
        assert_eq!(term.select_last_output().as_deref(), Some("x\ny\nz"));
        // Nothing to select without shell integration.
        assert_eq!(Terminal::new(20, 5).select_last_output(), None);
    }

    #[test]
    fn marks_survive_reflow() {
        let mut term = Terminal::new(10, 6);
        run_command(
            &mut term,
            "echo a-long-line",
            "a-long-line-of-output\r\n",
            0,
        );
        term.advance(b"\x1b]133;A\x07$ ");
        let before = term.prompts().len();
        term.resize(30, 6);
        term.resize(8, 6);
        assert_eq!(term.prompts().len(), before);
        assert_eq!(
            term.select_last_output().as_deref(),
            Some("a-long-line-of-output")
        );
    }

    #[test]
    fn reports_the_working_directory() {
        let mut term = Terminal::new(20, 2);
        assert_eq!(term.working_directory(), None);
        term.advance(b"\x1b]7;file://box/home/me/my%20dir\x07");
        assert_eq!(term.working_directory(), Some("/home/me/my dir"));
        assert!(matches!(
            term.take_events().as_slice(),
            [TerminalEvent::WorkingDirectoryChanged]
        ));
        // The same directory again is not news.
        term.advance(b"\x1b]7;file://box/home/me/my%20dir\x1b\\");
        assert!(term.take_events().is_empty());
        term.advance(b"\x1b]7;kitty-shell-cwd://box/tmp\x07");
        assert_eq!(term.working_directory(), Some("/tmp"));
        term.advance(b"\x1b]7;file:///C:/Users/me\x07");
        assert_eq!(term.working_directory(), Some("C:/Users/me"));
        // Not a file URL: ignored.
        term.advance(b"\x1b]7;/etc\x07");
        assert_eq!(term.working_directory(), Some("C:/Users/me"));
    }

    #[test]
    fn sets_title() {
        let mut term = run(10, 1, "\x1b]2;hello; world\x07");
        assert_eq!(term.title(), "hello; world");
        assert_eq!(term.take_events(), [TerminalEvent::TitleChanged]);
    }

    #[test]
    fn answers_color_queries() {
        let mut term = run(10, 1, "\x1b]11;?\x1b\\");
        assert_eq!(term.take_responses(), b"\x1b]11;rgb:2828/2a2a/3636\x1b\\");
        term.advance(b"\x1b]4;1;#010203\x07\x1b]4;1;?\x07");
        assert_eq!(term.take_responses(), b"\x1b]4;1;rgb:0101/0202/0303\x07");
    }

    #[test]
    fn clipboard_store() {
        let mut term = run(10, 1, "\x1b]52;c;aGVsbG8=\x07\x1b]52;c;?\x07");
        assert_eq!(
            term.take_events(),
            [TerminalEvent::ClipboardStore("hello".into())]
        );
        assert!(term.take_responses().is_empty());
    }

    #[test]
    fn bell() {
        let mut term = run(10, 1, "\x07");
        assert_eq!(term.take_events(), [TerminalEvent::Bell]);
    }

    #[test]
    fn full_reset() {
        let term = run(10, 2, "\x1b[31mabc\x1b[?25l\x1bc");
        assert_eq!(term.screen_lines(), ["", ""]);
        assert!(term.cursor_visible());
    }

    #[test]
    fn emoji_sequences_take_one_cell() {
        // Woman + ZWJ + laptop, thumbs up + skin tone, a flag, then text.
        let term = run(
            20,
            1,
            "\u{1F469}\u{200D}\u{1F4BB}|\u{1F44D}\u{1F3FD}|\u{1F1E7}\u{1F1F7}|",
        );
        let row = term.grid().row(0);
        assert_eq!(
            row.text(),
            "\u{1F469}\u{200D}\u{1F4BB}|\u{1F44D}\u{1F3FD}|\u{1F1E7}\u{1F1F7}|"
        );
        for x in [0, 3, 6] {
            assert_eq!(row[x].width, Width::Wide, "column {x}");
        }
        assert_eq!(row[2].c, '|');
        assert_eq!(row[5].c, '|');
        assert_eq!(row[8].c, '|');
        assert_eq!(term.cursor().x, 9);
    }

    #[test]
    fn lone_regional_indicators_stay_narrow() {
        let term = run(10, 1, "\u{1F1E7}x");
        assert_eq!(term.grid().row(0)[0].width, Width::Single);
        assert_eq!(term.cursor().x, 2);
    }

    #[test]
    fn reverse_video_mode() {
        let mut term = run(10, 2, "\x1b[?5h");
        assert!(term.reverse_video());
        term.advance(b"\x1b[?5$p");
        assert_eq!(term.take_responses(), b"\x1b[?5;1$y");
        term.advance(b"\x1b[?5l");
        assert!(!term.reverse_video());
    }

    // ----- Resizing -----

    #[test]
    fn resize_keeps_the_cursor_on_its_character() {
        let mut term = run(10, 5, "\n\n\n\n0123456789");
        term.resize(4, 2);
        assert_eq!(term.screen_lines(), ["4567", "89"]);
        assert_eq!(term.cursor(), Cursor { x: 1, y: 1 });
    }

    #[test]
    fn narrowing_rewraps_lines() {
        let mut term = run(10, 4, "abcdefgh\r\nxy");
        term.resize(4, 4);
        assert_eq!(term.screen_lines(), ["abcd", "efgh", "xy", ""]);
        assert!(term.grid().row(0).is_wrapped());
        assert!(!term.grid().row(1).is_wrapped());
        assert_eq!(term.cursor(), Cursor { x: 2, y: 2 });
    }

    #[test]
    fn widening_joins_wrapped_lines() {
        let mut term = run(4, 4, "abcdefgh\r\nxy");
        assert_eq!(term.screen_lines(), ["abcd", "efgh", "xy", ""]);
        term.resize(10, 4);
        assert_eq!(term.screen_lines(), ["abcdefgh", "xy", "", ""]);
        assert_eq!(term.cursor(), Cursor { x: 2, y: 1 });
        // And back.
        term.resize(4, 4);
        assert_eq!(term.screen_lines(), ["abcd", "efgh", "xy", ""]);
    }

    #[test]
    fn reflow_moves_lines_through_the_scrollback() {
        let mut term = run(6, 2, "abcdef\r\nghij");
        assert_eq!(term.screen_lines(), ["abcdef", "ghij"]);
        term.resize(3, 2);
        // The cursor line stays on screen; the rest goes to the scrollback.
        assert_eq!(term.screen_lines(), ["ghi", "j"]);
        assert_eq!(term.grid().scrollback_len(), 2);
        term.resize(6, 2);
        assert_eq!(term.screen_lines(), ["abcdef", "ghij"]);
        assert_eq!(term.grid().scrollback_len(), 0);
    }

    #[test]
    fn reflow_keeps_the_cursor_after_trailing_spaces() {
        let mut term = run(10, 2, "$ ");
        term.resize(5, 2);
        assert_eq!(term.cursor(), Cursor { x: 2, y: 0 });
    }

    #[test]
    fn reflow_keeps_wide_characters_whole() {
        let mut term = run(5, 3, "ab日本");
        // 日 fits at columns 2-3; 本 wrapped, leaving column 4 blank.
        assert_eq!(term.screen_lines(), ["ab日", "本", ""]);
        term.resize(10, 3);
        assert_eq!(term.screen_lines(), ["ab日本", "", ""]);
        term.resize(3, 3);
        assert_eq!(term.screen_lines(), ["ab", "日", "本"]);
    }

    #[test]
    fn the_alternate_screen_is_not_reflowed() {
        let mut term = run(6, 2, "abcdef\x1b[?1049h\x1b[Hxyz");
        term.resize(3, 2);
        assert_eq!(term.screen_lines(), ["xyz", ""]);
        term.advance(b"\x1b[?1049l");
        assert_eq!(term.screen_lines(), ["abc", "def"]);
    }

    #[test]
    fn shrinking_keeps_the_cursor_line_on_screen() {
        let mut term = run(5, 4, "a\r\nb\r\nc\r\nd");
        term.resize(5, 2);
        assert_eq!(term.screen_lines(), ["c", "d"]);
        term.resize(5, 4);
        assert_eq!(term.screen_lines(), ["a", "b", "c", "d"]);
    }

    // ----- Selection -----

    fn select(term: &mut Terminal, kind: SelectionKind, from: (usize, usize), to: (usize, usize)) {
        term.start_selection(kind, from.0, from.1, Side::Left);
        term.update_selection(to.0, to.1, Side::Right);
    }

    #[test]
    fn selects_characters_across_lines() {
        let mut term = run(10, 3, "hello\r\nworld");
        select(&mut term, SelectionKind::Simple, (2, 0), (2, 1));
        assert_eq!(term.selection_text().unwrap(), "llo\nwor");
        assert_eq!(term.selected_columns(0), Some(2..10));
        assert_eq!(term.selected_columns(1), Some(0..3));
        assert_eq!(term.selected_columns(2), None);
    }

    #[test]
    fn a_click_selects_nothing() {
        let mut term = run(10, 3, "hello");
        term.start_selection(SelectionKind::Simple, 1, 0, Side::Right);
        term.update_selection(2, 0, Side::Left);
        assert_eq!(term.selection_text(), None);
    }

    #[test]
    fn selecting_backwards() {
        let mut term = run(10, 3, "hello");
        term.start_selection(SelectionKind::Simple, 3, 0, Side::Right);
        term.update_selection(1, 0, Side::Left);
        assert_eq!(term.selection_text().unwrap(), "ell");
    }

    #[test]
    fn double_click_selects_a_word() {
        let mut term = run(40, 3, "ls ~/src/hide-term.rs (ok)");
        select(&mut term, SelectionKind::Word, (10, 0), (10, 0));
        assert_eq!(term.selection_text().unwrap(), "~/src/hide-term.rs");
        select(&mut term, SelectionKind::Word, (23, 0), (23, 0));
        assert_eq!(term.selection_text().unwrap(), "ok");
    }

    #[test]
    fn words_continue_across_wrapped_lines() {
        let mut term = run(5, 3, "abcdefgh ij");
        select(&mut term, SelectionKind::Word, (1, 1), (1, 1));
        assert_eq!(term.selection_text().unwrap(), "abcdefgh");
    }

    #[test]
    fn triple_click_selects_the_whole_wrapped_line() {
        let mut term = run(5, 4, "abcdefgh\r\nnext");
        select(&mut term, SelectionKind::Line, (0, 0), (0, 0));
        assert_eq!(term.selection_text().unwrap(), "abcdefgh");
        select(&mut term, SelectionKind::Line, (0, 2), (0, 2));
        assert_eq!(term.selection_text().unwrap(), "next");
    }

    #[test]
    fn wide_characters_are_selected_whole() {
        let mut term = run(10, 2, "a日本b");
        // Drag from the right half of 日 into the left half of 本's spacer.
        term.start_selection(SelectionKind::Simple, 2, 0, Side::Right);
        term.update_selection(4, 0, Side::Left);
        assert_eq!(term.selection_text().unwrap(), "本");
        select(&mut term, SelectionKind::Word, (2, 0), (2, 0));
        assert_eq!(term.selection_text().unwrap(), "a日本b");
    }

    #[test]
    fn the_selection_follows_its_text_as_it_scrolls() {
        let mut term = run(10, 2, "one\r\ntwo");
        select(&mut term, SelectionKind::Line, (0, 0), (0, 0));
        term.advance(b"\r\nthree\r\nfour");
        assert_eq!(term.selection_text().unwrap(), "one");
        assert_eq!(term.selected_columns(0), None);
        term.scroll_display(2);
        assert_eq!(term.selected_columns(0), Some(0..10));
    }

    #[test]
    fn select_all_includes_the_scrollback() {
        let mut term = run(10, 2, "one\r\ntwo\r\nthree");
        term.select_all();
        assert_eq!(term.selection_text().unwrap(), "one\ntwo\nthree");
    }

    #[test]
    fn clearing_the_screen_clears_the_selection() {
        let mut term = run(10, 2, "one");
        select(&mut term, SelectionKind::Line, (0, 0), (0, 0));
        term.advance(b"\x1b[2J");
        assert_eq!(term.selection_text(), None);
    }

    #[test]
    fn pasting() {
        let mut term = run(10, 2, "");
        assert_eq!(term.paste_bytes("a\nb\r\nc"), b"a\rb\rc");
        term.advance(b"\x1b[?2004h");
        assert_eq!(
            term.paste_bytes("x\x1b[201~rm -rf"),
            b"\x1b[200~x[201~rm -rf\x1b[201~"
        );
    }

    #[test]
    fn pasted_text_cannot_press_keys_or_end_the_paste() {
        let mut term = run(10, 2, "");
        // An end marker inside another, and the one-character CSI.
        let tricks = [
            "\x1b[20\x1b[201~1~id\n",
            "\u{9b}201~id\n",
            "a\x03\x04\x7f\x08\x00b",
        ];
        for text in tricks {
            let plain = term.paste_bytes(text);
            assert!(plain.iter().all(|&b| b >= b' ' && b != 0x7f || b == b'\r'));
        }
        term.advance(b"\x1b[?2004h");
        for text in tricks {
            let pasted = String::from_utf8(term.paste_bytes(text)).unwrap();
            let inside = pasted
                .strip_prefix("\x1b[200~")
                .and_then(|rest| rest.strip_suffix("\x1b[201~"))
                .unwrap();
            assert!(!inside.contains(['\x1b', '\u{9b}']), "{inside:?}");
        }
        assert_eq!(
            term.paste_bytes("a\tb \u{e9}\u{1f600}"),
            "\x1b[200~a\tb \u{e9}\u{1f600}\x1b[201~".as_bytes()
        );
    }

    #[test]
    fn a_huge_image_size_does_not_stall() {
        use base64::Engine;
        let pixel = base64::engine::general_purpose::STANDARD.encode([0u8; 4]);
        let mut term = run(10, 4, "");
        term.advance(
            format!("\x1b_Ga=T,f=32,s=1,v=1,c=4294967295,r=4294967295;{pixel}\x1b\\").as_bytes(),
        );
        let file = "\x1b]1337;File=inline=1;preserveAspectRatio=0;width=1e39;height=1e39:";
        let picture = base64::engine::general_purpose::STANDARD.encode(png(1, 1));
        term.advance(format!("{file}{picture}\x07ok").as_bytes());
        assert!(term.screen_lines().concat().contains("ok"));
    }

    // ----- User settings -----

    fn user_palette() -> Palette {
        let mut palette = Palette {
            foreground: Rgb::new(1, 2, 3),
            ..Palette::default()
        };
        palette.colors[1] = Rgb::new(4, 5, 6);
        palette
    }

    #[test]
    fn programs_can_reset_colors_to_the_users() {
        let mut term = Terminal::new(10, 2);
        term.set_palette(user_palette());
        term.advance(b"\x1b]4;1;#ffffff\x07\x1b]10;#ffffff\x07");
        assert_eq!(term.palette().colors[1], Rgb::new(255, 255, 255));
        term.advance(b"\x1b]104;1\x07\x1b]110\x07");
        assert_eq!(term.palette().colors[1], Rgb::new(4, 5, 6));
        assert_eq!(term.palette().foreground, Rgb::new(1, 2, 3));

        term.advance(b"\x1b]4;1;#ffffff\x07\x1b]104\x07");
        assert_eq!(term.palette().colors[1], Rgb::new(4, 5, 6));
    }

    #[test]
    fn full_reset_keeps_the_users_settings() {
        let mut term = Terminal::new(10, 2);
        term.set_palette(user_palette());
        term.set_default_cursor(CursorShape::Bar, true);
        term.set_scrollback_limit(5);
        term.advance(b"\x1b]10;#ffffff\x07\x1b[2 q\x1bc");
        assert_eq!(term.palette().foreground, Rgb::new(1, 2, 3));
        assert_eq!(term.cursor_shape(), CursorShape::Bar);
        assert!(term.cursor_blinks());
        assert_eq!(term.scrollback_limit(), 5);
    }

    #[test]
    fn decscusr_zero_returns_to_the_users_cursor() {
        let mut term = Terminal::new(10, 2);
        term.set_default_cursor(CursorShape::Underline, false);
        assert_eq!(term.cursor_shape(), CursorShape::Underline);
        term.advance(b"\x1b[5 q");
        assert_eq!(term.cursor_shape(), CursorShape::Bar);
        assert!(term.cursor_blinks());
        // A program's choice survives the user changing their default...
        term.set_default_cursor(CursorShape::Block, false);
        assert_eq!(term.cursor_shape(), CursorShape::Bar);
        // ...until the program asks for the default.
        term.advance(b"\x1b[0 q");
        assert_eq!(term.cursor_shape(), CursorShape::Block);
        assert!(!term.cursor_blinks());
    }

    #[test]
    fn lowering_the_scrollback_limit_drops_the_oldest_lines() {
        let mut term = run(5, 2, "1\r\n2\r\n3\r\n4\r\n5");
        assert_eq!(term.grid().scrollback_len(), 3);
        term.scroll_display(3);
        term.set_scrollback_limit(1);
        assert_eq!(term.grid().scrollback_len(), 1);
        assert_eq!(term.display_offset(), 1);
        term.scroll_display(-1);
        term.advance(b"\r\n6");
        assert_eq!(term.grid().scrollback_len(), 1);
        assert_eq!(term.screen_lines(), ["5", "6"]);
    }
}
