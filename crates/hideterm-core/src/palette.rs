use crate::cell::Color;

/// A 24-bit color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_hex(hex: u32) -> Self {
        Self::new((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }

    /// The color `amount` of the way from this one to `other` (0 to 1).
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let channel =
            |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * amount).round() as u8;
        Self::new(
            channel(self.r, other.r),
            channel(self.g, other.g),
            channel(self.b, other.b),
        )
    }

    /// How bright the color looks, from 0 (black) to 1 (white).
    pub fn luminance(self) -> f32 {
        (0.2126 * f32::from(self.r) + 0.7152 * f32::from(self.g) + 0.0722 * f32::from(self.b))
            / 255.
    }

    /// The relative luminance the Web Content Accessibility Guidelines
    /// define, in linear light.
    fn relative_luminance(self) -> f32 {
        let linear = |channel: u8| {
            let c = f32::from(channel) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// How well this color stands out against `other`: from 1 (the same)
    /// to 21 (black on white).
    pub fn contrast(self, other: Self) -> f32 {
        let (a, b) = (self.relative_luminance(), other.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// This color, or the nearest one toward black or white, whichever
    /// side `background` is not on, that stands out against `background`
    /// by `ratio`: an icon or label in a theme's color stays visible on any
    /// theme. 3 is the guidelines' minimum for icons.
    pub fn readable_on(self, background: Self, ratio: f32) -> Self {
        if self.contrast(background) >= ratio {
            return self;
        }
        let white = Self::new(255, 255, 255);
        let black = Self::new(0, 0, 0);
        let toward = if white.contrast(background) >= black.contrast(background) {
            white
        } else {
            black
        };
        (1..=20)
            .map(|step| self.mix(toward, step as f32 / 20.))
            .find(|color| color.contrast(background) >= ratio)
            .unwrap_or(toward)
    }

    /// Black or white, whichever reads better on this color: text and
    /// icons on an accent.
    pub fn ink(self) -> Self {
        let white = Self::new(255, 255, 255);
        let black = Self::new(0, 0, 0);
        if white.contrast(self) >= black.contrast(self) {
            white
        } else {
            black
        }
    }
}

/// What each [`Color`] looks like. Programs can query and change it (OSC 4,
/// 10, 11, 12); themes set it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    /// The character under a block cursor; `None` uses the background.
    pub cursor_text: Option<Rgb>,
    /// Behind selected text.
    pub selection: Rgb,
    /// Selected text; `None` keeps each character's own color.
    pub selection_text: Option<Rgb>,
    /// 0–15: the ANSI colors; 16–231: a 6×6×6 color cube; 232–255: grays.
    pub colors: [Rgb; 256],
}

/// The ANSI colors of the default theme (Dracula).
const ANSI: [u32; 16] = [
    0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2, // normal
    0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff, // bright
];

impl Default for Palette {
    fn default() -> Self {
        let mut colors = [Rgb::default(); 256];
        for (i, hex) in ANSI.iter().enumerate() {
            colors[i] = Rgb::from_hex(*hex);
        }
        // The xterm color cube and gray ramp.
        let level = |n: usize| if n == 0 { 0 } else { (55 + n * 40) as u8 };
        for i in 0..216 {
            colors[16 + i] = Rgb::new(level(i / 36), level(i / 6 % 6), level(i % 6));
        }
        for i in 0..24 {
            let gray = (8 + i * 10) as u8;
            colors[232 + i] = Rgb::new(gray, gray, gray);
        }
        Self {
            foreground: Rgb::from_hex(0xf8f8f2),
            background: Rgb::from_hex(0x282a36),
            cursor: Rgb::from_hex(0xf8f8f2),
            cursor_text: None,
            selection: Rgb::from_hex(0x44475a),
            selection_text: None,
            colors,
        }
    }
}

impl Palette {
    /// The color `color` stands for, using `default` for [`Color::Default`].
    pub fn resolve(&self, color: Color, default: Rgb) -> Rgb {
        match color {
            Color::Default => default,
            Color::Indexed(i) => self.colors[usize::from(i)],
            Color::Rgb(r, g, b) => Rgb::new(r, g, b),
        }
    }
}

/// Parses an X11 color spec as used in OSC sequences: `rgb:R/G/B` with 1 to 4
/// hex digits per channel, or `#RGB`, `#RRGGBB`.
pub(crate) fn parse_color_spec(spec: &[u8]) -> Option<Rgb> {
    let spec = std::str::from_utf8(spec).ok()?;
    if let Some(channels) = spec.strip_prefix("rgb:") {
        let mut parts = channels.split('/').map(|part| {
            let value = u32::from_str_radix(part, 16).ok()?;
            let max = (1u32 << (4 * part.len().clamp(1, 4))) - 1;
            Some((value * 255 / max) as u8)
        });
        let rgb = Rgb::new(parts.next()??, parts.next()??, parts.next()??);
        return parts.next().is_none().then_some(rgb);
    }
    let hex = spec.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    match hex.len() {
        3 => Some(Rgb::new(
            ((value >> 8) & 0xf) as u8 * 17,
            ((value >> 4) & 0xf) as u8 * 17,
            (value & 0xf) as u8 * 17,
        )),
        6 => Some(Rgb::from_hex(value)),
        _ => None,
    }
}

/// Formats a color the way xterm answers OSC color queries.
pub(crate) fn format_color_spec(rgb: Rgb) -> String {
    format!(
        "rgb:{:02x}{:02x}/{:02x}{:02x}/{:02x}{:02x}",
        rgb.r, rgb.r, rgb.g, rgb.g, rgb.b, rgb.b
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_cube_and_grays() {
        let palette = Palette::default();
        assert_eq!(palette.colors[16], Rgb::new(0, 0, 0));
        assert_eq!(palette.colors[196], Rgb::new(255, 0, 0));
        assert_eq!(palette.colors[231], Rgb::new(255, 255, 255));
        assert_eq!(palette.colors[232], Rgb::new(8, 8, 8));
        assert_eq!(palette.colors[255], Rgb::new(238, 238, 238));
    }

    #[test]
    fn parses_color_specs() {
        assert_eq!(
            parse_color_spec(b"rgb:ff/80/00"),
            Some(Rgb::new(255, 128, 0))
        );
        assert_eq!(
            parse_color_spec(b"rgb:ffff/0000/8080"),
            Some(Rgb::new(255, 0, 128))
        );
        assert_eq!(parse_color_spec(b"rgb:f/0/f"), Some(Rgb::new(255, 0, 255)));
        assert_eq!(parse_color_spec(b"#ff8000"), Some(Rgb::new(255, 128, 0)));
        assert_eq!(parse_color_spec(b"#f80"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(parse_color_spec(b"red"), None);
    }

    #[test]
    fn formats_color_specs() {
        assert_eq!(
            format_color_spec(Rgb::new(255, 128, 0)),
            "rgb:ffff/8080/0000"
        );
    }
}

#[cfg(test)]
mod contrast_tests {
    use super::Rgb;

    #[test]
    fn contrast_runs_from_one_to_twenty_one() {
        let (black, white) = (Rgb::new(0, 0, 0), Rgb::new(255, 255, 255));
        assert!((black.contrast(white) - 21.).abs() < 0.01);
        assert!((white.contrast(white) - 1.).abs() < 0.01);
    }

    #[test]
    fn a_faint_color_is_moved_until_it_reads() {
        // Solarized's yellow on its light background reads poorly.
        let (yellow, base3) = (Rgb::from_hex(0xb58900), Rgb::from_hex(0xfdf6e3));
        assert!(yellow.contrast(base3) < 3.);
        let fixed = yellow.readable_on(base3, 3.);
        assert!(fixed.contrast(base3) >= 3., "{fixed:?}");
        // Darker, not lighter, on a light background.
        assert!(fixed.luminance() < yellow.luminance());
        // A color that already reads is left alone.
        let green = Rgb::from_hex(0x50fa7b);
        assert_eq!(green.readable_on(Rgb::from_hex(0x282a36), 3.), green);
    }

    #[test]
    fn ink_is_whichever_reads_better() {
        assert_eq!(Rgb::from_hex(0xf1fa8c).ink(), Rgb::new(0, 0, 0));
        assert_eq!(Rgb::from_hex(0x6272a4).ink(), Rgb::new(255, 255, 255));
    }
}
