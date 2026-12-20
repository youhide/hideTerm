//! Triggers: regular expressions run over each line of output as it ends,
//! which color what they match or tell the front end, as in iTerm2.

use regex::Regex;

use crate::cell::{Color, Width};
use crate::grid::Grid;
use crate::palette::Rgb;
use crate::selection::Point;

/// A pattern and what to do with each match.
#[derive(Clone, Debug)]
pub struct Trigger {
    regex: Regex,
    action: Action,
}

#[derive(Clone, Copy, Debug)]
enum Action {
    /// Colors the matched text.
    Highlight {
        foreground: Option<Rgb>,
        background: Option<Rgb>,
    },
    /// Sends a [`crate::TerminalEvent::Triggered`] for the front end to act
    /// on: notify, ring, run a command.
    Report,
}

impl Trigger {
    /// Colors what `pattern` matches.
    pub fn highlight(
        pattern: &str,
        foreground: Option<Rgb>,
        background: Option<Rgb>,
    ) -> Result<Self, regex::Error> {
        Ok(Self {
            regex: Regex::new(pattern)?,
            action: Action::Highlight {
                foreground,
                background,
            },
        })
    }

    /// Reports each match of `pattern`.
    pub fn report(pattern: &str) -> Result<Self, regex::Error> {
        Ok(Self {
            regex: Regex::new(pattern)?,
            action: Action::Report,
        })
    }
}

/// A match of a reporting trigger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Triggered {
    /// Which trigger, by its place in the list given to the terminal.
    pub index: usize,
    /// The whole match, then each group (empty when it took no part).
    pub captures: Vec<String>,
    /// The line it is on.
    pub line: String,
}

/// Longest logical line triggers look at, in characters: a program printing
/// a huge line without breaks should not stall the terminal.
const MAX_LINE: usize = 16 * 1024;

/// Runs `triggers` over the logical line ending at line number `last`:
/// colors the matches of highlighting triggers in `grid` and returns those
/// of reporting ones.
pub(crate) fn run(triggers: &[Trigger], grid: &mut Grid, last: usize) -> Vec<Triggered> {
    let mut first = last;
    while first > grid.first_line() && grid.line(first - 1).is_some_and(|row| row.is_wrapped()) {
        first -= 1;
    }

    // The text, and the cell each of its bytes came from.
    let mut text = String::new();
    let mut cells: Vec<Point> = Vec::new();
    for line in first..=last {
        let Some(row) = grid.line(line) else { break };
        for (col, cell) in row.cells().iter().enumerate() {
            if cell.width == Width::Spacer {
                continue;
            }
            let c = if cell.c == '\0' { ' ' } else { cell.c };
            text.push(c);
            cells.extend(std::iter::repeat_n(Point::new(line, col), c.len_utf8()));
            if cells.len() >= MAX_LINE * 4 {
                break;
            }
        }
    }
    let trimmed = text.trim_end().len();
    text.truncate(trimmed);
    if text.is_empty() {
        return Vec::new();
    }

    let mut reports = Vec::new();
    for (index, trigger) in triggers.iter().enumerate() {
        match trigger.action {
            Action::Highlight {
                foreground,
                background,
            } => {
                for found in trigger.regex.find_iter(&text) {
                    for point in byte_cells(&cells, found.range()) {
                        let Some(cell) = grid
                            .line_mut(point.line)
                            .and_then(|row| row.cells_mut().get_mut(point.col))
                        else {
                            continue;
                        };
                        if let Some(Rgb { r, g, b }) = foreground {
                            cell.style.fg = Color::Rgb(r, g, b);
                        }
                        if let Some(Rgb { r, g, b }) = background {
                            cell.style.bg = Color::Rgb(r, g, b);
                        }
                    }
                }
            }
            Action::Report => {
                for captures in trigger.regex.captures_iter(&text) {
                    reports.push(Triggered {
                        index,
                        captures: captures
                            .iter()
                            .map(|group| group.map_or_else(String::new, |m| m.as_str().to_owned()))
                            .collect(),
                        line: text.clone(),
                    });
                }
            }
        }
    }
    reports
}

/// The cells a byte range of the text covers, each once.
fn byte_cells(cells: &[Point], range: std::ops::Range<usize>) -> Vec<Point> {
    let mut points: Vec<Point> = cells[range].to_vec();
    points.dedup();
    points
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Terminal, TerminalEvent};

    fn red() -> Option<Rgb> {
        Some(Rgb::new(255, 0, 0))
    }

    #[test]
    fn highlights_matches_when_the_line_ends() {
        let mut term = Terminal::new(20, 3);
        term.set_triggers(vec![Trigger::highlight(r"\berror\b", red(), None).unwrap()]);
        term.advance(b"an error here");
        assert_eq!(
            term.visible_row(0).cells()[3].style.fg,
            Color::Default,
            "not yet"
        );
        term.advance(b"\r\n");
        let row = term.visible_row(0);
        let colored: Vec<usize> = (0..20)
            .filter(|&x| row.cells()[x].style.fg == Color::Rgb(255, 0, 0))
            .collect();
        assert_eq!(colored, (3..8).collect::<Vec<_>>());
    }

    #[test]
    fn matches_across_wrapped_rows_and_reports_groups() {
        let mut term = Terminal::new(10, 4);
        term.set_triggers(vec![
            Trigger::report(r"Build (\w+) in (\d+)s").unwrap(),
            Trigger::highlight("ok", None, red()).unwrap(),
        ]);
        term.take_events();
        term.advance("Build finished in 12s\r\n".as_bytes());
        let events = term.take_events();
        assert_eq!(
            events,
            [TerminalEvent::Triggered(Triggered {
                index: 0,
                captures: vec![
                    "Build finished in 12s".into(),
                    "finished".into(),
                    "12".into()
                ],
                line: "Build finished in 12s".into(),
            })]
        );
    }

    #[test]
    fn wide_characters_map_to_their_cells() {
        let mut term = Terminal::new(20, 2);
        term.set_triggers(vec![Trigger::highlight("界x", red(), None).unwrap()]);
        term.advance("世界x\n".as_bytes());
        let row = term.visible_row(0);
        let colored: Vec<usize> = (0..20)
            .filter(|&x| row.cells()[x].style.fg == Color::Rgb(255, 0, 0))
            .collect();
        assert_eq!(colored, [2, 4], "the wide cell and the x, not its spacer");
    }

    #[test]
    fn no_triggers_no_events() {
        let mut term = Terminal::new(20, 2);
        term.take_events();
        term.advance(b"error\r\n");
        assert!(term.take_events().is_empty());
    }
}
