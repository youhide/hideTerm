use bitflags::bitflags;

/// A color as programs ask for it. Turning it into pixels is the job of a
/// [`Palette`](crate::Palette), so themes can change what "red" means.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Color {
    /// The theme's default foreground or background.
    #[default]
    Default,
    /// One of the 256 palette colors: 0–15 are the ANSI colors.
    Indexed(u8),
    /// A 24-bit color.
    Rgb(u8, u8, u8),
}

bitflags! {
    /// Text attributes set with SGR.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct Flags: u16 {
        const BOLD = 1 << 0;
        const DIM = 1 << 1;
        const ITALIC = 1 << 2;
        const UNDERLINE = 1 << 3;
        const DOUBLE_UNDERLINE = 1 << 4;
        const CURLY_UNDERLINE = 1 << 5;
        const DOTTED_UNDERLINE = 1 << 6;
        const DASHED_UNDERLINE = 1 << 7;
        const BLINK = 1 << 8;
        const INVERSE = 1 << 9;
        const HIDDEN = 1 << 10;
        const STRIKETHROUGH = 1 << 11;

        const ALL_UNDERLINES = Self::UNDERLINE.bits()
            | Self::DOUBLE_UNDERLINE.bits()
            | Self::CURLY_UNDERLINE.bits()
            | Self::DOTTED_UNDERLINE.bits()
            | Self::DASHED_UNDERLINE.bits();
    }
}

/// How a cell looks: colors and attributes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    /// `Color::Default` means "same as the text".
    pub underline_color: Color,
    pub flags: Flags,
}

/// How many columns a cell's character takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Width {
    #[default]
    Single,
    /// The left half of a two-column character (CJK, most emoji).
    Wide,
    /// The right half of a two-column character. Holds no text of its own.
    Spacer,
}

/// One character position on the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub c: char,
    pub style: Style,
    pub width: Width,
    /// The hyperlink (OSC 8) the cell is part of: an id in the terminal's
    /// list of links, or 0 for none.
    pub(crate) link: u32,
    /// Zero-width characters drawn on top of `c`: combining accents, emoji
    /// modifiers, variation selectors. Rare, so kept out of line.
    zerowidth: Option<Box<[char]>>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            c: ' ',
            style: Style::default(),
            width: Width::Single,
            link: 0,
            zerowidth: None,
        }
    }
}

impl Cell {
    /// A cell as erasing leaves it: blank, with the given background. Like
    /// xterm, erased cells keep the current background color.
    pub fn blank(bg: Color) -> Self {
        Self {
            style: Style {
                bg,
                ..Style::default()
            },
            ..Self::default()
        }
    }

    pub fn new(c: char, style: Style, width: Width) -> Self {
        Self {
            c,
            style,
            width,
            link: 0,
            zerowidth: None,
        }
    }

    /// Whether the cell is part of a hyperlink a program made (OSC 8).
    pub fn has_link(&self) -> bool {
        self.link != 0
    }

    pub fn zerowidth(&self) -> &[char] {
        self.zerowidth.as_deref().unwrap_or_default()
    }

    pub fn push_zerowidth(&mut self, c: char) {
        let mut chars = self.zerowidth.take().map(Vec::from).unwrap_or_default();
        chars.push(c);
        self.zerowidth = Some(chars.into_boxed_slice());
    }

    /// Whether the cell is untouched: a space with no style.
    pub(crate) fn is_blank(&self) -> bool {
        self.c == ' '
            && self.width == Width::Single
            && self.style == Style::default()
            && self.link == 0
            && self.zerowidth.is_none()
    }

    /// The cell's text: its character and any zero-width ones on top.
    pub fn push_text(&self, text: &mut String) {
        if self.width != Width::Spacer {
            text.push(self.c);
            text.extend(self.zerowidth());
        }
    }
}
