//! Finding text in the scrollback and on the screen.
//!
//! Lines that wrapped are searched as the one line they were written as, so
//! a word cut by the right edge is still found. Matches are kept in line
//! numbers (see [`Grid::line`]), like selections, so they stay on their text
//! while it scrolls.

use crate::cell::Width;
use crate::grid::Grid;
use crate::selection::Point;

/// The most matches a search returns; past this, the rest are not counted.
pub const MAX_MATCHES: usize = 10_000;

/// Found text: from `start` up to, not including, `end`. Every line between
/// them is part of the match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub start: Point,
    pub end: Point,
}

impl SearchMatch {
    /// The columns of `line` the match covers, if any.
    pub fn columns(&self, line: usize, cols: usize) -> Option<std::ops::Range<usize>> {
        if line < self.start.line || line > self.end.line {
            return None;
        }
        let start = if line == self.start.line {
            self.start.col
        } else {
            0
        };
        let end = if line == self.end.line {
            self.end.col
        } else {
            cols
        };
        (start < end).then_some(start..end)
    }
}

/// Every place `query` appears, oldest first. Letter case is ignored unless
/// `case_sensitive`.
pub fn search(grid: &Grid, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
    let fold = |c: char| {
        if case_sensitive {
            c
        } else {
            c.to_lowercase().next().unwrap_or(c)
        }
    };
    let needle: Vec<char> = query.chars().map(fold).collect();
    let mut matches = Vec::new();
    if needle.is_empty() {
        return matches;
    }

    // One logical line at a time: its characters, and the cell each came
    // from (line, column, width).
    let mut text: Vec<char> = Vec::new();
    let mut cells: Vec<(Point, usize)> = Vec::new();
    let mut line = grid.first_line();
    while line <= grid.last_line() {
        text.clear();
        cells.clear();
        while let Some(row) = grid.line(line) {
            for (col, cell) in row.cells().iter().enumerate() {
                let width = match cell.width {
                    Width::Spacer => continue,
                    Width::Wide => 2,
                    Width::Single => 1,
                };
                text.push(fold(cell.c));
                cells.push((Point::new(line, col), width));
            }
            line += 1;
            if !row.is_wrapped() || line > grid.last_line() {
                break;
            }
        }

        let mut i = 0;
        while i + needle.len() <= text.len() {
            if text[i..i + needle.len()] == needle[..] {
                let (start, _) = cells[i];
                let (last, width) = cells[i + needle.len() - 1];
                matches.push(SearchMatch {
                    start,
                    end: Point::new(last.line, last.col + width),
                });
                if matches.len() == MAX_MATCHES {
                    return matches;
                }
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    matches
}

#[cfg(test)]
mod tests {
    use crate::Terminal;

    use super::*;

    fn terminal(cols: usize, text: &str) -> Terminal {
        let mut term = Terminal::new(cols, 3);
        term.advance(text.as_bytes());
        term
    }

    #[test]
    fn finds_every_match_ignoring_case() {
        let term = terminal(20, "Error one\r\nno error\r\nERROR");
        let found = search(term.grid(), "error", false);
        assert_eq!(found.len(), 3);
        assert_eq!(found[1].start.col, 3);
        assert_eq!(found[1].end.col, 8);
        assert_eq!(search(term.grid(), "error", true).len(), 1);
        assert!(search(term.grid(), "", false).is_empty());
    }

    #[test]
    fn finds_text_in_the_scrollback() {
        let term = terminal(10, "needle\r\n1\r\n2\r\n3\r\n4");
        let found = search(term.grid(), "needle", false);
        assert_eq!(found.len(), 1);
        assert!(found[0].start.line < term.grid().line_of_row(0));
    }

    #[test]
    fn finds_words_cut_by_the_edge() {
        // "abcdefgh" wraps after 5 columns: "abcde" / "fgh".
        let term = terminal(5, "abcdefgh");
        let found = search(term.grid(), "def", false);
        assert_eq!(found.len(), 1);
        let first = term.grid().line_of_row(0);
        assert_eq!(found[0].start, Point::new(first, 3));
        assert_eq!(found[0].end, Point::new(first + 1, 1));
        assert_eq!(found[0].columns(first, 5), Some(3..5));
        assert_eq!(found[0].columns(first + 1, 5), Some(0..1));
    }

    #[test]
    fn wide_characters_count_two_columns() {
        let term = terminal(20, "日本語 text");
        let found = search(term.grid(), "本語", false);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].start.col, 2);
        assert_eq!(found[0].end.col, 6);
    }
}
