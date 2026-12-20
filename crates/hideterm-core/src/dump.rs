//! Writing a terminal's state back out as the bytes that make it, so that
//! another terminal (in another process) can show the same thing: what
//! persistent sessions send a window that reconnects to a shell.

use std::fmt::Write;

use crate::cell::{Cell, Color, Flags, Style, Width};
use crate::grid::{CommandInfo, CommandState, Mark, Row};
use crate::modes::{CursorShape, Modes, MouseEncoding, MouseMode};
use crate::state::State;

impl State {
    /// Escape sequences and text that, fed to a fresh terminal of the same
    /// size, rebuild this one: the scrollback, both screens, the cursor, the
    /// modes programs set, the title, the directory and shell integration's
    /// marks. Images and the character sets in use are left out.
    pub(crate) fn dump(&self) -> Vec<u8> {
        let mut out = Dumper::new(&self.links);

        // The primary screen, with the scrollback above it: printed line
        // after line, so that what does not fit scrolls into the scrollback.
        let primary = &self.primary;
        let scrollback = (0..primary.scrollback_len())
            .rev()
            .map(|i| primary.scrollback_row(i));
        let rows: Vec<&Row> = scrollback
            .chain((0..primary.rows()).map(|y| primary.row(y)))
            .collect();
        let mut marks = Marks::default();
        for (i, row) in rows.iter().enumerate() {
            marks.row_starts(&mut out, row);
            out.row(row);
            if let Some(next) = rows.get(i + 1)
                && !(row.is_wrapped() && out.has_content(next))
            {
                out.newline();
            }
        }
        marks.finish(&mut out);

        let cols = primary.cols();
        let primary_flags = self.keyboard_flags[0].last().copied().unwrap_or(0);
        if primary_flags != 0 {
            let _ = write!(out.text, "\x1b[={primary_flags};1u");
        }

        if self.alt_active {
            // Where the primary screen's cursor goes back to when the program
            // leaves the alternate one.
            let saved = &self.saved_primary;
            out.set_style(saved.pen);
            out.move_to(saved.cursor.x, saved.cursor.y);
            out.text.push_str("\x1b[?1049h");
            let alternate = &self.alternate;
            for y in 0..alternate.rows() {
                out.move_to(0, y);
                out.row(alternate.row(y));
            }
            let flags = self.keyboard_flags[1].last().copied().unwrap_or(0);
            if flags != 0 {
                let _ = write!(out.text, "\x1b[={flags};1u");
            }
        }
        out.set_style(Style::default());
        out.set_link(0);

        let rows = if self.alt_active {
            self.alternate.rows()
        } else {
            primary.rows()
        };
        if (self.scroll_top, self.scroll_bottom) != (0, rows) {
            let _ = write!(
                out.text,
                "\x1b[{};{}r",
                self.scroll_top + 1,
                self.scroll_bottom
            );
        }

        self.dump_modes(&mut out);

        if !self.title.is_empty() {
            let _ = write!(out.text, "\x1b]2;{}\x07", self.title);
        }
        if let Some(dir) = &self.working_directory {
            let _ = write!(out.text, "\x1b]7;file://{}\x07", file_url_path(dir));
        }

        // The cursor last, as everything above moved it.
        let cursor = self.cursor;
        let origin = self.modes.contains(Modes::ORIGIN);
        if origin {
            out.text.push_str("\x1b[?6h");
        }
        let y = if origin {
            cursor.y.saturating_sub(self.scroll_top)
        } else {
            cursor.y
        };
        if self.wrap_pending && cursor.x + 1 == cols {
            // Printing the last column again leaves the cursor waiting to
            // wrap, as it was.
            let grid = if self.alt_active {
                &self.alternate
            } else {
                primary
            };
            let cell = &grid.row(cursor.y).cells()[cursor.x];
            if cell.width == Width::Single {
                out.move_to(cursor.x, y);
                out.cell(cell);
            } else {
                out.move_to(cursor.x, y);
            }
        } else {
            out.move_to(cursor.x, y);
        }
        out.set_link(0);
        out.set_style(self.pen);

        // Modes that change how text prints go after the text.
        if !self.modes.contains(Modes::AUTOWRAP) {
            out.text.push_str("\x1b[?7l");
        }
        if self.modes.contains(Modes::INSERT) {
            out.text.push_str("\x1b[4h");
        }
        if self.modes.contains(Modes::LINE_FEED_NEW_LINE) {
            out.text.push_str("\x1b[20h");
        }
        out.text.into_bytes()
    }

    fn dump_modes(&self, out: &mut Dumper) {
        let modes = self.modes;
        let set = |out: &mut Dumper, mode: Modes, code: &str| {
            if modes.contains(mode) {
                let _ = write!(out.text, "\x1b[?{code}h");
            }
        };
        set(out, Modes::APP_CURSOR, "1");
        set(out, Modes::REVERSE_VIDEO, "5");
        set(out, Modes::BRACKETED_PASTE, "2004");
        set(out, Modes::FOCUS_EVENTS, "1004");
        if !modes.contains(Modes::CURSOR_VISIBLE) {
            out.text.push_str("\x1b[?25l");
        }
        if !modes.contains(Modes::ALTERNATE_SCROLL) {
            out.text.push_str("\x1b[?1007l");
        }
        if modes.contains(Modes::APP_KEYPAD) {
            out.text.push_str("\x1b=");
        }
        match self.mouse_mode {
            MouseMode::None => {}
            MouseMode::Click => out.text.push_str("\x1b[?1000h"),
            MouseMode::Drag => out.text.push_str("\x1b[?1002h"),
            MouseMode::Motion => out.text.push_str("\x1b[?1003h"),
        }
        if self.mouse_encoding == MouseEncoding::Sgr {
            out.text.push_str("\x1b[?1006h");
        }
        let blinks = modes.contains(Modes::CURSOR_BLINK);
        if (self.cursor_shape, blinks) != self.default_cursor {
            let code = match self.cursor_shape {
                CursorShape::Block => 1,
                CursorShape::Underline => 3,
                CursorShape::Bar => 5,
            } + u8::from(!blinks);
            let _ = write!(out.text, "\x1b[{code} q");
        }
    }
}

/// Builds the dump, sending style and link changes only when they change.
struct Dumper<'a> {
    text: String,
    style: Style,
    link: u32,
    links: &'a [String],
}

impl<'a> Dumper<'a> {
    fn new(links: &'a [String]) -> Self {
        Self {
            text: String::new(),
            style: Style::default(),
            link: 0,
            links,
        }
    }

    /// The cells of `row` up to its last one that is not blank, or all of
    /// them if the row wraps (so that printing them wraps too).
    fn printed<'r>(&self, row: &'r Row) -> &'r [Cell] {
        let cells = row.cells();
        if row.is_wrapped() {
            return cells;
        }
        let end = cells
            .iter()
            .rposition(|cell| !cell.is_blank())
            .map_or(0, |i| i + 1);
        &cells[..end]
    }

    fn has_content(&self, row: &Row) -> bool {
        !self.printed(row).is_empty()
    }

    fn row(&mut self, row: &Row) {
        for cell in self.printed(row) {
            self.cell(cell);
        }
    }

    fn cell(&mut self, cell: &Cell) {
        if cell.width == Width::Spacer {
            return;
        }
        self.set_link(cell.link);
        self.set_style(cell.style);
        cell.push_text(&mut self.text);
    }

    fn newline(&mut self) {
        // New lines take the current background: start them plain.
        self.set_style(Style::default());
        self.set_link(0);
        self.text.push_str("\r\n");
    }

    fn move_to(&mut self, x: usize, y: usize) {
        let _ = write!(self.text, "\x1b[{};{}H", y + 1, x + 1);
    }

    fn set_link(&mut self, link: u32) {
        if link == self.link {
            return;
        }
        self.link = link;
        let url = link
            .checked_sub(1)
            .and_then(|i| self.links.get(i as usize))
            .map_or("", String::as_str);
        let _ = write!(self.text, "\x1b]8;;{url}\x1b\\");
    }

    fn set_style(&mut self, style: Style) {
        if style == self.style {
            return;
        }
        self.style = style;
        self.text.push_str("\x1b[0");
        let flags = style.flags;
        for (flag, code) in [
            (Flags::BOLD, "1"),
            (Flags::DIM, "2"),
            (Flags::ITALIC, "3"),
            (Flags::UNDERLINE, "4"),
            (Flags::DOUBLE_UNDERLINE, "4:2"),
            (Flags::CURLY_UNDERLINE, "4:3"),
            (Flags::DOTTED_UNDERLINE, "4:4"),
            (Flags::DASHED_UNDERLINE, "4:5"),
            (Flags::BLINK, "5"),
            (Flags::INVERSE, "7"),
            (Flags::HIDDEN, "8"),
            (Flags::STRIKETHROUGH, "9"),
        ] {
            if flags.contains(flag) {
                self.text.push(';');
                self.text.push_str(code);
            }
        }
        color(&mut self.text, style.fg, 30, 90, 38);
        color(&mut self.text, style.bg, 40, 100, 48);
        color(&mut self.text, style.underline_color, 0, 0, 58);
        self.text.push('m');
    }
}

/// `;<sgr>` for `color`: `base + n` for the first 8, `bright + n` for the
/// next 8 (when the code has such forms), else `extended;5;n` or
/// `extended;2;r;g;b`.
fn color(text: &mut String, color: Color, base: u8, bright: u8, extended: u8) {
    let _ = match color {
        Color::Default => Ok(()),
        Color::Indexed(n) if n < 8 && base != 0 => write!(text, ";{}", base + n),
        Color::Indexed(n) if n < 16 && bright != 0 => write!(text, ";{}", bright + n - 8),
        Color::Indexed(n) => write!(text, ";{extended};5;{n}"),
        Color::Rgb(r, g, b) => write!(text, ";{extended};2;{r};{g};{b}"),
    };
}

/// Shell integration's marks (OSC 133), sent again as each line starts.
#[derive(Default)]
struct Marks {
    /// The last prompt, until the next one: how its command went, what it
    /// was, and whether its output was marked yet.
    open: Option<(CommandState, Option<CommandInfo>, bool)>,
}

impl Marks {
    fn row_starts(&mut self, out: &mut Dumper, row: &Row) {
        match row.mark() {
            Some(Mark::Prompt(state)) => {
                self.close(out);
                out.text.push_str("\x1b]133;A\x07");
                self.open = Some((state, row.command().cloned(), false));
            }
            Some(Mark::Output) => {
                if let Some((state, command, started)) = &mut self.open
                    && *state != CommandState::Waiting
                    && !*started
                {
                    start(out, command.as_ref());
                    *started = true;
                }
            }
            None => {}
        }
    }

    /// Ends the last prompt's command, if it ran.
    fn close(&mut self, out: &mut Dumper) {
        let Some((state, command, started)) = self.open.take() else {
            return;
        };
        if state == CommandState::Waiting {
            return;
        }
        if !started {
            start(out, command.as_ref());
        }
        let status = match state {
            CommandState::Succeeded => 0,
            CommandState::Failed(status) => status,
            CommandState::Waiting | CommandState::Running => return,
        };
        let _ = write!(out.text, "\x1b]133;D;{status}");
        if let Some(duration) = command.and_then(|command| command.duration) {
            let _ = write!(out.text, ";hideterm_duration_ms={}", duration.as_millis());
        }
        out.text.push('\x07');
    }

    fn finish(mut self, out: &mut Dumper) {
        self.close(out);
    }
}

/// OSC 133 C, with the command line when it is known.
fn start(out: &mut Dumper, command: Option<&CommandInfo>) {
    out.text.push_str("\x1b]133;C");
    if let Some(text) = command.and_then(|command| command.text.as_deref()) {
        out.text.push_str(";cmdline_url=");
        percent_encode(&mut out.text, text, |_| false);
    }
    out.text.push('\x07');
}

/// `dir` as the path of a `file://` URL.
fn file_url_path(dir: &str) -> String {
    let mut path = String::new();
    // `C:/Users/me` on Windows is `/C:/Users/me`.
    if !dir.starts_with('/') {
        path.push('/');
    }
    percent_encode(&mut path, &dir.replace('\\', "/"), |b| {
        b == b'/' || b == b':'
    });
    path
}

/// Appends `text` with every byte but unreserved ones (and those `keep`
/// allows) written as `%XX`.
fn percent_encode(out: &mut String, text: &str, keep: impl Fn(u8) -> bool) {
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || keep(byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{CommandState, Modes, MouseMode, Terminal};

    /// Every line, scrollback first, as text with each cell's style and link.
    fn lines(terminal: &Terminal) -> Vec<String> {
        let grid = terminal.grid();
        (grid.first_line()..=grid.last_line())
            .filter_map(|line| grid.line(line))
            .map(|row| {
                let mut out = String::new();
                for cell in row.cells() {
                    let link = cell
                        .link
                        .checked_sub(1)
                        .map(|i| terminal.state.links[i as usize].clone());
                    out.push_str(&format!(
                        "{:?}{:?}{:?}{:?}|",
                        cell.c, cell.style, cell.width, link
                    ));
                }
                out.push_str(&format!("{}", row.is_wrapped()));
                out
            })
            .collect()
    }

    fn rebuilt(terminal: &Terminal) -> Terminal {
        let mut copy = Terminal::new(terminal.cols(), terminal.rows());
        copy.advance(&terminal.dump());
        copy.take_events();
        copy
    }

    fn assert_same(a: &Terminal, b: &Terminal) {
        assert_eq!(lines(a), lines(b));
        assert_eq!(a.cursor(), b.cursor());
        assert_eq!(a.modes(), b.modes());
        assert_eq!(a.mouse_mode(), b.mouse_mode());
        assert_eq!(a.mouse_encoding(), b.mouse_encoding());
        assert_eq!(a.cursor_shape(), b.cursor_shape());
        assert_eq!(a.keyboard_flags(), b.keyboard_flags());
        assert_eq!(a.title(), b.title());
        assert_eq!(a.working_directory(), b.working_directory());
        assert_eq!(a.is_alternate_screen(), b.is_alternate_screen());
        assert_eq!(a.prompts(), b.prompts());
        assert_eq!(a.state.pen, b.state.pen);
        assert_eq!(a.state.wrap_pending, b.state.wrap_pending);
        assert_eq!(
            (a.state.scroll_top, a.state.scroll_bottom),
            (b.state.scroll_top, b.state.scroll_bottom)
        );
    }

    #[test]
    fn text_styles_and_scrollback_come_back() {
        let mut t = Terminal::new(20, 4);
        for i in 0..12 {
            t.advance(
                format!("line {i} \x1b[1;31mred\x1b[0m \x1b[4:3;58;2;1;2;3mcurly\x1b[0m\r\n")
                    .as_bytes(),
            );
        }
        t.advance("\x1b[38;5;200;48;2;10;20;30mwide 世界 é\u{301} 👩‍💻\x1b[0m".as_bytes());
        t.advance(b"\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\ \x1b[44m  \x1b[K\x1b[0m");
        assert_same(&t, &rebuilt(&t));
    }

    #[test]
    fn wrapped_lines_stay_wrapped() {
        let mut t = Terminal::new(10, 3);
        t.advance(b"0123456789abcdefghij0123\r\nnext");
        assert!(t.grid().row(0).is_wrapped() || t.grid().scrollback_len() > 0);
        assert_same(&t, &rebuilt(&t));
        // A line that ends exactly at the edge, cursor waiting to wrap.
        let mut t = Terminal::new(10, 3);
        t.advance(b"0123456789");
        assert!(t.state.wrap_pending);
        assert_same(&t, &rebuilt(&t));
    }

    #[test]
    fn modes_cursor_title_and_directory_come_back() {
        let mut t = Terminal::new(30, 6);
        t.advance(b"hello\x1b[?1h\x1b=\x1b[?2004h\x1b[?1004h\x1b[?1002h\x1b[?1006h\x1b[5 q");
        t.advance(b"\x1b[?25l\x1b[2;5r\x1b]2;my title\x07\x1b]7;file://host/tmp/a%20dir\x07");
        t.advance(b"\x1b[>5u\x1b[3;7H\x1b[1;32m");
        assert_eq!(t.mouse_mode(), MouseMode::Drag);
        let copy = rebuilt(&t);
        assert_same(&t, &copy);
        assert_eq!(copy.working_directory(), Some("/tmp/a dir"));
        assert!(copy.modes().contains(Modes::BRACKETED_PASTE));
    }

    #[test]
    fn the_alternate_screen_and_the_saved_cursor_come_back() {
        let mut t = Terminal::new(20, 5);
        t.advance(b"$ vim\r\nshell text\x1b[2;4H\x1b[?1049h\x1b[H\x1b[7m~ vim ~\x1b[0m\x1b[5;1H-- INSERT --");
        let mut copy = rebuilt(&t);
        assert_same(&t, &copy);
        // Leaving vim shows the shell where it was.
        t.advance(b"\x1b[?1049l");
        copy.advance(b"\x1b[?1049l");
        assert_same(&t, &copy);
    }

    #[test]
    fn shell_integration_marks_come_back() {
        let mut t = Terminal::new(40, 10);
        t.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07true\r\n\x1b]133;C;cmdline_url=true\x07\x1b]133;D;0\x07");
        t.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07ls nope\r\n\x1b]133;C;cmdline_url=ls%20nope\x07ls: nope\r\n\x1b]133;D;2\x07");
        t.advance(b"\x1b]133;A\x07$ \x1b]133;B\x07sleep 9\r\n\x1b]133;C;cmdline_url=sleep%209\x07");
        let states: Vec<CommandState> = t.prompts().into_iter().map(|(_, state)| state).collect();
        assert_eq!(
            states,
            [
                CommandState::Succeeded,
                CommandState::Failed(2),
                CommandState::Running
            ]
        );
        let copy = rebuilt(&t);
        assert_same(&t, &copy);
        let line = copy.prompts()[1].0;
        let block = copy.command_block_at(line).unwrap();
        assert_eq!(block.command.unwrap().text.as_deref(), Some("ls nope"));
        assert_eq!(
            copy.block_output(&t.command_block_at(line).unwrap())
                .as_deref(),
            Some("ls: nope")
        );
    }
}
