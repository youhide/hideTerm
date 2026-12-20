//! Links under the mouse: hyperlinks programs make (OSC 8), URLs found in
//! the text, and what look like file paths, which the front end opens in an
//! editor once it has checked the file is there.

use std::ops::Range;

use crate::cell::Width;
use crate::grid::Grid;
use crate::selection::Point;

/// A link and where it is: from `start` up to, not including, `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The URL, or for [`LinkKind::File`], the path as written.
    pub target: String,
    pub kind: LinkKind,
    pub start: Point,
    pub end: Point,
}

/// What a link points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Url,
    /// Text that looks like a file path, maybe followed by a line and a
    /// column (`src/main.rs:12:5`). It may not be a file at all: the front
    /// end checks, relative to the shell's directory.
    File {
        line: Option<u32>,
        column: Option<u32>,
    },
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
pub(crate) struct Char {
    pub(crate) c: char,
    pub(crate) point: Point,
    pub(crate) width: usize,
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
        return Some(span(&chars, start..end, url, LinkKind::Url));
    }

    let text: Vec<char> = chars.iter().map(|ch| ch.c).collect();
    if let Some(range) = urls(&text).into_iter().find(|range| range.contains(&index)) {
        let url = text[range.clone()].iter().collect();
        return Some(span(&chars, range, url, LinkKind::Url));
    }
    let (range, path, kind) = file_at(&text, index)?;
    Some(span(&chars, range, path, kind))
}

fn span(chars: &[Char], range: Range<usize>, target: String, kind: LinkKind) -> Link {
    let first = &chars[range.start];
    let last = &chars[range.end - 1];
    Link {
        target,
        kind,
        start: first.point,
        end: Point::new(last.point.line, last.point.col + last.width),
    }
}

/// The characters of the line `line` is part of, wrapped rows joined.
pub(crate) fn logical_line(grid: &Grid, line: usize) -> Vec<Char> {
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

/// The file path around `text[index]`, if the word there looks like one:
/// where it is (with its line and column), the path, and the line and
/// column.
fn file_at(text: &[char], index: usize) -> Option<(Range<usize>, String, LinkKind)> {
    if ends_path(text[index]) {
        return None;
    }
    let start = text[..index]
        .iter()
        .rposition(|&c| ends_path(c))
        .map_or(0, |i| i + 1);
    let end = text[index..]
        .iter()
        .position(|&c| ends_path(c))
        .map_or(text.len(), |i| index + i);
    let word = &text[start..end];

    // The path runs to the first colon, but for a drive letter's (`C:\`).
    let drive = word.len() > 2
        && word[0].is_ascii_alphabetic()
        && word[1] == ':'
        && matches!(word[2], '\\' | '/');
    let path_end = word
        .iter()
        .enumerate()
        .position(|(i, &c)| c == ':' && !(drive && i == 1))
        .unwrap_or(word.len());
    let path_end = trim_path_end(&word[..path_end]);
    let path: String = word[..path_end].iter().collect();
    if !looks_like_path(&path) {
        return None;
    }

    // `:line` and `:line:column`, as compilers and grep print them.
    let mut numbers = [None, None];
    let mut used = path_end;
    for number in &mut numbers {
        if word.get(used) != Some(&':') {
            break;
        }
        let digits = word[used + 1..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .count();
        if digits == 0 {
            break;
        }
        let text: String = word[used + 1..used + 1 + digits].iter().collect();
        *number = text.parse().ok();
        used += 1 + digits;
    }
    if index >= start + used {
        return None;
    }
    let kind = LinkKind::File {
        line: numbers[0],
        column: numbers[1],
    };
    Some((start..start + used, path, kind))
}

/// Characters that end a path in running text.
pub(crate) fn ends_path(c: char) -> bool {
    c.is_whitespace()
        || c.is_control()
        || matches!(
            c,
            '"' | '\''
                | '`'
                | '<'
                | '>'
                | '|'
                | '('
                | ')'
                | '['
                | ']'
                | '{'
                | '}'
                | ','
                | ';'
                | '='
                | '│'
        )
}

/// The length of `path` without the punctuation that ends a sentence.
pub(crate) fn trim_path_end(path: &[char]) -> usize {
    path.iter()
        .rposition(|c| !matches!(c, '.' | '!' | '?'))
        .map_or(0, |i| i + 1)
}

/// Whether `path` could name a file: it has a directory in it, starts at
/// home, or has an extension.
pub(crate) fn looks_like_path(path: &str) -> bool {
    if path.is_empty() || path.contains("://") {
        return false;
    }
    if path.contains(['/', '\\']) || path.starts_with('~') {
        return path.chars().any(|c| c.is_alphanumeric());
    }
    match path.rsplit_once('.') {
        Some((name, extension)) => {
            !name.is_empty()
                && (1..=10).contains(&extension.len())
                && extension.chars().all(|c| c.is_ascii_alphanumeric())
                && extension.chars().any(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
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
        assert_eq!(link.target, "https://a.io/long/path");
        assert_eq!(link.columns(link.start.line, 12), Some(3..12));
        assert_eq!(link.columns(link.end.line, 12), Some(0..1));
        assert!(term.link_at(0, 0).is_none());
        assert!(term.link_at(2, 2).is_none());
    }

    fn file(text: &str, col: usize) -> Option<(String, LinkKind, usize, usize)> {
        let mut term = Terminal::new(60, 2);
        term.advance(text.as_bytes());
        let link = term.link_at(col, 0)?;
        Some((link.target, link.kind, link.start.col, link.end.col))
    }

    fn at(line: Option<u32>, column: Option<u32>) -> LinkKind {
        LinkKind::File { line, column }
    }

    #[test]
    fn finds_file_paths_with_their_line_and_column() {
        assert_eq!(
            file("--> src/main.rs:12:5", 6),
            Some(("src/main.rs".into(), at(Some(12), Some(5)), 4, 20))
        );
        assert_eq!(
            file("a.py:7: error", 0),
            Some(("a.py".into(), at(Some(7), None), 0, 6))
        );
        assert_eq!(
            file("open '~/notes/todo.md'.", 9),
            Some(("~/notes/todo.md".into(), at(None, None), 6, 21))
        );
        assert_eq!(
            file(r"C:\code\lib.rs:3", 4),
            Some((r"C:\code\lib.rs".into(), at(Some(3), None), 0, 16))
        );
        assert_eq!(
            file("see Cargo.toml.", 5),
            Some(("Cargo.toml".into(), at(None, None), 4, 14))
        );
        // Words that are not paths.
        assert_eq!(file("version 1.2 is out", 9), None);
        assert_eq!(file("hello world", 2), None);
        assert_eq!(file("a.py: error", 7), None, "the text after the path");
    }

    #[test]
    fn urls_win_over_paths() {
        let (target, kind, _, _) = file("at https://x.io/a/b.rs ok", 10).unwrap();
        assert_eq!(
            (target.as_str(), kind),
            ("https://x.io/a/b.rs", LinkKind::Url)
        );
    }

    #[test]
    fn programs_make_hyperlinks() {
        let mut term = Terminal::new(30, 2);
        term.advance(b"a \x1b]8;id=1;https://x.y/z\x1b\\click me\x1b]8;;\x1b\\ b");
        let link = term.link_at(4, 0).expect("the hyperlink");
        assert_eq!(link.target, "https://x.y/z");
        assert_eq!((link.start.col, link.end.col), (2, 10));
        assert!(term.link_at(11, 0).is_none());
        // A reset clears the screen, and the link with it.
        term.advance(b"\x1bc");
        assert!(term.link_at(4, 0).is_none(), "the screen was cleared");
    }
}
