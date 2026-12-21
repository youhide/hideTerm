//! hideTerm's settings.
//!
//! Everything lives in one TOML file, `config.toml`, in the config directory
//! (see [`config_dir`]). Every key is optional. The top level is the default
//! profile; each `[profiles.<name>]` table changes only what it lists:
//!
//! ```toml
//! theme = { light = "Alucard", dark = "Dracula" }
//!
//! [font]
//! family = "JetBrains Mono"
//! size = 14
//!
//! [keys]
//! "cmd-d" = "split_right"
//!
//! [profiles.Work]
//! theme = "Dracula"
//! terminal.command = ["ssh", "work"]
//! ```
//!
//! Themes come from the built-in gallery, from `[themes.<name>]` tables, and
//! from `.toml` and iTerm2 `.itermcolors` files in the `themes` directory
//! next to the config file. [`watch`] reloads everything when any of it
//! changes.

mod edit;
mod settings;
mod theme;
mod watch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

pub use edit::{ConfigFile, Setting};
pub use settings::{
    BlurMaterial, CursorSettings, CursorStyle, FontSettings, HotkeyWindowSettings, ImageFit,
    NotificationSettings, SessionSettings, Settings, TabSettings, TerminalSettings, ThemeChoice,
    TriggerAction, TriggerSettings, UpdateSettings, WindowSettings, default_font_family,
};
pub use theme::{Theme, builtin as builtin_theme, builtin_names as builtin_theme_names, parse_hex};
pub use watch::{ConfigWatcher, watch};

/// The name of the profile the top level of the file describes.
pub const DEFAULT_PROFILE: &str = "Default";

pub const CONFIG_FILE: &str = "config.toml";

/// What a new config file starts as: every setting, commented out, with its
/// default and what it does.
pub const TEMPLATE: &str = include_str!("template.toml");
pub const THEMES_DIR: &str = "themes";

/// Where hideTerm's settings live: `$XDG_CONFIG_HOME/hideterm` or
/// `~/.config/hideterm` on macOS and Linux, `%APPDATA%\hideterm` on Windows.
pub fn config_dir() -> Option<PathBuf> {
    if cfg!(windows) {
        return dirs::config_dir().map(|dir| dir.join("hideterm"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))
        .map(|dir| dir.join("hideterm"))
}

/// The whole configuration: every profile, the key bindings and the themes
/// defined by the user.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    default_profile: Option<String>,
    base: Settings,
    profiles: BTreeMap<String, Settings>,
    /// Key (`"cmd-t"`, `"ctrl-shift-c"`) to action name (`"new_tab"`), or
    /// `"none"` to remove a default binding.
    pub keys: BTreeMap<String, String>,
    pub hotkey_window: HotkeyWindowSettings,
    pub updates: UpdateSettings,
    pub sessions: SessionSettings,
    themes: BTreeMap<String, Theme>,
}

/// The file's layout. The profile fields are repeated here, rather than
/// flattened, so unknown keys are reported with their line.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    #[serde(default)]
    default_profile: Option<String>,
    #[serde(default)]
    profiles: BTreeMap<String, toml::Table>,
    #[serde(default)]
    keys: BTreeMap<String, String>,
    #[serde(default)]
    hotkey_window: HotkeyWindowSettings,
    #[serde(default)]
    updates: UpdateSettings,
    #[serde(default)]
    sessions: SessionSettings,
    #[serde(default)]
    themes: BTreeMap<String, Theme>,
    #[serde(default)]
    theme: ThemeChoice,
    #[serde(default)]
    font: FontSettings,
    #[serde(default)]
    window: WindowSettings,
    #[serde(default)]
    cursor: CursorSettings,
    #[serde(default)]
    terminal: TerminalSettings,
    #[serde(default)]
    notifications: NotificationSettings,
    #[serde(default)]
    tabs: TabSettings,
    #[serde(default)]
    triggers: Vec<TriggerSettings>,
}

impl Config {
    /// Reads `config.toml` and the `themes` directory from `dir`. A missing
    /// file means the defaults.
    pub fn load(dir: &Path) -> Result<Self> {
        let path = dir.join(CONFIG_FILE);
        let mut config = match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).with_context(|| format!("in {}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                return Err(error).with_context(|| format!("reading {}", path.display()));
            }
        };
        config.load_theme_files(&dir.join(THEMES_DIR))?;
        Ok(config)
    }

    /// Parses the text of a config file.
    pub fn parse(text: &str) -> Result<Self> {
        let raw: RawConfig = toml::from_str(text)?;
        let base = Settings {
            theme: raw.theme,
            font: raw.font,
            window: raw.window,
            cursor: raw.cursor,
            terminal: raw.terminal,
            notifications: raw.notifications,
            tabs: raw.tabs,
            triggers: raw.triggers,
        };

        // A profile is the top level with its own table laid over it.
        let mut base_table: toml::Table = toml::from_str(text)?;
        for key in [
            "default_profile",
            "profiles",
            "keys",
            "hotkey_window",
            "updates",
            "sessions",
            "themes",
        ] {
            base_table.remove(key);
        }
        let mut profiles = BTreeMap::new();
        for (name, overrides) in raw.profiles {
            let mut table = base_table.clone();
            merge(&mut table, overrides);
            let settings: Settings = toml::Value::Table(table)
                .try_into()
                .with_context(|| format!("in profile {name:?}"))?;
            profiles.insert(name, settings);
        }

        let config = Self {
            default_profile: raw.default_profile,
            base,
            profiles,
            keys: raw.keys,
            hotkey_window: raw.hotkey_window,
            updates: raw.updates,
            sessions: raw.sessions,
            themes: raw.themes,
        };
        for (name, settings) in std::iter::once((DEFAULT_PROFILE, &config.base))
            .chain(config.profiles.iter().map(|(n, s)| (n.as_str(), s)))
        {
            for trigger in &settings.triggers {
                trigger
                    .compile()
                    .with_context(|| format!("in profile {name:?}"))?;
            }
        }
        if let Some(name) = &config.default_profile
            && name != DEFAULT_PROFILE
            && !config.profiles.contains_key(name)
        {
            anyhow::bail!("default_profile is {name:?}, but there is no such profile");
        }
        Ok(config)
    }

    /// Adds the themes in `dir`: `<name>.toml` in the format of a
    /// `[themes.<name>]` table, and `<name>.itermcolors`. Themes in the
    /// config file win over files of the same name.
    fn load_theme_files(&mut self, dir: &Path) -> Result<()> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error).with_context(|| format!("reading {}", dir.display())),
        };
        for entry in entries {
            let path = entry?.path();
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if self.themes.contains_key(name) {
                continue;
            }
            let theme = match path.extension().and_then(|ext| ext.to_str()) {
                Some("toml") => {
                    let text = std::fs::read_to_string(&path)
                        .with_context(|| format!("reading {}", path.display()))?;
                    toml::from_str(&text).with_context(|| format!("in {}", path.display()))?
                }
                Some("itermcolors") => Theme::from_itermcolors(&path)?,
                _ => continue,
            };
            self.themes.insert(name.to_owned(), theme);
        }
        Ok(())
    }

    /// The profile new windows and tabs use.
    pub fn default_profile_name(&self) -> &str {
        self.default_profile.as_deref().unwrap_or(DEFAULT_PROFILE)
    }

    /// The names of every profile, the default one first.
    pub fn profile_names(&self) -> Vec<&str> {
        let mut names = vec![DEFAULT_PROFILE];
        names.extend(self.profiles.keys().map(String::as_str));
        names
    }

    pub fn has_profile(&self, name: &str) -> bool {
        name == DEFAULT_PROFILE || self.profiles.contains_key(name)
    }

    /// A profile's settings, or the default profile's if there is no such
    /// profile.
    pub fn profile(&self, name: &str) -> &Settings {
        self.profiles.get(name).unwrap_or(&self.base)
    }

    /// The default profile's settings.
    pub fn settings(&self) -> &Settings {
        self.profile(self.default_profile_name())
    }

    /// A theme by name: the user's own first, then the built-in ones.
    pub fn theme(&self, name: &str) -> Option<Theme> {
        self.themes
            .iter()
            .find(|(theme, _)| theme.eq_ignore_ascii_case(name))
            .map(|(_, theme)| theme.clone())
            .or_else(|| theme::builtin(name))
    }

    /// Every theme name, the user's and the built-in ones, sorted.
    pub fn theme_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .themes
            .keys()
            .cloned()
            .chain(theme::builtin_names().map(str::to_owned))
            .collect();
        names.sort_by_key(|name| name.to_lowercase());
        names.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        names
    }
}

/// Lays `overrides` over `base`: tables merge key by key, anything else is
/// replaced.
fn merge(base: &mut toml::Table, overrides: toml::Table) {
    for (key, value) in overrides {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base)), toml::Value::Table(value)) => merge(base, value),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triggers_are_checked_when_loaded() {
        let config = Config::parse(
            "[[triggers]]\nregex = 'error'\naction = 'highlight'\nforeground = '#ff5555'\n\
             [[triggers]]\nregex = 'done in (\\d+)s'\naction = 'notify'\nmessage = 'took \\1s'\n",
        )
        .unwrap();
        let triggers = &config.settings().triggers;
        assert_eq!(triggers.len(), 2);
        assert_eq!(triggers[1].action, TriggerAction::Notify);
        assert_eq!(triggers[1].message.as_deref(), Some("took \\1s"));

        let errors = [
            (
                "[[triggers]]\nregex = '('\naction = 'bell'",
                "unclosed group",
            ),
            (
                "[[triggers]]\nregex = 'x'\naction = 'highlight'",
                "needs a foreground",
            ),
            (
                "[[triggers]]\nregex = 'x'\naction = 'run'",
                "needs a command",
            ),
            (
                "[[triggers]]\nregex = 'x'\naction = 'explode'",
                "unknown variant",
            ),
            (
                "[profiles.Work]\ntriggers = [{ regex = '[', action = 'bell' }]",
                "Work",
            ),
        ];
        for (text, why) in errors {
            let error = format!("{:#}", Config::parse(text).unwrap_err());
            assert!(error.contains(why), "{text:?}: {error}");
        }
    }

    #[test]
    fn the_default_themes_are_dracula_and_alucard_and_built_in() {
        let config = Config::default();
        let theme = &config.settings().theme;
        assert_eq!(theme.name(true), "Dracula");
        assert_eq!(theme.name(false), "Alucard");
        assert!(!config.theme(theme.name(true)).unwrap().is_light());
        assert!(config.theme(theme.name(false)).unwrap().is_light());
    }

    #[test]
    fn the_template_parses_as_is_and_uncommented() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
        let uncommented: String = TEMPLATE
            .lines()
            .map(|line| line.strip_prefix("# ").unwrap_or(line))
            .collect::<Vec<_>>()
            .join("\n");
        let config = Config::parse(&uncommented).unwrap();
        assert_eq!(config.profile("Example").font.size, 16.);
        assert!(config.theme("My Theme").is_some());
        assert_eq!(config.keys["ctrl-shift-w"], "none");
    }

    #[test]
    fn an_empty_file_is_the_defaults() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.settings(), &Settings::default());
        assert_eq!(config.default_profile_name(), "Default");
    }

    #[test]
    fn settings_are_read() {
        let config = Config::parse(
            r##"
            theme = "Dracula"
            [font]
            family = "JetBrains Mono"
            size = 13
            [cursor]
            shape = "bar"
            blink = false
            [terminal]
            command = ["zsh", "-l"]
            env = { EDITOR = "vim" }
            [keys]
            "cmd-d" = "split_right"
            "##,
        )
        .unwrap();
        let settings = config.settings();
        assert_eq!(settings.theme, ThemeChoice::Named("Dracula".into()));
        assert_eq!(settings.font.family, "JetBrains Mono");
        assert_eq!(settings.font.size, 13.);
        assert_eq!(settings.font.line_height, 1.3);
        assert_eq!(settings.cursor.shape, CursorStyle::Bar);
        assert_eq!(
            settings.terminal.command.as_deref(),
            Some(&["zsh".to_owned(), "-l".to_owned()][..])
        );
        assert_eq!(settings.terminal.env["EDITOR"], "vim");
        assert_eq!(config.keys["cmd-d"], "split_right");
    }

    #[test]
    fn profiles_change_only_what_they_list() {
        let config = Config::parse(
            r##"
            default_profile = "Work"
            font.size = 13
            [profiles.Work]
            theme = "Nord"
            font.family = "Iosevka"
            "##,
        )
        .unwrap();
        assert_eq!(config.profile_names(), ["Default", "Work"]);
        let work = config.settings();
        assert_eq!(work.theme, ThemeChoice::Named("Nord".into()));
        assert_eq!(work.font.family, "Iosevka");
        assert_eq!(work.font.size, 13.);
        let default = config.profile("Default");
        assert_eq!(default.font.size, 13.);
        assert_eq!(default.font.family, default_font_family());
    }

    #[test]
    fn mistakes_are_reported_with_where_they_are() {
        let error = Config::parse("[font]\nsise = 12\n")
            .unwrap_err()
            .to_string();
        assert!(error.contains("sise"), "{error}");
        assert!(error.contains("line 2"), "{error}");

        let error = format!(
            "{:#}",
            Config::parse("[profiles.Work]\ncursor.shape = \"triangle\"\n").unwrap_err()
        );
        assert!(error.contains("Work"), "{error}");
        assert!(error.contains("triangle"), "{error}");

        let error = Config::parse("default_profile = \"Nope\"")
            .unwrap_err()
            .to_string();
        assert!(error.contains("Nope"), "{error}");
    }

    #[test]
    fn user_themes_come_first() {
        let config = Config::parse(
            r##"
            [themes.Dracula]
            foreground = "#ffffff"
            background = "#000000"
            palette = ["#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#c0c0c0",
                       "#808080", "#ff0000", "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff"]
            "##,
        )
        .unwrap();
        let theme = config.theme("dracula").unwrap();
        assert_eq!(theme.foreground, hideterm_core::Rgb::new(255, 255, 255));
        assert!(config.theme("Nord").is_some());
        assert!(config.theme("No Such Theme").is_none());
        assert_eq!(
            config
                .theme_names()
                .iter()
                .filter(|n| *n == "Dracula")
                .count(),
            1
        );
    }

    #[test]
    fn theme_by_appearance() {
        let config =
            Config::parse(r#"theme = { light = "Solarized Light", dark = "Nord" }"#).unwrap();
        let theme = &config.settings().theme;
        assert_eq!(theme.name(true), "Nord");
        assert_eq!(theme.name(false), "Solarized Light");
    }

    #[test]
    fn loads_theme_files() {
        let dir = std::env::temp_dir().join(format!("hideterm-config-test-{}", std::process::id()));
        let themes = dir.join(THEMES_DIR);
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            themes.join("Mine.toml"),
            r##"
            foreground = "#eeeeee"
            background = "#111111"
            palette = ["#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#c0c0c0",
                       "#808080", "#ff0000", "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff"]
            "##,
        )
        .unwrap();
        std::fs::write(dir.join(CONFIG_FILE), "theme = \"Mine\"").unwrap();
        let config = Config::load(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            config.theme("Mine").unwrap().background,
            hideterm_core::Rgb::new(0x11, 0x11, 0x11)
        );
    }
}
