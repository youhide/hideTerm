//! Snapshots of the screen after typical program output. Each snapshot shows
//! the text, the cursor and every styled run, so a change in how sequences
//! are handled shows up as a readable diff. Review changes with
//! `cargo insta review`.

use std::fmt::Write;

use hideterm_core::{Cell, Color, Flags, Style, Terminal, Width};

/// The screen as text: each line between bars, then the styled runs.
fn dump(term: &Terminal) -> String {
    let mut out = String::new();
    let cursor = term.cursor();
    writeln!(
        out,
        "cursor: {},{} {}{:?}",
        cursor.x,
        cursor.y,
        if term.cursor_visible() { "" } else { "hidden " },
        term.cursor_shape()
    )
    .unwrap();
    if term.is_alternate_screen() {
        writeln!(out, "alternate screen").unwrap();
    }
    if !term.title().is_empty() {
        writeln!(out, "title: {}", term.title()).unwrap();
    }
    for y in 0..term.rows() {
        let row = term.visible_row(y);
        let mut text = String::new();
        for cell in row.cells() {
            cell.push_text(&mut text);
        }
        let wrap = if row.is_wrapped() { "↩" } else { "" };
        writeln!(out, "│{text}│{wrap}").unwrap();
    }
    for y in 0..term.rows() {
        for (start, end, style) in runs(term.visible_row(y).cells()) {
            writeln!(out, "{y}:{start}..{end} {}", describe(&style)).unwrap();
        }
    }
    out
}

/// Runs of cells sharing a style other than the default.
fn runs(cells: &[Cell]) -> Vec<(usize, usize, Style)> {
    let mut runs: Vec<(usize, usize, Style)> = Vec::new();
    for (x, cell) in cells.iter().enumerate() {
        if cell.width == Width::Spacer {
            continue;
        }
        if cell.style == Style::default() {
            continue;
        }
        match runs.last_mut() {
            Some((_, end, style)) if *end == x && *style == cell.style => {
                *end = x + if cell.width == Width::Wide { 2 } else { 1 };
            }
            _ => runs.push((
                x,
                x + if cell.width == Width::Wide { 2 } else { 1 },
                cell.style,
            )),
        }
    }
    runs
}

fn describe(style: &Style) -> String {
    let color = |c: Color| match c {
        Color::Default => None,
        Color::Indexed(i) => Some(format!("{i}")),
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    };
    let mut parts = Vec::new();
    if let Some(fg) = color(style.fg) {
        parts.push(format!("fg={fg}"));
    }
    if let Some(bg) = color(style.bg) {
        parts.push(format!("bg={bg}"));
    }
    if let Some(ul) = color(style.underline_color) {
        parts.push(format!("ul={ul}"));
    }
    if !style.flags.is_empty() {
        parts.push(format!("{:?}", style.flags).to_lowercase());
    }
    parts.join(" ")
}

fn run(cols: usize, rows: usize, input: &str) -> Terminal {
    let mut term = Terminal::new(cols, rows);
    term.advance(input.as_bytes());
    term
}

#[test]
fn colored_prompt_and_ls() {
    let term = run(
        40,
        6,
        concat!(
            "\x1b]0;~/src\x07",
            "\x1b[1;32muser@host\x1b[0m:\x1b[1;34m~/src\x1b[0m$ ls --color\r\n",
            "\x1b[0m\x1b[01;34mcrates\x1b[0m  \x1b[01;32mbuild.sh\x1b[0m  Cargo.toml  \x1b[01;36mlink\x1b[0m\r\n",
            "\x1b[1;32muser@host\x1b[0m:\x1b[1;34m~/src\x1b[0m$ ",
        ),
    );
    insta::assert_snapshot!(dump(&term));
}

#[test]
fn progress_bar_redrawn_in_place() {
    let mut input = String::from("Downloading\r\n");
    for percent in [0, 25, 50, 75, 100] {
        let filled = percent / 10;
        input.push_str(&format!(
            "\r\x1b[K[{}{}] {percent:>3}%",
            "#".repeat(filled),
            " ".repeat(10 - filled)
        ));
    }
    input.push_str("\r\nDone\r\n");
    let term = run(30, 4, &input);
    insta::assert_snapshot!(dump(&term));
}

/// What a full-screen program such as `htop` or `tmux` draws: the
/// alternate screen, absolute positioning, a scroll region, line drawing
/// and a reverse-video status bar.
#[test]
fn full_screen_program() {
    let term = run(
        30,
        8,
        concat!(
            "\x1b[?1049h\x1b[?25l\x1b[H\x1b[2J",
            "\x1b(0lqqqqqqqqqqqqqqqqqqqqqqqqqqqqk\x1b(B",
            "\x1b[2;1H\x1b(0x\x1b(B \x1b[1mCPU\x1b[0m [\x1b[32m|||||\x1b[31m||\x1b[0m       ] 42%   \x1b(0x\x1b(B",
            "\x1b[3;1H\x1b(0mqqqqqqqqqqqqqqqqqqqqqqqqqqqqj\x1b(B",
            "\x1b[4;7r\x1b[4;1H",
            "line 1\r\nline 2\r\nline 3\r\nline 4\r\nline 5\r\nline 6",
            "\x1b[r\x1b[8;1H\x1b[7m F1 Help  F10 Quit            \x1b[0m",
        ),
    );
    insta::assert_snapshot!(dump(&term));
}

/// What an editor does: inserting and deleting lines and characters.
#[test]
fn editor_line_editing() {
    let term = run(
        20,
        6,
        concat!(
            "\x1b[?1049h\x1b[H",
            "fn main() {\r\n    old();\r\n}\r\n~\r\n~\r\n\x1b[7m main.rs [+]       \x1b[0m",
            // Open a line below line 2 and type into it, inside a scroll
            // region that spares the status line.
            "\x1b[1;5r\x1b[3;1H\x1b[L    new();\x1b[r",
            // Delete two characters: "old();" becomes "d();".
            "\x1b[2;5H\x1b[2P",
            // Insert "s" at the start of "new".
            "\x1b[3;5H\x1b[@s",
            "\x1b[6 q",
        ),
    );
    insta::assert_snapshot!(dump(&term));
}

#[test]
fn wide_characters_and_combining_marks() {
    let term = run(
        12,
        6,
        concat!(
            "日本語のテキスト\r\n",
            "e\u{301}te\u{301} cafe\u{301}\r\n",
            "👍🏽 👩\u{200D}💻 🇧🇷 ok\r\n",
            "\x1b[4:3;58:2::255:0:0mcurly\x1b[0m",
        ),
    );
    insta::assert_snapshot!(dump(&term));
}

#[test]
fn truecolor_and_256_colors() {
    let term = run(
        20,
        3,
        concat!(
            "\x1b[38;2;255;128;0mtrue\x1b[0m \x1b[48;5;236m256bg\x1b[0m ",
            "\x1b[38:5:196mcolon\x1b[0m\r\n",
            "\x1b[1;2;3;4;9mall\x1b[22;23;24;29m none\x1b[0m",
        ),
    );
    insta::assert_snapshot!(dump(&term));
}

#[test]
fn flags_are_listed_lowercase() {
    // Guard for `describe`: flags print in a stable, readable form.
    let style = Style {
        flags: Flags::BOLD | Flags::ITALIC,
        ..Style::default()
    };
    assert_eq!(describe(&style), "flags(bold | italic)");
}
