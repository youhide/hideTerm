//! What one profile sets: the look and behavior of a terminal.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

/// The settings of a profile. Every field has a default, so a config file
/// only lists what it changes.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub theme: ThemeChoice,
    pub font: FontSettings,
    pub window: WindowSettings,
    pub cursor: CursorSettings,
    pub terminal: TerminalSettings,
}

/// A theme by name, or one for light mode and one for dark mode, following
/// the system.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum ThemeChoice {
    Named(String),
    ByAppearance { light: String, dark: String },
}

impl Default for ThemeChoice {
    fn default() -> Self {
        Self::ByAppearance {
            light: "Alucard".into(),
            dark: "Dracula".into(),
        }
    }
}

impl ThemeChoice {
    /// The theme's name for the system's current appearance.
    pub fn name(&self, dark: bool) -> &str {
        match self {
            Self::Named(name) => name,
            Self::ByAppearance {
                light,
                dark: dark_name,
            } => {
                if dark {
                    dark_name
                } else {
                    light
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FontSettings {
    pub family: String,
    /// In points.
    pub size: f32,
    /// Line height as a multiple of the font size.
    pub line_height: f32,
    /// Fonts to try, in order, for characters the main font lacks.
    pub fallback: Vec<String>,
    /// Draw programming ligatures (`->`, `!=`) when the font has them.
    pub ligatures: bool,
}

impl Default for FontSettings {
    fn default() -> Self {
        Self {
            family: default_font_family().into(),
            size: 14.,
            line_height: 1.3,
            fallback: Vec::new(),
            ligatures: false,
        }
    }
}

/// A monospace font every installation of the system has.
pub fn default_font_family() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else if cfg!(target_os = "windows") {
        "Consolas"
    } else {
        "DejaVu Sans Mono"
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowSettings {
    /// Space around the text, in pixels.
    pub padding: f32,
    /// Background opacity, from 0 (clear) to 1 (opaque).
    pub opacity: f32,
    /// Blur what shows through a translucent background, where the system
    /// can.
    pub blur: bool,
    /// The size of new windows, in cells.
    pub columns: u16,
    pub rows: u16,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            padding: 8.,
            opacity: 1.,
            blur: false,
            columns: 100,
            rows: 30,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CursorSettings {
    /// The cursor's shape until a program asks for another.
    pub shape: CursorStyle,
    pub blink: bool,
}

impl Default for CursorSettings {
    fn default() -> Self {
        Self {
            shape: CursorStyle::Block,
            blink: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TerminalSettings {
    /// Lines kept above the screen.
    pub scrollback: usize,
    /// Selecting text copies it, as in iTerm2.
    pub copy_on_select: bool,
    /// On macOS, Option sends Meta (ESC + key) instead of typing special
    /// characters.
    pub option_as_meta: bool,
    /// The program to run, with its arguments. Defaults to the user's shell.
    pub command: Option<Vec<String>>,
    /// Where it starts. `~` is the home directory, the default.
    pub working_directory: Option<PathBuf>,
    /// New tabs and splits start in the directory of the pane they come
    /// from, rather than in `working_directory`.
    pub inherit_directory: bool,
    /// Loads hideTerm's shell integration into bash, zsh and fish, so they
    /// report their prompts, commands and directory.
    pub shell_integration: bool,
    /// Extra environment variables for it.
    pub env: BTreeMap<String, String>,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            scrollback: 10_000,
            copy_on_select: true,
            option_as_meta: false,
            command: None,
            working_directory: None,
            inherit_directory: true,
            shell_integration: true,
            env: BTreeMap::new(),
        }
    }
}
