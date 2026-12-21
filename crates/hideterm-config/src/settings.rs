//! What one profile sets: the look and behavior of a terminal.

use std::collections::BTreeMap;
use std::path::PathBuf;

use hideterm_core::{Rgb, Trigger};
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
    pub notifications: NotificationSettings,
    pub tabs: TabSettings,
    pub triggers: Vec<TriggerSettings>,
}

/// What a tab shows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TabSettings {
    /// The tab's name, with `{…}` filled in: `title` (what the program set,
    /// or else `program` and `directory`), `program` (what runs, or the
    /// shell at the prompt), `job` (what runs, nothing at the prompt),
    /// `shell`, `directory` (its last folder), `path` (all of it), `profile`,
    /// `user`, `host` and `number`. A tab renamed by hand keeps its name.
    pub title: String,
    /// Look up what runs in each tab, about once a second while something
    /// runs, for `program_icon` and the `program`, `job` and `shell`
    /// placeholders. Off, none of them is known.
    pub follow_programs: bool,
    /// The icon of what runs in the tab, in place of the terminal's.
    pub program_icon: bool,
    /// The keys that go to each of the first nine tabs.
    pub shortcuts: bool,
    /// A background tab shows a dot when its output changes, and a bell
    /// when it rings.
    pub activity: bool,
}

impl Default for TabSettings {
    fn default() -> Self {
        Self {
            title: "{title}".into(),
            follow_programs: true,
            program_icon: true,
            shortcuts: true,
            activity: true,
        }
    }
}

/// A trigger: a regular expression run over each line of output as it
/// ends, and what to do when it matches.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerSettings {
    pub regex: String,
    pub action: TriggerAction,
    /// For `highlight`: the text's color.
    #[serde(default, deserialize_with = "crate::theme::optional_hex")]
    pub foreground: Option<Rgb>,
    /// For `highlight`: the color behind it.
    #[serde(default, deserialize_with = "crate::theme::optional_hex")]
    pub background: Option<Rgb>,
    /// For `notify`: the notification's text. `\0` is the match, `\1` to
    /// `\9` its groups. Defaults to the line.
    #[serde(default)]
    pub message: Option<String>,
    /// For `run`: the command, run by the shell, with `\0` to `\9` as in
    /// `message`.
    #[serde(default)]
    pub command: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerAction {
    /// Color what matched.
    Highlight,
    /// Show a desktop notification.
    Notify,
    /// Ring the bell.
    Bell,
    /// Run a command.
    Run,
}

impl TriggerSettings {
    /// The terminal's trigger for this, or why there cannot be one.
    pub fn compile(&self) -> anyhow::Result<Trigger> {
        let trigger = match self.action {
            TriggerAction::Highlight => {
                if self.foreground.is_none() && self.background.is_none() {
                    anyhow::bail!(
                        "the highlight trigger {:?} needs a foreground or background color",
                        self.regex
                    );
                }
                Trigger::highlight(&self.regex, self.foreground, self.background)
            }
            TriggerAction::Run if self.command.as_deref().is_none_or(|c| c.trim().is_empty()) => {
                anyhow::bail!("the run trigger {:?} needs a command", self.regex);
            }
            _ => Trigger::report(&self.regex),
        };
        trigger.map_err(|error| anyhow::anyhow!("in the trigger {:?}: {error}", self.regex))
    }
}

/// The bell, and desktop notifications.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NotificationSettings {
    /// Programs can show desktop notifications (OSC 9 and OSC 777).
    pub from_programs: bool,
    /// Notify when a command that ran at least this many seconds ends. 0
    /// turns it off. Needs shell integration.
    pub command_finished_after: u32,
    /// Flash the pane when the bell rings.
    pub visual_bell: bool,
    /// Play the system's alert sound when the bell rings.
    pub audible_bell: bool,
    /// Notify when the bell rings.
    pub bell: bool,
    /// Notifications play the system's notification sound.
    pub sound: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            from_programs: true,
            command_finished_after: 10,
            visual_bell: true,
            audible_bell: true,
            bell: false,
            sound: true,
        }
    }
}

/// The hotkey window: a terminal that drops down from the top of the screen
/// with a shortcut that works from any application, as in iTerm2.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeyWindowSettings {
    /// The shortcut, as in `[keys]` (`"alt-space"`, ``"ctrl-`"``). None
    /// turns the hotkey window off.
    pub key: Option<String>,
    /// Its height, as a share of the screen's.
    pub height: f32,
    /// The profile its tabs open with; the default profile if `None`.
    pub profile: Option<String>,
    /// It hides when another window takes the focus.
    pub hide_on_focus_loss: bool,
}

impl Default for HotkeyWindowSettings {
    fn default() -> Self {
        Self {
            key: None,
            height: 0.45,
            profile: None,
            hide_on_focus_loss: true,
        }
    }
}

/// Updates from hideTerm's GitHub releases.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UpdateSettings {
    /// Look for a new release at start, every hour and on waking.
    pub check: bool,
}

impl Default for UpdateSettings {
    fn default() -> Self {
        Self { check: true }
    }
}

/// Shells that outlive the app.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionSettings {
    /// Run shells in a session server, so that quitting hideTerm (or a
    /// crash, or an update) leaves them running and the next start shows
    /// every window as it was.
    pub persistent: bool,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self { persistent: true }
    }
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
    /// On Windows, the material the blur is.
    pub blur_material: BlurMaterial,
    /// On macOS, how far the blur spreads, in points (0 to 64).
    pub blur_radius: u8,
    /// The size of new windows, in cells.
    pub columns: u16,
    pub rows: u16,
    /// A picture behind the text.
    pub background_image: Option<PathBuf>,
    /// How strongly the picture shows through the theme's background, from
    /// 0 (not at all) to 1 (fully).
    pub background_image_opacity: f32,
    pub background_image_fit: ImageFit,
    /// The tabs go in the title bar, as in iTerm2 (macOS and Windows).
    pub tabs_in_titlebar: bool,
}

impl Default for WindowSettings {
    fn default() -> Self {
        Self {
            padding: 8.,
            opacity: 1.,
            blur: false,
            blur_material: BlurMaterial::Acrylic,
            blur_radius: 20,
            columns: 100,
            rows: 30,
            background_image: None,
            background_image_opacity: 0.3,
            background_image_fit: ImageFit::Cover,
            tabs_in_titlebar: true,
        }
    }
}

/// The material behind a blurred window on Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlurMaterial {
    /// A blur of what is behind the window; every Windows version.
    #[default]
    Acrylic,
    /// Windows 11's Mica, tinted by the desktop picture (22H2 and later).
    Mica,
    /// Mica's variant for windows with tabs.
    MicaAlt,
}

/// How a background picture fills the pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageFit {
    /// All of the pane, cropping the picture.
    #[default]
    Cover,
    /// All of the picture, leaving bands.
    Contain,
    /// All of both, distorting the picture.
    Stretch,
    /// Its own size, centered.
    Center,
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
    /// The cursor glides to where it goes instead of jumping.
    pub smooth: bool,
}

impl Default for CursorSettings {
    fn default() -> Self {
        Self {
            shape: CursorStyle::Block,
            blink: true,
            smooth: true,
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
    /// The scrollback glides with the trackpad and the wheel instead of
    /// jumping a line at a time.
    pub smooth_scroll: bool,
    /// With shell integration, each command and its output show as a
    /// block: a line between commands, and the command's status, time and
    /// actions when the mouse is over it.
    pub command_blocks: bool,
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
    /// What opens a file path clicked in the terminal: an editor's name
    /// (`code`, `nvim`), or a command with `{file}`, `{line}` and
    /// `{column}`. None means the app the system picks.
    pub editor: Option<String>,
    /// Megabytes of output kept per pane for instant replay; 0 turns it off.
    pub instant_replay_memory: u32,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            scrollback: 10_000,
            copy_on_select: true,
            smooth_scroll: true,
            command_blocks: true,
            option_as_meta: false,
            command: None,
            working_directory: None,
            inherit_directory: true,
            shell_integration: true,
            env: BTreeMap::new(),
            editor: None,
            instant_replay_memory: 8,
        }
    }
}
