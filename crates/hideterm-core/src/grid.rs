use std::collections::VecDeque;
use std::ops::{Index, IndexMut};
use std::time::{Duration, Instant};

use crate::cell::{Cell, Color, Width};
use crate::image::ImageSlice;
use crate::terminal::Cursor;

/// One line of cells.
#[derive(Clone, Debug)]
pub struct Row {
    cells: Vec<Cell>,
    /// Whether the line continues on the next one because it ran out of
    /// columns (as opposed to ending with a newline). Used to reflow and to
    /// copy text without spurious line breaks.
    pub(crate) wrapped: bool,
    /// Cells from this column on are known to be default blanks, so
    /// clearing the line only touches the ones before. Most lines are much
    /// shorter than the screen is wide, and scrolling clears a line each
    /// time.
    occupied: usize,
    /// What shell integration (OSC 133) said about this line.
    pub(crate) mark: Option<Mark>,
    /// On a prompt's line: the command run at it, once it runs.
    pub(crate) command: Option<Box<CommandInfo>>,
    /// The parts of images shown on this line, drawn over the cells'
    /// backgrounds and under their text. Boxed, and None when there are
    /// none, as on almost every line: scrolling moves rows around, so they
    /// are kept small.
    #[allow(clippy::box_collection)]
    images: Option<Box<Vec<ImageSlice>>>,
}

/// What a line is to the shell, as shell integration (OSC 133) reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A prompt starts on this line, with the state of the command typed at
    /// it.
    Prompt(CommandState),
    /// A command's output starts on this line.
    Output,
}

/// A command shell integration saw run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandInfo {
    /// The command line, when the shell told.
    pub text: Option<String>,
    pub started: Instant,
    /// How long it ran, once it ended.
    pub duration: Option<Duration>,
}

/// How the command typed at a prompt went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandState {
    /// Nothing ran yet: the prompt is waiting, or the line was empty.
    Waiting,
    Running,
    Succeeded,
    /// Failed with this exit status.
    Failed(i32),
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells && self.wrapped == other.wrapped
    }
}

impl Eq for Row {}

impl Row {
    pub(crate) fn new(cols: usize, bg: Color) -> Self {
        Self {
            cells: vec![Cell::blank(bg); cols],
            wrapped: false,
            occupied: if bg == Color::Default { 0 } else { cols },
            mark: None,
            command: None,
            images: None,
        }
    }

    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub(crate) fn cells_mut(&mut self) -> &mut [Cell] {
        &mut self.cells
    }

    pub fn is_wrapped(&self) -> bool {
        self.wrapped
    }

    /// What shell integration said about this line, if anything.
    pub fn mark(&self) -> Option<Mark> {
        self.mark
    }

    /// On a prompt's line, the command that ran at it.
    pub fn command(&self) -> Option<&CommandInfo> {
        self.command.as_deref()
    }

    /// The parts of images on this line.
    pub fn images(&self) -> &[ImageSlice] {
        self.images.as_deref().map_or(&[], Vec::as_slice)
    }

    pub(crate) fn push_image(&mut self, slice: ImageSlice) {
        self.images.get_or_insert_default().push(slice);
    }

    /// Keeps only the images `keep` says to.
    pub(crate) fn retain_images(&mut self, keep: impl FnMut(&ImageSlice) -> bool) {
        if let Some(images) = &mut self.images {
            images.retain(keep);
            if images.is_empty() {
                self.images = None;
            }
        }
    }

    /// Removes the images that cover any of the columns `from..to`.
    pub(crate) fn erase_images(&mut self, from: usize, to: usize) {
        self.retain_images(|slice| slice.col >= to || slice.col + slice.columns() <= from);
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
        if bg == Color::Default {
            let occupied = self.occupied.min(self.cells.len());
            self.cells[..occupied].fill(Cell::default());
            self.occupied = 0;
        } else {
            self.cells.fill(Cell::blank(bg));
            self.occupied = self.cells.len();
        }
        self.wrapped = false;
        self.mark = None;
        self.command = None;
        self.images = None;
    }

    pub(crate) fn resize(&mut self, cols: usize) {
        self.cells.resize(cols, Cell::default());
        self.occupied = self.occupied.min(cols);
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
        self.occupied = self.occupied.max(x + 1);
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

    /// A copy of the screen alone, without the scrollback, numbering its
    /// lines as this one does.
    pub(crate) fn screen_copy(&self) -> Self {
        Self {
            cols: self.cols,
            lines: self.lines.clone(),
            scrollback: VecDeque::new(),
            max_scrollback: 0,
            history: self.history,
        }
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

    pub(crate) fn line_mut(&mut self, line: usize) -> Option<&mut Row> {
        if line >= self.history {
            self.lines.get_mut(line - self.history)
        } else {
            let i = self.history - 1 - line;
            let len = self.scrollback.len();
            (i < len).then(|| &mut self.scrollback[len - 1 - i])
        }
    }

    /// How many lines the scrollback keeps at most.
    pub fn max_scrollback(&self) -> usize {
        self.max_scrollback
    }

    /// Changes how many lines the scrollback keeps, dropping the oldest ones
    /// if it now holds too many.
    pub(crate) fn set_max_scrollback(&mut self, max: usize) {
        self.max_scrollback = max;
        let excess = self.scrollback.len().saturating_sub(max);
        self.scrollback.drain(..excess);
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
            if keep {
                // Once the scrollback is full, its oldest line is reused for
                // the new blank one instead of allocating.
                let blank = if self.scrollback.len() >= self.max_scrollback {
                    let mut row = self
                        .scrollback
                        .pop_front()
                        .unwrap_or_else(|| Row::new(self.cols, bg));
                    row.resize(self.cols);
                    row.reset(bg);
                    row
                } else {
                    Row::new(self.cols, bg)
                };
                let row = std::mem::replace(&mut self.lines[top + i], blank);
                self.scrollback.push_back(row);
                self.history += 1;
            } else {
                self.lines[top + i].reset(bg);
            }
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

    /// Changes the number of columns, cutting or padding every line. For
    /// screens whose programs redraw them on resize (the alternate screen).
    pub(crate) fn resize_cols(&mut self, cols: usize) {
        let cols = cols.max(1);
        self.cols = cols;
        for row in self.lines.iter_mut().chain(self.scrollback.iter_mut()) {
            row.resize(cols);
        }
    }

    /// Changes the number of columns, rewrapping lines: a line that wrapped
    /// is joined back and split again at the new width, so narrowing and
    /// widening the window loses nothing. Returns where the cursor ends up.
    pub(crate) fn reflow(&mut self, cols: usize, cursor: Cursor) -> Cursor {
        let cols = cols.max(1);
        if cols == self.cols {
            return cursor;
        }
        let rows = self.rows();
        let old_scrollback = self.scrollback.len();
        let all: Vec<Row> = self
            .scrollback
            .drain(..)
            .chain(self.lines.drain(..))
            .collect();

        // Join wrapped rows into logical lines, noting where the cursor and
        // the top of the screen fall in them.
        let mut logical: Vec<Vec<Cell>> = Vec::new();
        type Marks = (Option<Mark>, Option<Box<CommandInfo>>);
        let mut marks: Vec<Marks> = Vec::new();
        let mut images: Vec<Vec<ImageSlice>> = Vec::new();
        let mut current: Vec<Cell> = Vec::new();
        let mut current_mark: Marks = (None, None);
        let mut current_images: Vec<ImageSlice> = Vec::new();
        let mut cursor_at = (0, 0);
        let mut top_at = (0, 0);
        for (i, row) in all.into_iter().enumerate() {
            let offset = current.len();
            current_images.extend(row.images.into_iter().flat_map(|images| *images).map(
                |mut slice| {
                    slice.col += offset;
                    slice
                },
            ));
            let cells = row.cells;
            // A wide character that did not fit at the end of a row left a
            // blank behind; it is not part of the text.
            if cells.first().is_some_and(|cell| cell.width == Width::Wide)
                && current.last().is_some_and(Cell::is_blank)
            {
                current.pop();
            }
            if i == old_scrollback + cursor.y {
                cursor_at = (logical.len(), current.len() + cursor.x);
            }
            if i == old_scrollback {
                top_at = (logical.len(), current.len());
            }
            current.extend(cells);
            current_mark.0 = current_mark.0.or(row.mark);
            current_mark.1 = current_mark.1.take().or(row.command);
            if !row.wrapped {
                logical.push(std::mem::take(&mut current));
                marks.push(std::mem::take(&mut current_mark));
                images.push(std::mem::take(&mut current_images));
            }
        }
        if !current.is_empty() {
            logical.push(current);
            marks.push(current_mark);
            images.push(current_images);
        }

        // Split them again at the new width.
        let mut out: Vec<Row> = Vec::new();
        let mut new_cursor = (0, 0);
        let mut new_top = 0;
        for (index, ((mut cells, mark), line_images)) in
            logical.into_iter().zip(marks).zip(images).enumerate()
        {
            let first_row = out.len();
            while cells.last().is_some_and(Cell::is_blank) {
                cells.pop();
            }
            let mut splitter = Splitter::new(cols);
            let mut i = 0;
            while i < cells.len() {
                let wide = cells[i].width == Width::Wide;
                let start = splitter.place(wide, &mut out);
                if cursor_at == (index, i) || (wide && cursor_at == (index, i + 1)) {
                    new_cursor = (out.len(), start);
                }
                if top_at == (index, i) {
                    new_top = out.len();
                }
                if wide && cols >= 2 {
                    splitter.push(cells[i].clone());
                    splitter.push(Cell::new(' ', cells[i].style, Width::Spacer));
                    i += if cells.get(i + 1).is_some_and(|c| c.width == Width::Spacer) {
                        2
                    } else {
                        1
                    };
                } else {
                    let mut cell = cells[i].clone();
                    if cell.width != Width::Single {
                        // No room for a wide character, or a stray spacer.
                        cell = Cell::default();
                    }
                    splitter.push(cell);
                    i += 1;
                }
            }
            // The cursor or the screen top past the end of the text: count
            // on from the end in blanks.
            let beyond = |offset: usize, splitter: &Splitter, out: &Vec<Row>| {
                let col = splitter.x + (offset - cells.len());
                (out.len() + col / cols, col % cols)
            };
            if cursor_at.0 == index && cursor_at.1 >= cells.len() {
                new_cursor = beyond(cursor_at.1, &splitter, &out);
            }
            if top_at.0 == index && top_at.1 >= cells.len() {
                new_top = beyond(top_at.1, &splitter, &out).0;
            }
            splitter.finish(&mut out);
            (out[first_row].mark, out[first_row].command) = mark;
            // Images stay where their line starts; most stand on lines of
            // their own, which do not rewrap.
            if !line_images.is_empty() {
                out[first_row].images = Some(Box::new(line_images));
            }
        }
        while out.len() <= new_cursor.0 {
            out.push(Row::new(cols, Color::Default));
        }

        // Narrowing keeps the old top line at the top (unless the cursor
        // would fall off the bottom); widening keeps the cursor on the same
        // line of the screen, bringing lines back from the scrollback.
        let (cursor_row, cursor_col) = new_cursor;
        let mut start = new_top.min(cursor_row.saturating_sub(cursor.y));
        if cursor_row >= start + rows {
            start = cursor_row + 1 - rows;
        }
        let mut screen = out.split_off(start);
        screen.truncate(rows);
        screen.resize(rows, Row::new(cols, Color::Default));

        self.cols = cols;
        self.history = self.history - old_scrollback + out.len();
        self.scrollback = out.into();
        if self.max_scrollback == 0 {
            self.scrollback.clear();
        }
        while self.scrollback.len() > self.max_scrollback {
            self.scrollback.pop_front();
        }
        self.lines = screen;
        Cursor {
            x: cursor_col.min(cols - 1),
            y: cursor_row - start,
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

/// Fills rows of a fixed width, one cell at a time.
struct Splitter {
    cols: usize,
    row: Vec<Cell>,
    /// The next column.
    x: usize,
}

impl Splitter {
    fn new(cols: usize) -> Self {
        Self {
            cols,
            row: Vec::with_capacity(cols),
            x: 0,
        }
    }

    /// Makes room for a character, starting a new row if it does not fit.
    /// Returns the column it goes in.
    fn place(&mut self, wide: bool, out: &mut Vec<Row>) -> usize {
        let width = if wide && self.cols >= 2 { 2 } else { 1 };
        if self.x + width > self.cols {
            self.end_row(true, out);
        }
        self.x
    }

    fn push(&mut self, cell: Cell) {
        self.row.push(cell);
        self.x += 1;
    }

    fn end_row(&mut self, wrapped: bool, out: &mut Vec<Row>) {
        let mut cells = std::mem::replace(&mut self.row, Vec::with_capacity(self.cols));
        cells.resize(self.cols, Cell::default());
        out.push(Row {
            occupied: cells.len(),
            cells,
            wrapped,
            mark: None,
            command: None,
            images: None,
        });
        self.x = 0;
    }

    fn finish(mut self, out: &mut Vec<Row>) {
        self.end_row(false, out);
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
