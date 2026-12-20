//! Quick select: the things on screen worth copying with a keystroke, as
//! in kitty's hints and WezTerm's quick select. URLs, file paths, UUIDs, IP
//! addresses, hashes and long numbers.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::grid::Grid;
use crate::links::{self, Char, logical_line};
use crate::selection::Point;

/// What a [`Candidate`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    Url,
    Path,
    Uuid,
    Ip,
    Hash,
    Number,
}

/// Something on screen to pick: its text, and from `start` up to, not
/// including, `end`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub text: String,
    pub kind: CandidateKind,
    pub start: Point,
    pub end: Point,
}

impl Candidate {
    /// The columns of `line` it covers, if any.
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

static PATTERNS: LazyLock<[(CandidateKind, Regex); 4]> = LazyLock::new(|| {
    let regex = |pattern| Regex::new(pattern).expect("the quick select patterns are valid");
    [
        (
            CandidateKind::Uuid,
            regex(
                r"\b[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\b",
            ),
        ),
        (
            CandidateKind::Ip,
            regex(r"\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b"),
        ),
        (CandidateKind::Hash, regex(r"\b[0-9a-f]{7,64}\b")),
        (CandidateKind::Number, regex(r"\b\d{4,}\b")),
    ]
});

/// The candidates on lines `lines` of `grid`, top to bottom.
pub fn candidates(grid: &Grid, lines: Range<usize>) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut line = lines.start;
    while line < lines.end {
        let chars = logical_line(grid, line);
        let Some(last) = chars.last().map(|ch| ch.point.line) else {
            line += 1;
            continue;
        };
        for found in in_line(&chars) {
            if (lines.start..lines.end).contains(&found.start.line)
                || (lines.start..lines.end).contains(&found.end.line)
            {
                out.push(found);
            }
        }
        line = last.max(line) + 1;
    }
    out
}

/// The candidates in a logical line, without overlaps: the more specific
/// kinds win.
fn in_line(chars: &[Char]) -> Vec<Candidate> {
    let text: Vec<char> = chars.iter().map(|ch| ch.c).collect();
    let mut found: Vec<(Range<usize>, CandidateKind)> = links::urls(&text)
        .into_iter()
        .map(|range| (range, CandidateKind::Url))
        .collect();
    let taken = |found: &[(Range<usize>, CandidateKind)], range: &Range<usize>| {
        found
            .iter()
            .any(|(other, _)| other.start < range.end && range.start < other.end)
    };

    // Paths: words that look like one, with `:line:column` after.
    let mut start = 0;
    while start < text.len() {
        if links::ends_path(text[start]) {
            start += 1;
            continue;
        }
        let end = text[start..]
            .iter()
            .position(|&c| links::ends_path(c))
            .map_or(text.len(), |i| start + i);
        let word = &text[start..end];
        let length = links::trim_path_end(word);
        let path: String = word[..length].iter().collect();
        let path_part = path.split(':').next().unwrap_or_default();
        let drive = path.len() > 2 && path.as_bytes()[1] == b':';
        if (links::looks_like_path(path_part) || drive && links::looks_like_path(&path))
            && !path.contains("://")
        {
            let range = start..start + length;
            if !taken(&found, &range) {
                found.push((range, CandidateKind::Path));
            }
        }
        start = end;
    }

    // The rest by pattern, on the text as a string.
    let string: String = text.iter().collect();
    let char_index = |byte: usize| string[..byte].chars().count();
    for (kind, pattern) in PATTERNS.iter() {
        for m in pattern.find_iter(&string) {
            if *kind == CandidateKind::Hash
                && !(m.as_str().bytes().any(|b| b.is_ascii_digit())
                    && m.as_str().bytes().any(|b| b.is_ascii_alphabetic()))
            {
                continue;
            }
            let range = char_index(m.start())..char_index(m.end());
            if !taken(&found, &range) {
                found.push((range, *kind));
            }
        }
    }

    found.sort_by_key(|(range, _)| range.start);
    found
        .into_iter()
        .filter(|(range, _)| !range.is_empty())
        .map(|(range, kind)| {
            let first = &chars[range.start];
            let last = &chars[range.end - 1];
            Candidate {
                text: text[range.clone()].iter().collect(),
                kind,
                start: first.point,
                end: Point::new(last.point.line, last.point.col + last.width),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::Terminal;

    use super::*;

    fn picked(text: &str) -> Vec<(CandidateKind, String)> {
        let mut terminal = Terminal::new(60, 6);
        terminal.advance(text.replace('\n', "\r\n").as_bytes());
        terminal
            .quick_select_candidates()
            .into_iter()
            .map(|c| (c.kind, c.text))
            .collect()
    }

    #[test]
    fn finds_what_is_worth_copying() {
        use CandidateKind::*;
        assert_eq!(
            picked(
                "see https://example.com/a.\n\
                 3f2a9c1 fix src/main.rs:12:5 now\n\
                 ping 192.168.0.12:8080 took 12345 ms\n\
                 id 123e4567-e89b-12d3-a456-426614174000 ok"
            ),
            vec![
                (Url, "https://example.com/a".into()),
                (Hash, "3f2a9c1".into()),
                (Path, "src/main.rs:12:5".into()),
                (Ip, "192.168.0.12:8080".into()),
                (Number, "12345".into()),
                (Uuid, "123e4567-e89b-12d3-a456-426614174000".into()),
            ]
        );
    }

    #[test]
    fn plain_words_and_short_numbers_are_left_alone() {
        assert_eq!(picked("hello world 42 deadbeef done"), vec![]);
    }

    #[test]
    fn candidates_can_wrap() {
        let long = format!("x {}", "a1".repeat(30));
        let found = picked(&long);
        assert_eq!(found, vec![(CandidateKind::Hash, "a1".repeat(30))]);
    }
}
