use vte::{Params, Parser, Perform};

use crate::grid::{Cell, Grid};

/// Where the next printed character goes. `x` is the column, `y` the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: usize,
    pub y: usize,
}

/// A terminal screen driven by the bytes a program writes to it.
///
/// Today it understands printable text, the basic control characters
/// (CR, LF, BS, HT), cursor movement, erasing, and the status queries programs
/// send on startup: enough for a shell prompt and line editing. Other escape
/// sequences are parsed and skipped; colors, scroll regions, the alternate
/// screen and the rest come in milestone M2 (see `docs/ROADMAP.md`).
///
/// Some sequences are questions (e.g. "where is the cursor?"). The answers
/// accumulate until [`Terminal::take_responses`] collects them; the caller
/// must write them back to the program.
pub struct Terminal {
    parser: Parser,
    state: State,
}

impl Terminal {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            parser: Parser::new(),
            state: State {
                grid: Grid::new(cols, rows),
                cursor: Cursor::default(),
                wrap_pending: false,
                responses: Vec::new(),
            },
        }
    }

    /// Feeds output from the program. Sequences may be split across calls.
    pub fn advance(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.state, bytes);
    }

    pub fn grid(&self) -> &Grid {
        &self.state.grid
    }

    pub fn cursor(&self) -> Cursor {
        self.state.cursor
    }

    /// Takes the answers to queries the program sent, to be written back to it.
    pub fn take_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.responses)
    }

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let state = &mut self.state;
        state.grid.resize(cols, rows);
        state.cursor.x = state.cursor.x.min(state.grid.cols() - 1);
        state.cursor.y = state.cursor.y.min(state.grid.rows() - 1);
        state.wrap_pending = false;
    }

    /// Every line of the screen as text, without trailing blanks.
    pub fn screen_lines(&self) -> Vec<String> {
        let grid = self.grid();
        (0..grid.rows()).map(|y| grid.row_text(y)).collect()
    }
}

/// Everything the parser changes. Kept apart from [`Parser`] so that the
/// parser can borrow it mutably while it runs.
struct State {
    grid: Grid,
    cursor: Cursor,
    /// Set after printing in the last column: like xterm, the cursor stays
    /// there and the line wraps only when the next character arrives.
    wrap_pending: bool,
    /// Answers to queries, waiting for [`Terminal::take_responses`].
    responses: Vec<u8>,
}

impl State {
    fn carriage_return(&mut self) {
        self.cursor.x = 0;
        self.wrap_pending = false;
    }

    fn move_to(&mut self, x: usize, y: usize) {
        self.cursor.x = x.min(self.grid.cols() - 1);
        self.cursor.y = y.min(self.grid.rows() - 1);
        self.wrap_pending = false;
    }

    /// Blanks cells `from..to` of line `y`.
    fn erase_cells(&mut self, y: usize, from: usize, to: usize) {
        for x in from..to.min(self.grid.cols()) {
            *self.grid.cell_mut(x, y) = Cell::default();
        }
    }

    fn erase_lines(&mut self, from: usize, to: usize) {
        for y in from..to.min(self.grid.rows()) {
            self.erase_cells(y, 0, self.grid.cols());
        }
    }

    fn line_feed(&mut self) {
        if self.cursor.y + 1 == self.grid.rows() {
            self.grid.scroll_up(1);
        } else {
            self.cursor.y += 1;
        }
        self.wrap_pending = false;
    }
}

const TAB_WIDTH: usize = 8;

impl Perform for State {
    // TODO(M2): give wide characters (CJK, emoji) two cells.
    fn print(&mut self, c: char) {
        if self.wrap_pending {
            self.carriage_return();
            self.line_feed();
        }
        let Cursor { x, y } = self.cursor;
        self.grid.cell_mut(x, y).c = c;
        if x + 1 == self.grid.cols() {
            self.wrap_pending = true;
        } else {
            self.cursor.x += 1;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            // BS
            0x08 => {
                self.cursor.x = self.cursor.x.saturating_sub(1);
                self.wrap_pending = false;
            }
            // HT
            0x09 => {
                let next_stop = (self.cursor.x / TAB_WIDTH + 1) * TAB_WIDTH;
                self.cursor.x = next_stop.min(self.grid.cols() - 1);
            }
            // LF, VT, FF
            0x0a..=0x0c => self.line_feed(),
            // CR
            0x0d => self.carriage_return(),
            _ => {}
        }
    }

    // TODO(M2): SGR, scroll regions, insert/delete lines, modes.
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], _ignore: bool, action: char) {
        let mut values = params.iter().map(|p| p.first().copied().unwrap_or(0));
        let first = values.next();
        let second = values.next();
        // Counts and 1-based positions treat a missing or zero value as 1.
        let count = usize::from(first.unwrap_or(0).max(1));
        let Cursor { x, y } = self.cursor;
        let (cols, rows) = (self.grid.cols(), self.grid.rows());

        match (action, intermediates) {
            // CUU, CUD, CUF, CUB: move the cursor.
            ('A', []) => self.move_to(x, y.saturating_sub(count)),
            ('B', []) => self.move_to(x, y + count),
            ('C', []) => self.move_to(x + count, y),
            ('D', []) => self.move_to(x.saturating_sub(count), y),
            // CNL, CPL: move to the start of a following or preceding line.
            ('E', []) => self.move_to(0, y + count),
            ('F', []) => self.move_to(0, y.saturating_sub(count)),
            // CHA: move to a column. VPA: move to a line.
            ('G' | '`', []) => self.move_to(count - 1, y),
            ('d', []) => self.move_to(x, count - 1),
            // CUP: move to line;column.
            ('H' | 'f', []) => {
                let column = usize::from(second.unwrap_or(0).max(1));
                self.move_to(column - 1, count - 1);
            }
            // ED: erase in display.
            ('J', []) => match first.unwrap_or(0) {
                0 => {
                    self.erase_cells(y, x, cols);
                    self.erase_lines(y + 1, rows);
                }
                1 => {
                    self.erase_lines(0, y);
                    self.erase_cells(y, 0, x + 1);
                }
                // TODO(M2): 3 also clears the scrollback.
                2 | 3 => self.erase_lines(0, rows),
                _ => {}
            },
            // EL: erase in line.
            ('K', []) => match first.unwrap_or(0) {
                0 => self.erase_cells(y, x, cols),
                1 => self.erase_cells(y, 0, x + 1),
                2 => self.erase_cells(y, 0, cols),
                _ => {}
            },
            // ECH: erase characters, without moving the rest of the line.
            ('X', []) => self.erase_cells(y, x, x + count),
            // DCH: delete characters, pulling the rest of the line left.
            ('P', []) => {
                let count = count.min(cols - x);
                for column in x..cols - count {
                    *self.grid.cell_mut(column, y) = self.grid.row(y)[column + count];
                }
                self.erase_cells(y, cols - count, cols);
            }
            // ICH: insert blank characters, pushing the rest of the line right.
            ('@', []) => {
                let count = count.min(cols - x);
                for column in (x + count..cols).rev() {
                    *self.grid.cell_mut(column, y) = self.grid.row(y)[column - count];
                }
                self.erase_cells(y, x, x + count);
            }
            // DSR: device status report. Windows' ConPTY, among others, asks
            // for the cursor position on startup.
            ('n', []) => match first {
                Some(5) => self.responses.extend_from_slice(b"\x1b[0n"),
                Some(6) => {
                    let report = format!("\x1b[{};{}R", y + 1, x + 1);
                    self.responses.extend_from_slice(report.as_bytes());
                }
                _ => {}
            },
            // DA1: primary device attributes. Answer like a VT220 with ANSI
            // color, as xterm does.
            ('c', []) if matches!(first, None | Some(0)) => {
                self.responses.extend_from_slice(b"\x1b[?62;22c");
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cols: usize, rows: usize, input: &str) -> Terminal {
        let mut term = Terminal::new(cols, rows);
        term.advance(input.as_bytes());
        term
    }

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
    }

    #[test]
    fn scrolls_when_line_feed_hits_bottom() {
        let term = run(5, 2, "one\r\ntwo\r\nthree");
        assert_eq!(term.screen_lines(), ["two", "three"]);
    }

    #[test]
    fn backspace_and_tab() {
        let term = run(20, 1, "abc\x08X\tY");
        assert_eq!(term.screen_lines(), ["abX     Y"]);
    }

    #[test]
    fn escape_sequences_are_not_printed() {
        let term = run(10, 1, "\x1b[1;31mred\x1b[0m");
        assert_eq!(term.screen_lines(), ["red"]);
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
    fn answers_cursor_position_report() {
        let mut term = run(10, 5, "\r\nab\x1b[6n");
        assert_eq!(term.take_responses(), b"\x1b[2;3R");
        assert!(term.take_responses().is_empty());
    }

    #[test]
    fn answers_status_and_device_attributes() {
        let mut term = run(10, 1, "\x1b[5n\x1b[c");
        assert_eq!(term.take_responses(), b"\x1b[0n\x1b[?62;22c");
    }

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
    fn delete_insert_and_erase_characters() {
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2P");
        assert_eq!(term.screen_lines(), ["adef"]);
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2@");
        assert_eq!(term.screen_lines(), ["a  bcdef"]);
        let term = run(10, 1, "abcdef\x1b[2G\x1b[2X");
        assert_eq!(term.screen_lines(), ["a  def"]);
    }

    #[test]
    fn shell_line_editing() {
        // What bash sends to delete the last character typed: BS, then erase.
        let term = run(20, 1, "$ lss\x08\x1b[K");
        assert_eq!(term.screen_lines(), ["$ ls"]);
    }

    #[test]
    fn resize_clamps_cursor() {
        let mut term = run(10, 5, "\n\n\n\n0123456789");
        term.resize(4, 2);
        assert_eq!(term.cursor(), Cursor { x: 3, y: 1 });
    }
}
