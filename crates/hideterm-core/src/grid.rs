/// One character position on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
}

impl Default for Cell {
    fn default() -> Self {
        Self { c: ' ' }
    }
}

/// The visible screen: `rows` lines of `cols` cells each.
#[derive(Clone, Debug)]
pub struct Grid {
    cols: usize,
    rows: usize,
    cells: Vec<Cell>,
}

impl Grid {
    /// Creates a blank grid. A zero dimension is raised to 1.
    pub fn new(cols: usize, rows: usize) -> Self {
        let (cols, rows) = (cols.max(1), rows.max(1));
        Self {
            cols,
            rows,
            cells: vec![Cell::default(); cols * rows],
        }
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// The cells of line `y`, left to right.
    pub fn row(&self, y: usize) -> &[Cell] {
        let start = y * self.cols;
        &self.cells[start..start + self.cols]
    }

    pub fn cell_mut(&mut self, x: usize, y: usize) -> &mut Cell {
        &mut self.cells[y * self.cols + x]
    }

    /// Line `y` as text, without trailing blanks.
    pub fn row_text(&self, y: usize) -> String {
        let text: String = self.row(y).iter().map(|cell| cell.c).collect();
        text.trim_end().to_owned()
    }

    /// Moves every line up by `n`, dropping the top ones and blanking the
    /// bottom ones.
    // TODO(M2): keep the dropped lines in a scrollback buffer.
    pub fn scroll_up(&mut self, n: usize) {
        let n = n.min(self.rows);
        self.cells.drain(..n * self.cols);
        self.cells.resize(self.rows * self.cols, Cell::default());
    }

    /// Changes the size, cutting or padding lines on the right and bottom.
    // TODO(M2): reflow wrapped lines instead of cutting them.
    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        let mut cells = vec![Cell::default(); cols * rows];
        for y in 0..rows.min(self.rows) {
            let n = cols.min(self.cols);
            cells[y * cols..y * cols + n].copy_from_slice(&self.row(y)[..n]);
        }
        *self = Self { cols, rows, cells };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid_with_rows(lines: &[&str]) -> Grid {
        let cols = lines.iter().map(|l| l.chars().count()).max().unwrap_or(1);
        let mut grid = Grid::new(cols, lines.len());
        for (y, line) in lines.iter().enumerate() {
            for (x, c) in line.chars().enumerate() {
                grid.cell_mut(x, y).c = c;
            }
        }
        grid
    }

    #[test]
    fn scroll_up_drops_top_lines_and_blanks_bottom() {
        let mut grid = grid_with_rows(&["aa", "bb", "cc"]);
        grid.scroll_up(1);
        assert_eq!(grid.row_text(0), "bb");
        assert_eq!(grid.row_text(1), "cc");
        assert_eq!(grid.row_text(2), "");
    }

    #[test]
    fn resize_keeps_top_left_content() {
        let mut grid = grid_with_rows(&["abc", "def"]);
        grid.resize(2, 3);
        assert_eq!((grid.cols(), grid.rows()), (2, 3));
        assert_eq!(grid.row_text(0), "ab");
        assert_eq!(grid.row_text(1), "de");
        assert_eq!(grid.row_text(2), "");
    }

    #[test]
    fn zero_size_is_raised_to_one() {
        let grid = Grid::new(0, 0);
        assert_eq!((grid.cols(), grid.rows()), (1, 1));
    }
}
