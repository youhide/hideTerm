//! Selecting text with the mouse.
//!
//! A selection is kept in line numbers (see [`Grid::line`]), so it stays on
//! the same text while that text scrolls.

use std::ops::Range;

use crate::cell::Width;
use crate::grid::{Grid, Row};

/// A cell, by line number (see [`Grid::line`]) and column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Point {
    pub line: usize,
    pub col: usize,
}

impl Point {
    pub fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }
}

/// Which half of a cell the mouse is over. A character is selected only once
/// the mouse passes its middle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What a drag selects: characters, whole words (double click) or whole lines
/// (triple click).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionKind {
    Simple,
    Word,
    Line,
}

/// Characters that end a word for double-click selection, besides spaces.
/// Characters common in paths and URLs (`/ . - _ ~ : @`) stay inside words.
const WORD_SEPARATORS: &str = "\"'`()[]{}<>|,;│";

/// A selection: where the drag started and where it is now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    kind: SelectionKind,
    anchor: (Point, Side),
    head: (Point, Side),
}

/// The selected cells: from `start` up to, not including, `end`. Every line
/// between them is selected whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionRange {
    pub start: Point,
    pub end: Point,
}

impl Selection {
    pub fn new(kind: SelectionKind, point: Point, side: Side) -> Self {
        Self {
            kind,
            anchor: (point, side),
            head: (point, side),
        }
    }

    pub fn kind(&self) -> SelectionKind {
        self.kind
    }

    /// Moves the end being dragged.
    pub fn update(&mut self, point: Point, side: Side) {
        self.head = (point, side);
    }

    /// The selected cells, or `None` when nothing is selected (a click that
    /// did not cross the middle of a cell).
    pub fn range(&self, grid: &Grid) -> Option<SelectionRange> {
        let key = |(point, side): (Point, Side)| (point, side == Side::Right);
        let (mut first, mut last) = (self.anchor, self.head);
        if key(last) < key(first) {
            std::mem::swap(&mut first, &mut last);
        }
        let (start, end) = match self.kind {
            SelectionKind::Simple => {
                // Selections run between cells: before a cell whose left half
                // was clicked, after one whose right half was.
                let start = boundary(clamp(grid, first.0), first.1);
                let end = boundary(clamp(grid, last.0), last.1);
                let start = snap_to_char(grid, start, false);
                let end = snap_to_char(grid, end, true);
                if start >= end {
                    return None;
                }
                (start, end)
            }
            SelectionKind::Word => {
                let start = word_start(grid, clamp(grid, first.0));
                let end = word_end(grid, clamp(grid, last.0));
                (start, after(end))
            }
            SelectionKind::Line => (
                Point::new(logical_line_start(grid, clamp(grid, first.0).line), 0),
                Point::new(
                    logical_line_end(grid, clamp(grid, last.0).line),
                    grid.cols(),
                ),
            ),
        };
        Some(SelectionRange { start, end })
    }
}

impl SelectionRange {
    /// The selected columns of line `line`, if any.
    pub fn columns(&self, line: usize, cols: usize) -> Option<Range<usize>> {
        if line < self.start.line || line > self.end.line {
            return None;
        }
        let from = if line == self.start.line {
            self.start.col
        } else {
            0
        };
        let to = if line == self.end.line {
            self.end.col
        } else {
            cols
        };
        (from < to.min(cols)).then(|| from..to.min(cols))
    }

    /// The selected text. Lines that wrapped are joined; the others end with
    /// a newline and lose their trailing blanks.
    pub fn text(&self, grid: &Grid) -> String {
        let mut text = String::new();
        for line in self.start.line..=self.end.line {
            let Some(row) = grid.line(line) else {
                continue;
            };
            let Some(columns) = self.columns(line, grid.cols()) else {
                if line < self.end.line && !row.is_wrapped() {
                    text.push('\n');
                }
                continue;
            };
            let reaches_end = columns.end == grid.cols();
            let line_start = text.len();
            for cell in &row.cells()[columns] {
                cell.push_text(&mut text);
            }
            let joined = reaches_end && row.is_wrapped();
            if !joined {
                let trimmed = text[line_start..].trim_end_matches(' ').len();
                text.truncate(line_start + trimmed);
                if line < self.end.line {
                    text.push('\n');
                }
            }
        }
        text
    }
}

/// Keeps `point` on a line and column that exist.
fn clamp(grid: &Grid, point: Point) -> Point {
    if point.line < grid.first_line() {
        return Point::new(grid.first_line(), 0);
    }
    if point.line > grid.last_line() {
        return Point::new(grid.last_line(), grid.cols() - 1);
    }
    Point::new(point.line, point.col.min(grid.cols() - 1))
}

/// The boundary just before (Left) or after (Right) a cell.
fn boundary(point: Point, side: Side) -> Point {
    match side {
        Side::Left => point,
        Side::Right => after(point),
    }
}

fn after(point: Point) -> Point {
    Point::new(point.line, point.col + 1)
}

fn width_at(grid: &Grid, point: Point) -> Width {
    grid.line(point.line)
        .and_then(|row| row.cells().get(point.col))
        .map_or(Width::Single, |cell| cell.width)
}

/// Moves a boundary that falls inside a wide character to its edge: back for
/// a start, forward for an end.
fn snap_to_char(grid: &Grid, point: Point, forward: bool) -> Point {
    if point.col < grid.cols() && width_at(grid, point) == Width::Spacer {
        if forward {
            after(point)
        } else {
            Point::new(point.line, point.col.saturating_sub(1))
        }
    } else {
        point
    }
}

/// The character class used for word selection.
#[derive(PartialEq, Eq)]
enum Class {
    Space,
    Separator,
    Word,
}

fn class_at(grid: &Grid, point: Point) -> Class {
    let c = grid
        .line(point.line)
        .and_then(|row| row.cells().get(point.col))
        .map_or(' ', |cell| cell.c);
    if c == ' ' || c == '\t' {
        Class::Space
    } else if WORD_SEPARATORS.contains(c) {
        Class::Separator
    } else {
        Class::Word
    }
}

/// The cell before `point`, following a wrapped line back onto the line
/// above.
fn previous(grid: &Grid, point: Point) -> Option<Point> {
    if point.col > 0 {
        return Some(Point::new(point.line, point.col - 1));
    }
    let line = point.line.checked_sub(1)?;
    (line >= grid.first_line() && grid.line(line)?.is_wrapped())
        .then(|| Point::new(line, grid.cols() - 1))
}

/// The cell after `point`, following a wrapped line onto the next.
fn next(grid: &Grid, point: Point) -> Option<Point> {
    if point.col + 1 < grid.cols() {
        return Some(Point::new(point.line, point.col + 1));
    }
    (point.line < grid.last_line() && grid.line(point.line)?.is_wrapped())
        .then(|| Point::new(point.line + 1, 0))
}

/// The first cell of the word (or run of spaces, or separator) at `point`.
fn word_start(grid: &Grid, point: Point) -> Point {
    let point = snap_to_char(grid, point, false);
    let class = class_at(grid, point);
    if class == Class::Separator {
        return point;
    }
    let mut start = point;
    while let Some(prev) = previous(grid, start) {
        let width = width_at(grid, prev);
        let candidate = if width == Width::Spacer {
            match previous(grid, prev) {
                Some(p) => p,
                None => break,
            }
        } else {
            prev
        };
        if class_at(grid, candidate) != class {
            break;
        }
        start = candidate;
    }
    start
}

/// The last cell of the word (or run of spaces, or separator) at `point`.
fn word_end(grid: &Grid, point: Point) -> Point {
    let point = snap_to_char(grid, point, false);
    let class = class_at(grid, point);
    let last_cell = |p: Point| {
        if width_at(grid, p) == Width::Wide {
            next(grid, p).unwrap_or(p)
        } else {
            p
        }
    };
    if class == Class::Separator {
        return last_cell(point);
    }
    let mut end = last_cell(point);
    while let Some(candidate) = next(grid, end) {
        if class_at(grid, candidate) != class {
            break;
        }
        end = last_cell(candidate);
    }
    end
}

/// The first line of the logical line (one that may have wrapped) at `line`.
fn logical_line_start(grid: &Grid, mut line: usize) -> usize {
    while line > grid.first_line() && grid.line(line - 1).is_some_and(Row::is_wrapped) {
        line -= 1;
    }
    line
}

/// The last line of the logical line at `line`.
fn logical_line_end(grid: &Grid, mut line: usize) -> usize {
    while line < grid.last_line() && grid.line(line).is_some_and(Row::is_wrapped) {
        line += 1;
    }
    line
}
