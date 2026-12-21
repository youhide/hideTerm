//! Color themes: the built-in gallery, themes written in TOML, and iTerm2's
//! `.itermcolors` files.

use std::path::Path;

use anyhow::{Context, Result, bail};
use hideterm_core::{Palette, Rgb};
use serde::{Deserialize, Deserializer};

/// The colors of a terminal: the 16 ANSI colors plus the special ones.
/// Colors 16–255 (the color cube and grays) are the same in every theme.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    #[serde(deserialize_with = "hex")]
    pub foreground: Rgb,
    #[serde(deserialize_with = "hex")]
    pub background: Rgb,
    /// Defaults to the foreground.
    #[serde(default, deserialize_with = "optional_hex")]
    pub cursor: Option<Rgb>,
    /// The character under a block cursor. Defaults to the background.
    #[serde(default, deserialize_with = "optional_hex")]
    pub cursor_text: Option<Rgb>,
    /// Behind selected text. Defaults to a blend of the two main colors.
    #[serde(default, deserialize_with = "optional_hex")]
    pub selection: Option<Rgb>,
    /// Selected text. Defaults to keeping each character's own color.
    #[serde(default, deserialize_with = "optional_hex")]
    pub selection_text: Option<Rgb>,
    /// Black, red, green, yellow, blue, magenta, cyan, white, then their
    /// bright versions.
    #[serde(deserialize_with = "ansi")]
    pub palette: [Rgb; 16],
}

impl Theme {
    /// Whether the theme is meant for light mode: a light background.
    pub fn is_light(&self) -> bool {
        self.background.luminance() > 0.5
    }

    /// The terminal palette for this theme.
    pub fn to_palette(&self) -> Palette {
        let mut palette = Palette::default();
        palette.colors[..16].copy_from_slice(&self.palette);
        palette.foreground = self.foreground;
        palette.background = self.background;
        palette.cursor = self.cursor.unwrap_or(self.foreground);
        palette.cursor_text = self.cursor_text;
        palette.selection = self
            .selection
            .unwrap_or_else(|| self.background.mix(self.foreground, 0.3));
        palette.selection_text = self.selection_text;
        palette
    }

    /// Reads an iTerm2 color preset (`.itermcolors`).
    pub fn from_itermcolors(path: &Path) -> Result<Self> {
        let value =
            plist::Value::from_file(path).with_context(|| format!("reading {}", path.display()))?;
        Self::from_itermcolors_value(&value)
    }

    fn from_itermcolors_value(value: &plist::Value) -> Result<Self> {
        let Some(dict) = value.as_dictionary() else {
            bail!("not an iTerm2 color preset: the top level is not a dictionary");
        };
        let color = |key: &str| -> Result<Option<Rgb>> {
            let Some(entry) = dict.get(key) else {
                return Ok(None);
            };
            let entry = entry
                .as_dictionary()
                .with_context(|| format!("{key:?} is not a color"))?;
            let component = |name: &str| -> Result<f64> {
                let value = entry
                    .get(name)
                    .with_context(|| format!("{key:?} has no {name}"))?;
                value
                    .as_real()
                    .or_else(|| value.as_signed_integer().map(|n| n as f64))
                    .with_context(|| format!("{key:?}: {name} is not a number"))
            };
            let channel = |x: f64| (x.clamp(0., 1.) * 255.).round() as u8;
            Ok(Some(Rgb::new(
                channel(component("Red Component")?),
                channel(component("Green Component")?),
                channel(component("Blue Component")?),
            )))
        };
        let required =
            |key: &str| -> Result<Rgb> { color(key)?.with_context(|| format!("missing {key:?}")) };
        let mut palette = [Rgb::default(); 16];
        for (i, slot) in palette.iter_mut().enumerate() {
            *slot = required(&format!("Ansi {i} Color"))?;
        }
        Ok(Self {
            foreground: required("Foreground Color")?,
            background: required("Background Color")?,
            cursor: color("Cursor Color")?,
            cursor_text: color("Cursor Text Color")?,
            selection: color("Selection Color")?,
            selection_text: color("Selected Text Color")?,
            palette,
        })
    }
}

/// Relative luminance, 0 (black) to 1 (white).
/// Parses `#rrggbb` or `#rgb`.
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(Rgb::from_hex(value)),
        3 => {
            let expand = |n: u32| ((n & 0xf) * 0x11) as u8;
            Some(Rgb::new(
                expand(value >> 8),
                expand(value >> 4),
                expand(value),
            ))
        }
        _ => None,
    }
}

fn hex<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Rgb, D::Error> {
    let text = String::deserialize(deserializer)?;
    parse_hex(&text).ok_or_else(|| {
        serde::de::Error::custom(format!("{text:?} is not a color: write it as \"#rrggbb\""))
    })
}

pub(crate) fn optional_hex<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Rgb>, D::Error> {
    hex(deserializer).map(Some)
}

fn ansi<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[Rgb; 16], D::Error> {
    let texts = Vec::<String>::deserialize(deserializer)?;
    if texts.len() != 16 {
        return Err(serde::de::Error::custom(format!(
            "the palette needs 16 colors, not {}",
            texts.len()
        )));
    }
    let mut palette = [Rgb::default(); 16];
    for (slot, text) in palette.iter_mut().zip(&texts) {
        *slot = parse_hex(text).ok_or_else(|| {
            serde::de::Error::custom(format!("{text:?} is not a color: write it as \"#rrggbb\""))
        })?;
    }
    Ok(palette)
}

// ----- The built-in gallery -----

struct Builtin {
    name: &'static str,
    foreground: u32,
    background: u32,
    cursor: u32,
    selection: u32,
    palette: [u32; 16],
}

impl Builtin {
    fn theme(&self) -> Theme {
        let mut palette = [Rgb::default(); 16];
        for (slot, hex) in palette.iter_mut().zip(self.palette) {
            *slot = Rgb::from_hex(hex);
        }
        Theme {
            foreground: Rgb::from_hex(self.foreground),
            background: Rgb::from_hex(self.background),
            cursor: Some(Rgb::from_hex(self.cursor)),
            cursor_text: None,
            selection: Some(Rgb::from_hex(self.selection)),
            selection_text: None,
            palette,
        }
    }
}

const BUILTIN: &[Builtin] = &[
    Builtin {
        name: "Catppuccin Mocha",
        foreground: 0xcdd6f4,
        background: 0x1e1e2e,
        cursor: 0xf5e0dc,
        selection: 0x585b70,
        palette: [
            0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
            0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
        ],
    },
    Builtin {
        name: "Catppuccin Latte",
        foreground: 0x4c4f69,
        background: 0xeff1f5,
        cursor: 0xdc8a78,
        selection: 0xacb0be,
        palette: [
            0x5c5f77, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xacb0be,
            0x6c6f85, 0xd20f39, 0x40a02b, 0xdf8e1d, 0x1e66f5, 0xea76cb, 0x179299, 0xbcc0cc,
        ],
    },
    // Dracula's official light variant, from draculatheme.com/spec.
    Builtin {
        name: "Alucard",
        foreground: 0x1f1f1f,
        background: 0xfffbeb,
        cursor: 0x1f1f1f,
        selection: 0xcfcfde,
        palette: [
            0xfffbeb, 0xcb3a2a, 0x14710a, 0x846e15, 0x644ac9, 0xa3144d, 0x036a96, 0x1f1f1f,
            0x6c664b, 0xd74c3d, 0x198d0c, 0x9e841a, 0x7862d0, 0xbf185a, 0x047fb4, 0x2c2b31,
        ],
    },
    Builtin {
        name: "Dracula",
        foreground: 0xf8f8f2,
        background: 0x282a36,
        cursor: 0xf8f8f2,
        selection: 0x44475a,
        palette: [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    },
    Builtin {
        name: "Solarized Dark",
        foreground: 0x839496,
        background: 0x002b36,
        cursor: 0x93a1a1,
        selection: 0x073642,
        palette: [
            0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
            0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
        ],
    },
    Builtin {
        name: "Solarized Light",
        foreground: 0x657b83,
        background: 0xfdf6e3,
        cursor: 0x586e75,
        selection: 0xeee8d5,
        palette: [
            0x073642, 0xdc322f, 0x859900, 0xb58900, 0x268bd2, 0xd33682, 0x2aa198, 0xeee8d5,
            0x002b36, 0xcb4b16, 0x586e75, 0x657b83, 0x839496, 0x6c71c4, 0x93a1a1, 0xfdf6e3,
        ],
    },
    Builtin {
        name: "Tokyo Night",
        foreground: 0xc0caf5,
        background: 0x1a1b26,
        cursor: 0xc0caf5,
        selection: 0x33467c,
        palette: [
            0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
            0x414868, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        ],
    },
    Builtin {
        name: "Gruvbox Dark",
        foreground: 0xebdbb2,
        background: 0x282828,
        cursor: 0xebdbb2,
        selection: 0x504945,
        palette: [
            0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
            0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
        ],
    },
    Builtin {
        name: "Nord",
        foreground: 0xd8dee9,
        background: 0x2e3440,
        cursor: 0xd8dee9,
        selection: 0x434c5e,
        palette: [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x4c566a, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    },
    Builtin {
        name: "One Dark",
        foreground: 0xabb2bf,
        background: 0x282c34,
        cursor: 0x528bff,
        selection: 0x3e4451,
        palette: [
            0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xabb2bf,
            0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
        ],
    },
    Builtin {
        name: "iTerm2 Default",
        foreground: 0xc7c7c7,
        background: 0x000000,
        cursor: 0xc7c7c7,
        selection: 0x3a5f8f,
        palette: [
            0x000000, 0xc91b00, 0x00c200, 0xc7c400, 0x0225c7, 0xca30c7, 0x00c5c7, 0xc7c7c7,
            0x686868, 0xff6e67, 0x5ffa68, 0xfffc67, 0x6871ff, 0xff77ff, 0x60fdff, 0xffffff,
        ],
    },
];

/// The names of the built-in themes.
pub fn builtin_names() -> impl Iterator<Item = &'static str> {
    BUILTIN.iter().map(|theme| theme.name)
}

/// A built-in theme by name, ignoring case.
pub fn builtin(name: &str) -> Option<Theme> {
    BUILTIN
        .iter()
        .find(|theme| theme.name.eq_ignore_ascii_case(name))
        .map(Builtin::theme)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Icons in the interface take the theme's colors, moved where needed
    /// so they stay visible: on every built-in theme, every color can be.
    #[test]
    fn every_theme_color_can_be_made_to_read() {
        for name in builtin_names() {
            let theme = builtin(name).expect("a built-in theme");
            let surfaces = [
                theme.background,
                theme.background.mix(theme.foreground, 0.09),
            ];
            for surface in surfaces {
                for color in theme.palette.iter().chain([&theme.foreground]) {
                    let fixed = color.readable_on(surface, 3.);
                    assert!(
                        fixed.contrast(surface) >= 3.,
                        "{name}: {color:?} on {surface:?}"
                    );
                }
                let accent = theme.palette[4].readable_on(surface, 3.);
                assert!(
                    accent.ink().contrast(accent) >= 4.5,
                    "{name}: ink on {accent:?}"
                );
            }
        }
    }

    #[test]
    fn hex_colors() {
        assert_eq!(parse_hex("#ff8000"), Some(Rgb::new(255, 128, 0)));
        assert_eq!(parse_hex("#f80"), Some(Rgb::new(255, 136, 0)));
        assert_eq!(parse_hex("ff8000"), None);
        assert_eq!(parse_hex("#ff80"), None);
    }

    #[test]
    fn every_builtin_theme_loads() {
        for name in builtin_names() {
            let theme = builtin(name).unwrap();
            let palette = theme.to_palette();
            assert_eq!(palette.colors[1], theme.palette[1]);
            assert_eq!(palette.background, theme.background);
        }
        assert!(builtin("dracula").is_some());
        assert!(builtin("Catppuccin Latte").unwrap().is_light());
        assert!(builtin("Alucard").unwrap().is_light());
        assert!(!builtin("Catppuccin Mocha").unwrap().is_light());
    }

    #[test]
    fn reads_itermcolors() {
        let mut xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>"#,
        );
        let mut entry = |key: &str, r: f64, g: f64, b: f64| {
            xml.push_str(&format!(
                "<key>{key}</key><dict>\
                 <key>Color Space</key><string>sRGB</string>\
                 <key>Red Component</key><real>{r}</real>\
                 <key>Green Component</key><real>{g}</real>\
                 <key>Blue Component</key><real>{b}</real></dict>"
            ));
        };
        for i in 0..16 {
            entry(&format!("Ansi {i} Color"), f64::from(i) / 15., 0., 1.);
        }
        entry("Foreground Color", 1., 1., 1.);
        entry("Background Color", 0., 0., 0.);
        entry("Selection Color", 0.5, 0.5, 0.5);
        xml.push_str("</dict></plist>");

        let value = plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
        let theme = Theme::from_itermcolors_value(&value).unwrap();
        assert_eq!(theme.foreground, Rgb::new(255, 255, 255));
        assert_eq!(theme.palette[15], Rgb::new(255, 0, 255));
        assert_eq!(theme.selection, Some(Rgb::new(128, 128, 128)));
        assert_eq!(theme.cursor, None);
    }

    #[test]
    fn itermcolors_needs_every_ansi_color() {
        let xml = r#"<?xml version="1.0"?><plist version="1.0"><dict></dict></plist>"#;
        let value = plist::Value::from_reader_xml(xml.as_bytes()).unwrap();
        let error = Theme::from_itermcolors_value(&value).unwrap_err();
        assert!(error.to_string().contains("Ansi 0 Color"), "{error}");
    }
}
