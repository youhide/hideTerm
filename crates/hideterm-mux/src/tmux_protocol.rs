//! tmux's control mode protocol (`tmux -CC`): the lines tmux writes, and
//! its window layouts.
//!
//! See tmux(1), "CONTROL MODE".

use crate::layout::Axis;

/// One line tmux wrote, understood.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Notification {
    /// A command's reply starts (`%begin`); `ours` if this client sent it.
    Begin {
        ours: bool,
    },
    /// It ends, well (`%end`) or not (`%error`).
    End {
        error: bool,
    },
    /// A pane's program wrote this.
    Output {
        pane: u32,
        data: Vec<u8>,
    },
    WindowAdd {
        window: u32,
    },
    WindowClose {
        window: u32,
    },
    WindowRenamed {
        window: u32,
        name: String,
    },
    LayoutChange {
        window: u32,
        layout: String,
    },
    /// The pane with focus in a window changed.
    WindowPaneChanged {
        window: u32,
        pane: u32,
    },
    /// The session's current window changed.
    SessionWindowChanged {
        window: u32,
    },
    SessionChanged,
    /// Control mode is ending.
    Exit {
        reason: Option<String>,
    },
    /// Anything else tmux says; also the lines of a command's reply.
    Other(String),
}

/// Reads one line (without its line ending).
pub(crate) fn parse_line(line: &[u8]) -> Notification {
    if let Some(rest) = line.strip_prefix(b"%output ") {
        let (pane, data) = split_word(rest);
        if let Some(pane) = id(pane, b'%') {
            return Notification::Output {
                pane,
                data: unescape(data),
            };
        }
    }
    let text = String::from_utf8_lossy(line);
    let mut words = text.splitn(2, ' ');
    let command = words.next().unwrap_or_default();
    let rest = words.next().unwrap_or_default();
    let first = |prefix| id(split_word(rest.as_bytes()).0, prefix);
    let after_first = || split_word(rest.as_bytes()).1;
    match command {
        "%begin" => Notification::Begin {
            ours: rest.split(' ').nth(2) == Some("1"),
        },
        "%end" => Notification::End { error: false },
        "%error" => Notification::End { error: true },
        "%window-add" => match first(b'@') {
            Some(window) => Notification::WindowAdd { window },
            None => Notification::Other(text.into_owned()),
        },
        "%window-close" | "%unlinked-window-close" => match first(b'@') {
            Some(window) => Notification::WindowClose { window },
            None => Notification::Other(text.into_owned()),
        },
        "%window-renamed" => match first(b'@') {
            Some(window) => Notification::WindowRenamed {
                window,
                name: String::from_utf8_lossy(after_first()).into_owned(),
            },
            None => Notification::Other(text.into_owned()),
        },
        "%layout-change" => match first(b'@') {
            Some(window) => Notification::LayoutChange {
                window,
                layout: String::from_utf8_lossy(split_word(after_first()).0).into_owned(),
            },
            None => Notification::Other(text.into_owned()),
        },
        "%window-pane-changed" => {
            let pane = id(split_word(after_first()).0, b'%');
            match (first(b'@'), pane) {
                (Some(window), Some(pane)) => Notification::WindowPaneChanged { window, pane },
                _ => Notification::Other(text.into_owned()),
            }
        }
        "%session-window-changed" => match id(split_word(after_first()).0, b'@') {
            Some(window) => Notification::SessionWindowChanged { window },
            None => Notification::Other(text.into_owned()),
        },
        "%session-changed" => Notification::SessionChanged,
        "%exit" => Notification::Exit {
            reason: (!rest.is_empty()).then(|| rest.to_owned()),
        },
        _ => Notification::Other(text.into_owned()),
    }
}

/// `@12` → 12, for `prefix` `@`.
fn id(word: &[u8], prefix: u8) -> Option<u32> {
    std::str::from_utf8(word.strip_prefix(&[prefix])?)
        .ok()?
        .parse()
        .ok()
}

/// The first word and the rest, after one space.
fn split_word(text: &[u8]) -> (&[u8], &[u8]) {
    match text.iter().position(|&b| b == b' ') {
        Some(i) => (&text[..i], &text[i + 1..]),
        None => (text, &[]),
    }
}

/// `%output` data: control characters and backslashes come as `\ooo`.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\\'
            && let Some(digits) = data.get(i + 1..i + 4)
            && digits.iter().all(|d| (b'0'..=b'7').contains(d))
        {
            let value = digits
                .iter()
                .fold(0u32, |value, d| value * 8 + u32::from(d - b'0'));
            out.push(value as u8);
            i += 4;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

/// A tmux window layout: cells, and a pane or how it splits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TmuxLayout {
    pub width: u16,
    pub height: u16,
    pub kind: TmuxLayoutKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TmuxLayoutKind {
    Pane(u32),
    /// Side by side (`{}`, [`Axis::Horizontal`]) or stacked (`[]`).
    Split(Axis, Vec<TmuxLayout>),
}

impl TmuxLayout {
    /// Parses a layout as tmux writes it: `b25d,80x24,0,0,0`, or with
    /// splits, `6b8b,100x30,0,0{50x30,0,0,0,49x30,51,0,1}`.
    pub fn parse(text: &str) -> Option<Self> {
        // Skip the checksum.
        let (_, body) = text.split_once(',')?;
        let mut parser = LayoutParser {
            text: body.as_bytes(),
            at: 0,
            depth: 0,
        };
        let layout = parser.cell()?;
        (parser.at == parser.text.len()).then_some(layout)
    }

    /// The panes, in reading order.
    pub fn panes(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<u32>) {
        match &self.kind {
            TmuxLayoutKind::Pane(id) => out.push(*id),
            TmuxLayoutKind::Split(_, children) => {
                for child in children {
                    child.collect(out);
                }
            }
        }
    }

    /// Each pane's size in cells.
    pub fn pane_sizes(&self) -> Vec<(u32, u16, u16)> {
        let mut out = Vec::new();
        self.sizes(&mut out);
        out
    }

    fn sizes(&self, out: &mut Vec<(u32, u16, u16)>) {
        match &self.kind {
            TmuxLayoutKind::Pane(id) => out.push((*id, self.width, self.height)),
            TmuxLayoutKind::Split(_, children) => {
                for child in children {
                    child.sizes(out);
                }
            }
        }
    }
}

struct LayoutParser<'a> {
    text: &'a [u8],
    at: usize,
    /// How many splits the cell being read is in.
    depth: usize,
}

/// The most splits inside one another read: far more than fit a screen, and
/// few enough that a made-up layout cannot use up the stack.
const MAX_DEPTH: usize = 64;

impl LayoutParser<'_> {
    fn cell(&mut self) -> Option<TmuxLayout> {
        let width = self.number()?;
        self.expect(b'x')?;
        let height = self.number()?;
        self.expect(b',')?;
        self.number()?;
        self.expect(b',')?;
        self.number()?;
        let kind = match self.text.get(self.at) {
            Some(b',') => {
                self.at += 1;
                TmuxLayoutKind::Pane(self.number()?)
            }
            Some(&open @ (b'{' | b'[')) => {
                self.at += 1;
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return None;
                }
                let (axis, close) = if open == b'{' {
                    (Axis::Horizontal, b'}')
                } else {
                    (Axis::Vertical, b']')
                };
                let mut children = vec![self.cell()?];
                loop {
                    match self.text.get(self.at) {
                        Some(b',') => {
                            self.at += 1;
                            children.push(self.cell()?);
                        }
                        Some(&b) if b == close => {
                            self.at += 1;
                            break;
                        }
                        _ => return None,
                    }
                }
                self.depth -= 1;
                TmuxLayoutKind::Split(axis, children)
            }
            _ => return None,
        };
        Some(TmuxLayout {
            width: width.try_into().ok()?,
            height: height.try_into().ok()?,
            kind,
        })
    }

    fn number(&mut self) -> Option<u32> {
        let start = self.at;
        while self.text.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()?
            .parse()
            .ok()
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        (self.text.get(self.at) == Some(&byte)).then(|| self.at += 1)
    }
}

/// Text sent to a pane, as a `send-keys` command. Hex, so nothing in it is
/// read by tmux's command parser.
pub(crate) fn send_keys(pane: u32, bytes: &[u8]) -> String {
    let mut command = format!("send-keys -t %{pane} -H");
    for byte in bytes {
        command.push_str(&format!(" {byte:02x}"));
    }
    command.push('\n');
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_notifications() {
        assert_eq!(
            parse_line(br"%output %3 a\033[1m\134b\015"),
            Notification::Output {
                pane: 3,
                data: b"a\x1b[1m\\b\r".to_vec()
            }
        );
        assert_eq!(
            parse_line(b"%layout-change @0 a87d,100x30,0,0,0 a87d,100x30,0,0,0 *"),
            Notification::LayoutChange {
                window: 0,
                layout: "a87d,100x30,0,0,0".into()
            }
        );
        assert_eq!(
            parse_line(b"%window-renamed @2 my editor"),
            Notification::WindowRenamed {
                window: 2,
                name: "my editor".into()
            }
        );
        assert_eq!(
            parse_line(b"%begin 1797793358 271 1"),
            Notification::Begin { ours: true }
        );
        assert_eq!(parse_line(b"%exit"), Notification::Exit { reason: None });
        assert_eq!(
            parse_line(b"%window-pane-changed @0 %1"),
            Notification::WindowPaneChanged { window: 0, pane: 1 }
        );
        assert_eq!(
            parse_line(b"@0 b25d,80x24,0,0,0 zsh"),
            Notification::Other("@0 b25d,80x24,0,0,0 zsh".into())
        );
    }

    #[test]
    fn parses_layouts() {
        assert_eq!(
            TmuxLayout::parse("b25d,80x24,0,0,0"),
            Some(TmuxLayout {
                width: 80,
                height: 24,
                kind: TmuxLayoutKind::Pane(0)
            })
        );
        let layout = TmuxLayout::parse(
            "fd36,100x30,0,0{50x30,0,0,0,49x30,51,0[49x15,51,0,1,49x14,51,16,2]}",
        )
        .unwrap();
        assert_eq!(layout.panes(), [0, 1, 2]);
        assert_eq!(layout.pane_sizes(), [(0, 50, 30), (1, 49, 15), (2, 49, 14)]);
        let TmuxLayoutKind::Split(Axis::Horizontal, children) = &layout.kind else {
            panic!("side by side");
        };
        assert!(matches!(
            children[1].kind,
            TmuxLayoutKind::Split(Axis::Vertical, _)
        ));
        assert_eq!(TmuxLayout::parse("x,80x24"), None);
        let endless = format!("x,{}", "1x1,0,0{".repeat(1_000_000));
        assert_eq!(TmuxLayout::parse(&endless), None);
    }

    #[test]
    fn keys_go_as_hex() {
        assert_eq!(send_keys(1, b"a;\n"), "send-keys -t %1 -H 61 3b 0a\n");
    }
}
