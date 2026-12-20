use bitflags::bitflags;

bitflags! {
    /// Terminal modes programs turn on and off (SM/RM, DECSET/DECRST).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Modes: u32 {
        /// DECCKM: cursor keys send `ESC O x` instead of `ESC [ x`.
        const APP_CURSOR = 1 << 0;
        /// DECOM: cursor positions are relative to the scroll region.
        const ORIGIN = 1 << 1;
        /// DECAWM: printing past the last column wraps to the next line.
        const AUTOWRAP = 1 << 2;
        /// DECTCEM: the cursor is shown.
        const CURSOR_VISIBLE = 1 << 3;
        /// IRM: printing inserts instead of overwriting.
        const INSERT = 1 << 4;
        /// LNM: line feed also returns to the first column.
        const LINE_FEED_NEW_LINE = 1 << 5;
        /// DECKPAM: the keypad sends application sequences.
        const APP_KEYPAD = 1 << 6;
        /// Pasted text is wrapped in `ESC [ 200 ~` … `ESC [ 201 ~`.
        const BRACKETED_PASTE = 1 << 7;
        /// The program wants `ESC [ I` / `ESC [ O` when focus changes.
        const FOCUS_EVENTS = 1 << 8;
        /// The program is drawing a frame: hold off redrawing until it ends.
        const SYNC_OUTPUT = 1 << 9;
        /// On the alternate screen, the mouse wheel sends arrow keys.
        const ALTERNATE_SCROLL = 1 << 10;
        /// The cursor blinks.
        const CURSOR_BLINK = 1 << 11;
        /// DECSCNM: the whole screen in reverse video (dark text on a light
        /// background, with the default colors).
        const REVERSE_VIDEO = 1 << 12;
    }
}

impl Default for Modes {
    fn default() -> Self {
        Self::AUTOWRAP | Self::CURSOR_VISIBLE | Self::ALTERNATE_SCROLL
    }
}

/// Which mouse events the program wants reported.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MouseMode {
    #[default]
    None,
    /// 1000: button presses and releases.
    Click,
    /// 1002: also movement while a button is held.
    Drag,
    /// 1003: all movement.
    Motion,
}

/// How mouse events are encoded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MouseEncoding {
    /// `ESC [ M b x y`, limited to 223 columns.
    #[default]
    Default,
    /// 1006: `ESC [ < b ; x ; y M/m`.
    Sgr,
}

/// The cursor's shape, as set with DECSCUSR.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// A character set that can be designated as G0–G3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) enum Charset {
    #[default]
    Ascii,
    /// DEC Special Graphics: box-drawing characters, used by `tmux`, `htop`,
    /// `dialog`...
    DecLineDrawing,
}

impl Charset {
    pub(crate) fn map(self, c: char) -> char {
        match self {
            Self::Ascii => c,
            Self::DecLineDrawing => match c {
                '`' => '◆',
                'a' => '▒',
                'b' => '␉',
                'c' => '␌',
                'd' => '␍',
                'e' => '␊',
                'f' => '°',
                'g' => '±',
                'h' => '␤',
                'i' => '␋',
                'j' => '┘',
                'k' => '┐',
                'l' => '┌',
                'm' => '└',
                'n' => '┼',
                'o' => '⎺',
                'p' => '⎻',
                'q' => '─',
                'r' => '⎼',
                's' => '⎽',
                't' => '├',
                'u' => '┤',
                'v' => '┴',
                'w' => '┬',
                'x' => '│',
                'y' => '≤',
                'z' => '≥',
                '{' => 'π',
                '|' => '≠',
                '}' => '£',
                '~' => '·',
                _ => c,
            },
        }
    }
}

bitflags! {
    /// How a program asked for keys to be reported, with the kitty
    /// keyboard protocol. Empty means the legacy encoding.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct KeyboardFlags: u8 {
        /// Keys that legacy encodings make ambiguous (Esc, Alt and Ctrl
        /// combinations) as escape codes.
        const DISAMBIGUATE = 1;
        /// Report repeats and releases as well as presses.
        const EVENT_TYPES = 1 << 1;
        /// Report the shifted key alongside the key.
        const ALTERNATE_KEYS = 1 << 2;
        /// Every key as an escape code, text included.
        const ALL_KEYS = 1 << 3;
        /// The text a key types, alongside its escape code.
        const ASSOCIATED_TEXT = 1 << 4;
    }
}
