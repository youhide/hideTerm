//! The configuration as the UI uses it: loaded once, reloaded when its files
//! change, and turned into what each terminal view needs.

use std::path::PathBuf;
use std::sync::OnceLock;

use gpui::{
    App, Font, FontFallbacks, FontFeatures, Global, Pixels, WindowAppearance,
    WindowBackgroundAppearance, font, px,
};
use hideterm_config::{
    BlurMaterial, Config, CursorStyle, NotificationSettings, Settings, Theme, TriggerSettings,
};
use hideterm_core::{CursorShape, Palette};
use hideterm_mux::SpawnOptions;

/// The smallest font size zooming out goes to.
const MIN_FONT_SIZE: f32 = 6.;
/// The largest font size zooming in goes to.
const MAX_FONT_SIZE: f32 = 72.;
/// The theme used when the one asked for does not exist.
const FALLBACK_THEME: &str = "Dracula";

/// Where the shell integration scripts are, written there the first time
/// they are needed. `None` if they could not be.
fn shell_integration_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = dirs::data_local_dir()?
            .join("hideterm")
            .join("shell-integration");
        hideterm_mux::install_shell_integration(&dir)
            .inspect_err(|error| log::warn!("no shell integration: {error:#}"))
            .ok()
    })
    .clone()
}

/// The application's configuration, shared by every window.
pub struct AppState {
    pub config: Config,
    /// Where the configuration lives, if the platform has such a place.
    pub config_dir: Option<PathBuf>,
    /// Why the configuration could not be loaded, shown until it is fixed.
    /// The last good configuration stays in use meanwhile.
    pub error: Option<String>,
    /// How much zooming changed the font size, in points.
    pub font_delta: f32,
    /// A theme picked in the command palette, for this session only.
    pub theme_override: Option<String>,
    /// The font families installed, in lower case; empty until known.
    pub installed_fonts: std::collections::HashSet<String>,
}

impl Global for AppState {}

impl AppState {
    pub fn load(config_dir: Option<PathBuf>) -> Self {
        let (config, error) = match &config_dir {
            Some(dir) => match Config::load(dir) {
                Ok(config) => (config, None),
                Err(error) => (Config::default(), Some(format!("{error:#}"))),
            },
            None => (Config::default(), None),
        };
        if let Some(error) = &error {
            log::error!("could not load the configuration: {error}");
        }
        Self {
            config,
            config_dir,
            error,
            font_delta: 0.,
            theme_override: None,
            installed_fonts: Default::default(),
        }
    }

    /// Takes a reloaded configuration, or keeps the last good one and
    /// remembers why the new one failed.
    pub fn reloaded(&mut self, result: anyhow::Result<Config>) {
        match result {
            Ok(config) => {
                self.config = config;
                self.error = None;
            }
            Err(error) => {
                let error = format!("{error:#}");
                log::error!("could not reload the configuration: {error}");
                self.error = Some(error);
            }
        }
    }

    pub fn config_file(&self) -> Option<PathBuf> {
        self.config_dir
            .as_ref()
            .map(|dir| dir.join(hideterm_config::CONFIG_FILE))
    }

    /// The profile new tabs use.
    pub fn default_profile(&self) -> String {
        self.config.default_profile_name().to_owned()
    }

    fn profile(&self, name: &str) -> &Settings {
        self.config.profile(name)
    }

    /// The theme `profile` uses in a window of `appearance`.
    pub fn theme(&self, profile: &str, appearance: WindowAppearance) -> Theme {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let name = self
            .theme_override
            .as_deref()
            .unwrap_or_else(|| self.profile(profile).theme.name(dark));
        self.config.theme(name).unwrap_or_else(|| {
            log::warn!("there is no theme named {name:?}; using {FALLBACK_THEME}");
            hideterm_config::builtin_theme(FALLBACK_THEME).expect("the fallback theme is built in")
        })
    }

    /// `family` if it is installed; otherwise the system's monospace font, so
    /// that a missing font does not make the text proportional.
    fn font_family(&self, family: &str) -> String {
        if self.installed_fonts.is_empty() || self.installed_fonts.contains(&family.to_lowercase())
        {
            return family.to_owned();
        }
        static WARNED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
        let mut warned = WARNED.lock().unwrap_or_else(|e| e.into_inner());
        if !warned.iter().any(|name| name == family) {
            warned.push(family.to_owned());
            log::warn!(
                "the font {family:?} is not installed; using {}",
                hideterm_config::default_font_family()
            );
        }
        hideterm_config::default_font_family().to_owned()
    }

    /// Everything a terminal view of `profile` needs, in a window of
    /// `appearance`.
    pub fn view_settings(&self, profile: &str, appearance: WindowAppearance) -> ViewSettings {
        let settings = self.profile(profile);
        let mut font = font(self.font_family(&settings.font.family));
        if !settings.font.fallback.is_empty() {
            font.fallbacks = Some(FontFallbacks::from_fonts(settings.font.fallback.clone()));
        }
        if !settings.font.ligatures {
            font.features = FontFeatures::disable_ligatures();
        }
        let font_size = (settings.font.size + self.font_delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        ViewSettings {
            font,
            font_size: px(font_size),
            line_height: settings.font.line_height.max(0.5),
            padding: px(settings.window.padding.max(0.)),
            palette: self.theme(profile, appearance).to_palette(),
            opacity: settings.window.opacity.clamp(0., 1.),
            cursor_shape: match settings.cursor.shape {
                CursorStyle::Block => CursorShape::Block,
                CursorStyle::Bar => CursorShape::Bar,
                CursorStyle::Underline => CursorShape::Underline,
            },
            cursor_blink: settings.cursor.blink,
            cursor_smooth: settings.cursor.smooth,
            copy_on_select: settings.terminal.copy_on_select,
            smooth_scroll: settings.terminal.smooth_scroll,
            command_blocks: settings.terminal.command_blocks,
            option_as_meta: settings.terminal.option_as_meta,
            scrollback: settings.terminal.scrollback,
            notifications: settings.notifications.clone(),
            tabs: settings.tabs.clone(),
            editor: settings.terminal.editor.clone(),
            triggers: settings.triggers.clone(),
            replay_memory: settings.terminal.instant_replay_memory as usize * (1 << 20),
            background_image: settings
                .window
                .background_image
                .as_ref()
                .filter(|path| !path.as_os_str().is_empty())
                .map(|path| expand_home(path)),
            background_image_opacity: settings.window.background_image_opacity.clamp(0., 1.),
            background_image_fit: settings.window.background_image_fit,
        }
    }

    /// What a new pane of `profile` runs.
    pub fn spawn_options(&self, profile: &str) -> SpawnOptions {
        let terminal = &self.profile(profile).terminal;
        SpawnOptions {
            command: terminal.command.clone().filter(|argv| !argv.is_empty()),
            working_directory: terminal
                .working_directory
                .as_ref()
                .map(|dir| expand_home(dir)),
            env: terminal
                .env
                .iter()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect(),
            shell_integration: terminal
                .shell_integration
                .then(shell_integration_dir)
                .flatten(),
        }
    }

    /// The size, in cells, of new windows.
    pub fn window_cells(&self) -> (u16, u16) {
        let window = &self.config.settings().window;
        (window.columns.max(10), window.rows.max(3))
    }

    /// Whether new windows draw the tabs in the title bar: where the system
    /// lets a window draw its own (macOS and Windows).
    pub fn tabs_in_titlebar(&self) -> bool {
        (cfg!(target_os = "macos") || cfg!(target_os = "windows"))
            && self.config.settings().window.tabs_in_titlebar
    }

    /// The background of windows: opaque, see-through, blurred.
    pub fn window_background(&self) -> WindowBackgroundAppearance {
        let window = &self.config.settings().window;
        if window.opacity >= 1. {
            WindowBackgroundAppearance::Opaque
        } else if !window.blur || cfg!(target_os = "macos") {
            // macOS blurs with `blur_radius` instead (`macos::set_blur_radius`):
            // the system's vibrancy has a fixed radius so wide that what is
            // behind turns into one flat color.
            WindowBackgroundAppearance::Transparent
        } else if cfg!(target_os = "windows") {
            match window.blur_material {
                BlurMaterial::Acrylic => WindowBackgroundAppearance::Blurred,
                BlurMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
                BlurMaterial::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
            }
        } else {
            WindowBackgroundAppearance::Blurred
        }
    }

    /// How far macOS blurs what is behind windows; 0 for no blur.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn blur_radius(&self) -> u8 {
        let window = &self.config.settings().window;
        if window.opacity < 1. && window.blur {
            window.blur_radius.min(64)
        } else {
            0
        }
    }

    pub fn zoom(&mut self, points: f32) {
        let size = self.config.settings().font.size;
        self.font_delta =
            (self.font_delta + points).clamp(MIN_FONT_SIZE - size, MAX_FONT_SIZE - size);
    }
}

/// Settings resolved for one terminal view.
#[derive(Clone, Debug, PartialEq)]
pub struct ViewSettings {
    pub font: Font,
    pub font_size: Pixels,
    /// The line height, as a multiple of the font size.
    pub line_height: f32,
    pub padding: Pixels,
    pub palette: Palette,
    pub opacity: f32,
    pub cursor_shape: CursorShape,
    pub cursor_blink: bool,
    pub cursor_smooth: bool,
    pub copy_on_select: bool,
    pub smooth_scroll: bool,
    pub command_blocks: bool,
    pub option_as_meta: bool,
    pub scrollback: usize,
    pub notifications: NotificationSettings,
    pub tabs: hideterm_config::TabSettings,
    /// What opens clicked file paths; see `open_file::opener`.
    pub editor: Option<String>,
    pub triggers: Vec<TriggerSettings>,
    /// Bytes of output kept for instant replay.
    pub replay_memory: usize,
    /// A picture behind the text, how strongly it shows, and how it fills
    /// the pane.
    pub background_image: Option<PathBuf>,
    pub background_image_opacity: f32,
    pub background_image_fit: hideterm_config::ImageFit,
}

impl ViewSettings {
    /// The settings of `profile` for a window of `appearance`.
    pub fn of(profile: &str, appearance: WindowAppearance, cx: &App) -> Self {
        cx.global::<AppState>().view_settings(profile, appearance)
    }
}

/// `~/dir` → the home directory's `dir`.
fn expand_home(path: &std::path::Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => dirs::home_dir().map_or_else(|| path.to_owned(), |home| home.join(rest)),
        Err(_) => path.to_owned(),
    }
}
