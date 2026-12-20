use std::collections::VecDeque;
use std::ops::{Index, IndexMut};

use crate::cell::{Cell, Color, Width};

/// One line of cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    cells: Vec<Cell>,
    /// Whether the line continues on the next one because it ran out of
    /// columns (as opposed to ending with a newline). Used to reflow and to
    /// copy text without spurious line breaks.
    pub(crate) wrapped: bool,
}

impl Row {
    pub(crate) fn new(cols: usize, bg: Color) -> Self {
        Self {
            cells: vec![Cell::blank(bg); cols],
            wrapped: false,
        }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn is_wrapped(&self) -> bool {
        self.wrapped
    }

    pub fn len(&self) -> usize {
        self.cells.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The line as text, without trailing blanks.
    pub fn text(&self) -> String {
        let mut text = String::new();
        for cell in &self.cells {
            cell.push_text(&mut text);
        }
        text.truncate(text.trim_end().len());
        text
    }

    pub(crate) fn reset(&mut self, bg: Color) {
        self.cells.fill(Cell::blank(bg));
        self.wrapped = false;
    }

    pub(crate) fn resize(&mut self, cols: usize) {
        self.cells.resize(cols, Cell::default());
        // Never leave half of a wide character at the edge.
        if let Some(last) = self.cells.last_mut()
            && last.width == Width::Wide
        {
            *last = Cell::default();
        }
    }
}

impl Index<usize> for Row {
    type Output = Cell;
    fn index(&self, x: usize) -> &Cell {
        &self.cells[x]
    }
}

impl IndexMut<usize> for Row {
    fn index_mut(&mut self, x: usize) -> &mut Cell {
        &mut self.cells[x]
    }
}

/// A screen: `rows` lines of `cols` cells, plus the lines that scrolled off
/// its top (the scrollback), if it keeps any.
#[derive(Clone, Debug)]
pub struct Grid {
    cols: usize,
    lines: Vec<Row>,
    /// Oldest line first.
    scrollback: VecDeque<Row>,
    max_scrollback: usize,
    /// How many lines have entered the scrollback, ever, minus those that
    /// came back. It numbers lines so that a line keeps its number while it
    /// scrolls: screen line `y` is line `history + y`. Selections use it.
    history: usize,
}

impl Grid {
    /// Creates a blank grid. A zero dimension is raised to 1.
    pub fn new(cols: usize, rows: usize, max_scrollback: usize) -> Self {
        let (cols, rows) = (cols.max(1), rows.max(1));
        Self {
            cols,
            lines: vec![Row::new(cols, Color::Default); rows],
            scrollback: VecDeque::new(),
            max_scrollback,
            history: 0,
        }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.lines.len()
    }

    /// Line `y` of the screen, `0` being the top.
    pub fn row(&self, y: usize) -> &Row {
        &self.lines[y]
    }

    pub(crate) fn row_mut(&mut self, y: usize) -> &mut Row {
        &mut self.lines[y]
    }

    pub(crate) fn cell_mut(&mut self, x: usize, y: usize) -> &mut Cell {
        &mut self.lines[y][x]
    }

    /// Line `y` as text, without trailing blanks.
    pub fn row_text(&self, y: usize) -> String {
        self.lines[y].text()
    }

    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// A line of the scrollback, `0` being the most recent (the one just
    /// above the screen).
    pub fn scrollback_row(&self, i: usize) -> &Row {
        &self.scrollback[self.scrollback.len() - 1 - i]
    }

    /// The number of screen line `y` (see [`Grid::line`]).
    pub fn line_of_row(&self, y: usize) -> usize {
        self.history + y
    }

    /// The number of the oldest line still kept.
    pub fn first_line(&self) -> usize {
        self.history - self.scrollback.len()
    }

    /// The number of the bottom line of the screen.
    pub fn last_line(&self) -> usize {
        self.history + self.rows() - 1
    }

    /// A line of the scrollback or the screen by its number. Lines keep their
    /// number as they scroll; the number of screen line `y` is
    /// [`Grid::line_of_row`]. Lines dropped from the scrollback are `None`.
    pub fn line(&self, line: usize) -> Option<&Row> {
        if line >= self.history {
            self.lines.get(line - self.history)
        } else {
            let i = self.history - 1 - line;
            (i < self.scrollback.len()).then(|| self.scrollback_row(i))
        }
    }

    pub(crate) fn clear_scrollback(&mut self) {
        self.scrollback.clear();
    }

    /// Scrolls lines `top..bottom` up by `n`, blanking the `n` at the bottom.
    /// Returns how many lines entered the scrollback: only lines leaving the
    /// very top of the screen are kept.
    pub(crate) fn scroll_up(&mut self, top: usize, bottom: usize, n: usize, bg: Color) -> usize {
        let n = n.min(bottom - top);
        let keep = top == 0 && self.max_scrollback > 0;
        for i in 0..n {
            let line = &mut self.lines[top + i];
            if keep {
                let row = std::mem::replace(line, Row::new(self.cols, bg));
                self.scrollback.push_back(row);
                self.history += 1;
            } else {
                line.reset(bg);
            }
        }
        while self.scrollback.len() > self.max_scrollback {
            self.scrollback.pop_front();
        }
        self.lines[top..bottom].rotate_left(n);
        if keep { n } else { 0 }
    }

    /// Scrolls lines `top..bottom` down by `n`, blanking the `n` at the top.
    pub(crate) fn scroll_down(&mut self, top: usize, bottom: usize, n: usize, bg: Color) {
        let n = n.min(bottom - top);
        self.lines[top..bottom].rotate_right(n);
        for line in &mut self.lines[top..top + n] {
            line.reset(bg);
        }
    }

    /// Changes the number of columns, cutting or padding every line.
    // TODO(M2): reflow wrapped lines instead of cutting them.
    pub(crate) fn resize_cols(&mut self, cols: usize) {
        let cols = cols.max(1);
        self.cols = cols;
        for row in self.lines.iter_mut().chain(self.scrollback.iter_mut()) {
            row.resize(cols);
        }
    }

    /// Changes the number of lines, keeping the line at `cursor_y` on screen.
    /// When this grid keeps a scrollback, lines move between it and the
    /// screen as a regular terminal does. Returns the cursor's new line.
    pub(crate) fn resize_rows(&mut self, rows: usize, cursor_y: usize) -> usize {
        let rows = rows.max(1);
        let mut cursor_y = cursor_y;
        if rows < self.rows() {
            // Lines above the cursor leave through the top; the rest are cut
            // from the bottom.
            let excess = (cursor_y + 1).saturating_sub(rows);
            let removed: Vec<Row> = self.lines.drain(..excess).collect();
            if self.max_scrollback > 0 {
                self.history += removed.len();
                self.scrollback.extend(removed);
                while self.scrollback.len() > self.max_scrollback {
                    self.scrollback.pop_front();
                }
            }
            cursor_y -= excess;
            self.lines.truncate(rows);
        } else {
            // Bring lines back from the scrollback, then pad the bottom.
            let pulled = (rows - self.rows()).min(self.scrollback.len());
            for _ in 0..pulled {
                if let Some(row) = self.scrollback.pop_back() {
                    self.lines.insert(0, row);
                    self.history -= 1;
                }
            }
            cursor_y += pulled;
            self.lines.resize(rows, Row::new(self.cols, Color::Default));
        }
        cursor_y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with_rows(lines: &[&str], max_scrollback: usize) -> Grid {
        let cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1);
        let mut grid = Grid::new(cols, lines.len(), max_scrollback);
        for (y, line) in lines.iter().enumerate() {
            for (x, c) in line.chars().enumerate() {
                grid.cell_mut(x, y).c = c;
            }
        }
        grid
    }

    fn texts(grid: &Grid) -> Vec<String> {
        (0..grid.rows()).map(|y| grid.row_text(y)).collect()
    }

    #[test]
    fn scroll_up_keeps_top_lines_in_scrollback() {
        let mut grid = grid_with_rows(&["aa", "bb", "cc"], 10);
        assert_eq!(grid.scroll_up(0, 3, 1, Color::Default), 1);
        assert_eq!(texts(&grid), ["bb", "cc", ""]);
        assert_eq!(grid.scrollback_row(0).text(), "aa");
    }

    #[test]
    fn scroll_inside_a_region_keeps_nothing() {
        let mut grid = grid_with_rows(&["aa", "bb", "cc", "dd"], 10);
        assert_eq!(grid.scroll_up(1, 3, 1, Color::Default), 0);
        assert_eq!(texts(&grid), ["aa", "cc", "", "dd"]);
        grid.scroll_down(1, 3, 1, Color::Default);
        assert_eq!(texts(&grid), ["aa", "", "cc", "dd"]);
        assert_eq!(grid.scrollback_len(), 0);
    }

    #[test]
    fn scrollback_is_bounded() {
        let mut grid = grid_with_rows(&["a", "b", "c"], 2);
        grid.scroll_up(0, 3, 3, Color::Default);
        assert_eq!(grid.scrollback_len(), 2);
        assert_eq!(grid.scrollback_row(0).text(), "c");
        assert_eq!(grid.scrollback_row(1).text(), "b");
    }

    #[test]
    fn shrinking_rows_pushes_lines_above_cursor_to_scrollback() {
        let mut grid = grid_with_rows(&["a", "b", "c", "d"], 10);
        let cursor_y = grid.resize_rows(2, 3);
        assert_eq!(cursor_y, 1);
        assert_eq!(texts(&grid), ["c", "d"]);
        assert_eq!(grid.scrollback_len(), 2);

        let cursor_y = grid.resize_rows(4, cursor_y);
        assert_eq!(cursor_y, 3);
        assert_eq!(texts(&grid), ["a", "b", "c", "d"]);
    }

    #[test]
    fn resize_cols_cuts_and_pads() {
        let mut grid = grid_with_rows(&["abc", "def"], 0);
        grid.resize_cols(2);
        assert_eq!(texts(&grid), ["ab", "de"]);
        grid.resize_cols(4);
        assert_eq!(grid.row(0).len(), 4);
    }

    #[test]
    fn lines_keep_their_number_as_they_scroll() {
        let mut grid = grid_with_rows(&["a", "b", "c"], 10);
        assert_eq!(grid.line_of_row(1), 1);
        grid.scroll_up(0, 3, 2, Color::Default);
        assert_eq!(grid.first_line(), 0);
        assert_eq!(grid.line(1).unwrap().text(), "b");
        assert_eq!(grid.line(2).unwrap().text(), "c");
        assert_eq!(grid.line_of_row(0), 2);
        assert_eq!(grid.last_line(), 4);
        assert!(grid.line(5).is_none());
    }

    #[test]
    fn dropped_lines_are_gone() {
        let mut grid = grid_with_rows(&["a", "b"], 1);
        grid.scroll_up(0, 2, 2, Color::Default);
        assert_eq!(grid.first_line(), 1);
        assert!(grid.line(0).is_none());
        assert_eq!(grid.line(1).unwrap().text(), "b");
    }

    #[test]
    fn zero_size_is_raised_to_one() {
        let grid = Grid::new(0, 0, 0);
        assert_eq!((grid.cols(), grid.rows()), (1, 1));
    }
}
