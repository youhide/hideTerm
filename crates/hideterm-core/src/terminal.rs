use vte::{Params, Parser, Perform};

use crate::grid::Grid;

/// Where the next printed character goes. `x` is the column, `y` the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: usize,
    pub y: usize,
}

/// A terminal screen driven by the bytes a program writes to it.
///
/// Today it understands printable text and the basic control characters
/// (CR, LF, BS, HT). Escape sequences are parsed and skipped; colors, cursor
/// movement and the rest come in milestone M2 (see `docs/ROADMAP.md`).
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
}

impl State {
    fn carriage_return(&mut self) {
        self.cursor.x = 0;
        self.wrap_pending = false;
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

    // TODO(M2): SGR, cursor movement, erase, scroll regions, modes.
    fn csi_dispatch(
        &mut self,
        _params: &Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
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
    fn resize_clamps_cursor() {
        let mut term = run(10, 5, "\n\n\n\n0123456789");
        term.resize(4, 2);
        assert_eq!(term.cursor(), Cursor { x: 3, y: 1 });
    }
}
