//! Links under the mouse: hyperlinks programs make (OSC 8), and URLs found
//! in the text.

use std::ops::Range;

use crate::cell::Width;
use crate::grid::Grid;
use crate::selection::Point;

/// A link and where it is: from `start` up to, not including, `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub url: String,
    pub start: Point,
    pub end: Point,
}

impl Link {
    /// The columns of `line` the link covers, if any.
    pub fn columns(&self, line: usize, cols: usize) -> Option<Range<usize>> {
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

/// URL schemes recognized in plain text.
const SCHEMES: &[&str] = &[
    "https://", "http://", "file://", "ftp://", "ssh://", "git://", "mailto:",
];

/// One character of a logical line: the cell it came from, its width and
/// its link id.
struct Char {
    c: char,
    point: Point,
    width: usize,
    link: u32,
}

/// The link at column `col` of line number `line`, if there is one.
pub fn link_at(grid: &Grid, links: &[String], line: usize, col: usize) -> Option<Link> {
    let chars = logical_line(grid, line);
    let index = chars.iter().position(|ch| {
        ch.point.line == line && (ch.point.col..ch.point.col + ch.width).contains(&col)
    })?;

    // A program's hyperlink: the run of cells with its id.
    let id = chars[index].link;
    if id != 0 {
        let url = links.get(id as usize - 1)?.clone();
        let start = chars[..index]
            .iter()
            .rposition(|ch| ch.link != id)
            .map_or(0, |i| i + 1);
        let end = chars[index..]
            .iter()
            .position(|ch| ch.link != id)
            .map_or(chars.len(), |i| index + i);
        return Some(span(&chars, start..end, url));
    }

    let text: Vec<char> = chars.iter().map(|ch| ch.c).collect();
    let range = urls(&text)
        .into_iter()
        .find(|range| range.contains(&index))?;
    let url = text[range.clone()].iter().collect();
    Some(span(&chars, range, url))
}

fn span(chars: &[Char], range: Range<usize>, url: String) -> Link {
    let first = &chars[range.start];
    let last = &chars[range.end - 1];
    Link {
        url,
        start: first.point,
        end: Point::new(last.point.line, last.point.col + last.width),
    }
}

/// The characters of the line `line` is part of, wrapped rows joined.
fn logical_line(grid: &Grid, line: usize) -> Vec<Char> {
    let mut first = line;
    while first > grid.first_line() && grid.line(first - 1).is_some_and(|row| row.is_wrapped()) {
        first -= 1;
    }
    let mut chars = Vec::new();
    let mut current = first;
    while let Some(row) = grid.line(current) {
        for (col, cell) in row.cells().iter().enumerate() {
            let width = match cell.width {
                Width::Spacer => continue,
                Width::Wide => 2,
                Width::Single => 1,
            };
            chars.push(Char {
                c: cell.c,
                point: Point::new(current, col),
                width,
                link: cell.link,
            });
        }
        if !row.is_wrapped() {
            break;
        }
        current += 1;
    }
    chars
}

/// Where URLs are in `text`.
pub(crate) fn urls(text: &[char]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let Some(scheme) = SCHEMES
            .iter()
            .find(|scheme| starts_with(&text[i..], scheme))
        else {
            i += 1;
            continue;
        };
        // A scheme in the middle of a word ("xhttps://") is not one.
        if i > 0 && text[i - 1].is_alphanumeric() {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + scheme.len();
        while end < text.len() && is_url_char(text[end]) {
            end += 1;
        }
        end = trim_end(&text[start..end]) + start;
        if end > start + scheme.len() {
            found.push(start..end);
        }
        i = end.max(i + 1);
    }
    found
}

fn starts_with(text: &[char], prefix: &str) -> bool {
    let mut chars = text.iter();
    prefix
        .chars()
        .all(|p| chars.next().is_some_and(|c| c.eq_ignore_ascii_case(&p)))
}

fn is_url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '<' | '>' | '"' | '`' | '│')
}

/// The length of `url` without punctuation that ends the sentence around
/// it: `(see https://a.b/c).` keeps `https://a.b/c`, but `https://a.b/(c)`
/// keeps its parenthesis.
fn trim_end(url: &[char]) -> usize {
    let mut end = url.len();
    while end > 0 {
        let c = url[end - 1];
        let unbalanced = |open: char, close: char| {
            let opened = url[..end].iter().filter(|&&x| x == open).count();
            let closed = url[..end].iter().filter(|&&x| x == close).count();
            closed > opened
        };
        let trim = match c {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' => true,
            ')' => unbalanced('(', ')'),
            ']' => unbalanced('[', ']'),
            '}' => unbalanced('{', '}'),
            _ => false,
        };
        if !trim {
            break;
        }
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Terminal;

    fn found(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        urls(&chars)
            .into_iter()
            .map(|range| chars[range].iter().collect())
            .collect()
    }

    #[test]
    fn finds_urls_in_text() {
        assert_eq!(
            found("see https://example.com/a?b=1#c now"),
            ["https://example.com/a?b=1#c"]
        );
        assert_eq!(found("(see https://a.b/c)."), ["https://a.b/c"]);
        assert_eq!(
            found("https://en.wikipedia.org/wiki/Rust_(language)"),
            ["https://en.wikipedia.org/wiki/Rust_(language)"]
        );
        assert_eq!(
            found("<http://x.y>, mailto:me@x.y"),
            ["http://x.y", "mailto:me@x.y"]
        );
        assert_eq!(found("file:///etc/hosts: done"), ["file:///etc/hosts"]);
        assert!(found("https:// alone, and xhttps://no").is_empty());
    }

    #[test]
    fn finds_the_url_under_a_cell_across_wrapped_lines() {
        let mut term = Terminal::new(12, 4);
        term.advance(b"go https://a.io/long/path ok");
        // "go https://a" / ".io/long/pat" / "h ok"
        let link = term.link_at(5, 1).expect("a link under the mouse");
        assert_eq!(link.url, "https://a.io/long/path");
        assert_eq!(link.columns(link.start.line, 12), Some(3..12));
        assert_eq!(link.columns(link.end.line, 12), Some(0..1));
        assert!(term.link_at(0, 0).is_none());
        assert!(term.link_at(2, 2).is_none());
    }

    #[test]
    fn programs_make_hyperlinks() {
        let mut term = Terminal::new(30, 2);
        term.advance(b"a \x1b]8;id=1;https://x.y/z\x1b\\click me\x1b]8;;\x1b\\ b");
        let link = term.link_at(4, 0).expect("the hyperlink");
        assert_eq!(link.url, "https://x.y/z");
        assert_eq!((link.start.col, link.end.col), (2, 10));
        assert!(term.link_at(11, 0).is_none());
        // A reset clears the screen, and the link with it.
        term.advance(b"\x1bc");
        assert!(term.link_at(4, 0).is_none(), "the screen was cleared");
    }
}
