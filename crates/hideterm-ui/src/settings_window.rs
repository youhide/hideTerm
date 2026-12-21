//! The settings window: every setting of a profile, the themes as a
//! gallery and the key bindings. Each change is written to `config.toml`
//! right away, keeping the file's comments, and every window follows it.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Entity, FocusHandle, FontWeight, Global, Hsla,
    IntoElement, KeystrokeEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathPromptOptions, Pixels, Render, SharedString, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowHandle, WindowOptions, canvas, div, font, prelude::*, px, size,
};
use hideterm_config::{
    BlurMaterial, ConfigFile, CursorStyle, DEFAULT_PROFILE, HotkeyWindowSettings, ImageFit,
    Setting, Settings, Theme, ThemeChoice,
};

use crate::app_state::AppState;
use crate::command_palette::fuzzy_score;
use crate::icons::{Icon, icon};
use crate::keys::{self, COMMANDS, UNBIND};
use crate::terminal_view::to_hsla;
use crate::text_field::{FieldColors, TextField, TextFieldEvent};

const SIDEBAR_WIDTH: f32 = 210.;
/// What the shortcut recorder records into for the hotkey window.
const HOTKEY: &str = "hotkey_window";
const CARD_WIDTH: f32 = 148.;
/// The range of the opacity slider.
const MIN_OPACITY: f32 = 0.3;
/// The choices for notifying when a command finishes, in seconds; 0 is off.
const COMMAND_FINISHED_CHOICES: [u32; 6] = [0, 5, 10, 30, 60, 300];
const SCROLLBACK_CHOICES: [usize; 5] = [1_000, 5_000, 10_000, 50_000, 100_000];
/// Megabytes per pane for instant replay; 0 is off.
const REPLAY_CHOICES: [u32; 5] = [0, 4, 8, 16, 64];
/// How strongly a background picture can show, in the settings window.
const PICTURE_STRENGTHS: [f32; 5] = [0.15, 0.3, 0.5, 0.75, 1.];
const PICTURE_FITS: [(ImageFit, &str); 4] = [
    (ImageFit::Cover, "cover"),
    (ImageFit::Contain, "contain"),
    (ImageFit::Stretch, "stretch"),
    (ImageFit::Center, "center"),
];
const SAMPLE: [&str; 3] = [
    "The quick brown fox jumps over the lazy dog",
    "0O 1lI |  -> => != === <= >=  {[( )]}",
    "λ ✓ ★ → … ç ã é ñ ü ß",
];

/// Opens the settings window, or brings it to the front if it is open.
pub fn open(cx: &mut App) {
    // After the event: asked from the settings window itself, GPUI holds
    // that window while it handles the event, and could not bring it
    // forward, so a second one opened.
    cx.defer(open_now);
}

fn open_now(cx: &mut App) {
    if let Some(handle) = cx.try_global::<OpenSettings>().map(|open| open.0)
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(None, size(px(880.), px(640.)), cx);
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("hideTerm Settings".into()),
                ..Default::default()
            }),
            window_min_size: Some(size(px(720.), px(480.))),
            app_id: Some("hideterm".into()),
            icon: crate::icon::window_icon(),
            ..Default::default()
        },
        |window, cx| cx.new(|cx| SettingsWindow::new(window, cx)),
    );
    cx.spawn(async move |cx| match handle.await {
        Ok(handle) => cx.update(|cx| cx.set_global(OpenSettings(handle))),
        Err(error) => log::error!("could not open the settings window: {error:#}"),
    })
    .detach();
}

/// The settings window, while it is open.
struct OpenSettings(WindowHandle<SettingsWindow>);

impl Global for OpenSettings {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Appearance,
    Text,
    Window,
    Cursor,
    Terminal,
    Tabs,
    Notifications,
    Keys,
    Hotkey,
    Updates,
}

impl Section {
    const ALL: [Self; 10] = [
        Self::Appearance,
        Self::Text,
        Self::Window,
        Self::Cursor,
        Self::Terminal,
        Self::Tabs,
        Self::Notifications,
        Self::Keys,
        Self::Hotkey,
        Self::Updates,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Text => "Text",
            Self::Window => "Window",
            Self::Cursor => "Cursor",
            Self::Terminal => "Terminal",
            Self::Tabs => "Tabs",
            Self::Notifications => "Notifications",
            Self::Keys => "Keys",
            Self::Hotkey => "Hotkey Window",
            Self::Updates => "Updates",
        }
    }

    /// The section's icon; Text shows "Aa" instead.
    fn icon(self) -> Option<Icon> {
        match self {
            Self::Appearance => Some(Icon::Appearance),
            Self::Text => None,
            Self::Window => Some(Icon::Window),
            Self::Cursor => Some(Icon::Cursor),
            Self::Terminal => Some(Icon::Terminal),
            Self::Tabs => Some(Icon::Tabs),
            Self::Notifications => Some(Icon::Bell),
            Self::Keys => Some(Icon::Keyboard),
            Self::Hotkey => Some(Icon::Hotkey),
            Self::Updates => Some(Icon::Refresh),
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Colors and the window's background.",
            Self::Text => "The font and how lines are spaced.",
            Self::Window => "Room around the text and the size of new windows.",
            Self::Cursor => "How the cursor looks until a program changes it.",
            Self::Terminal => "What runs in new tabs, and how text is kept and copied.",
            Self::Tabs => "What each tab is called, and what it shows of what runs in it.",
            Self::Notifications => {
                "The bell, and what to tell you about while you are looking elsewhere."
            }
            Self::Keys => "Click a shortcut, then press the keys you want for it.",
            Self::Hotkey => "A terminal that drops down from the top of the screen, from any app.",
            Self::Updates => "New versions of hideTerm, from its GitHub releases.",
        }
    }

    /// Whether the section's settings belong to a profile.
    fn per_profile(self) -> bool {
        !matches!(self, Self::Keys | Self::Hotkey | Self::Updates)
    }
}

/// The window's colors, from the default profile's theme.
#[derive(Clone, Copy)]
struct Colors {
    window: Hsla,
    sidebar: Hsla,
    card: Hsla,
    hover: Hsla,
    border: Hsla,
    text: Hsla,
    muted: Hsla,
    faint: Hsla,
    accent: Hsla,
    on_accent: Hsla,
    error: Hsla,
}

impl Colors {
    fn new(theme: &Theme) -> Self {
        let (bg, fg) = (theme.background, theme.foreground);
        // Icons in the accent color stay visible on any theme, and so do
        // the text and icons on it.
        let accent = theme.palette[4].readable_on(bg, 3.);
        let on_accent = accent.ink();
        let sidebar = bg.mix(fg, 0.045);
        Self {
            window: to_hsla(bg),
            sidebar: to_hsla(sidebar),
            card: to_hsla(bg.mix(fg, 0.06)),
            hover: to_hsla(bg.mix(fg, 0.11)),
            border: to_hsla(bg.mix(fg, 0.16)),
            text: to_hsla(fg),
            muted: to_hsla(bg.mix(fg, 0.62).readable_on(sidebar, 3.)),
            faint: to_hsla(bg.mix(fg, 0.38)),
            accent: to_hsla(accent),
            on_accent: to_hsla(on_accent),
            error: to_hsla(theme.palette[1]),
        }
    }

    fn field(&self) -> FieldColors {
        FieldColors {
            text: self.text,
            placeholder: self.faint,
            background: self.window,
            border: self.border,
            focus: self.accent,
        }
    }
}

pub struct SettingsWindow {
    section: Section,
    /// The profile being edited.
    profile: String,
    colors: Colors,
    focus_handle: FocusHandle,
    /// Why the last change could not be saved.
    problem: Option<String>,
    /// What the last shortcut change did to other commands.
    notice: Option<String>,

    /// Monospace fonts on this system, found the first time they are needed.
    fonts: Option<Vec<String>>,
    font_picker: bool,
    font_filter: Entity<TextField>,

    command_field: Entity<TextField>,
    directory_field: Entity<TextField>,
    editor_field: Entity<TextField>,
    tab_title_field: Entity<TextField>,
    key_filter: Entity<TextField>,
    /// The name field, while a profile is being added.
    new_profile: Option<Entity<TextField>>,

    /// The command whose shortcut is being recorded.
    recording: Option<&'static str>,
    _recorder: Option<Subscription>,

    /// The opacity while its slider is dragged; written when it is let go.
    dragged_opacity: Option<f32>,
    slider_bounds: Rc<Cell<Bounds<Pixels>>>,

    _subscriptions: Vec<Subscription>,
}

impl SettingsWindow {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let state = cx.global::<AppState>();
        let profile = state.default_profile();
        let colors = Colors::new(&state.theme(&profile, window.appearance()));
        let settings = state.config.profile(&profile).clone();
        let field = colors.field();

        let font_filter = cx.new(|cx| TextField::new("", "Search fonts", field, window, cx));
        let command_field = cx.new(|cx| {
            let text = command_text(&settings);
            TextField::new(&text, "Your login shell", field, window, cx)
        });
        let directory_field = cx.new(|cx| {
            let text = directory_text(&settings);
            TextField::new(&text, "~ (your home folder)", field, window, cx)
        });
        let editor_field = cx.new(|cx| {
            let text = editor_text(&settings);
            TextField::new(&text, "The app your system picks", field, window, cx)
        });
        let tab_title_field = cx.new(|cx| {
            let text = settings.tabs.title.clone();
            TextField::new(&text, "{title}", field, window, cx)
        });
        let key_filter = cx.new(|cx| TextField::new("", "Search commands", field, window, cx));

        let subscriptions = vec![
            cx.observe_global_in::<AppState>(window, |this, window, cx| this.refresh(window, cx)),
            cx.observe_window_appearance(window, |this, window, cx| this.refresh(window, cx)),
            cx.subscribe_in(&font_filter, window, |_, _, event, _, cx| {
                if matches!(event, TextFieldEvent::Edited) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&key_filter, window, |_, _, event, _, cx| {
                if matches!(event, TextFieldEvent::Edited) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(
                &command_field,
                window,
                |this, field, event, window, cx| match event {
                    TextFieldEvent::Confirmed => {
                        let argv = split_command(field.read(cx).text());
                        this.change(window, cx, |file, profile| {
                            if argv.is_empty() {
                                file.remove(profile, &["terminal", "command"]);
                            } else {
                                file.set(profile, &["terminal", "command"], Setting::Strings(argv));
                            }
                        });
                    }
                    TextFieldEvent::Cancelled => this.refresh_fields(true, window, cx),
                    TextFieldEvent::Edited => {}
                },
            ),
            cx.subscribe_in(
                &directory_field,
                window,
                |this, field, event, window, cx| match event {
                    TextFieldEvent::Confirmed => {
                        let dir = field.read(cx).text().trim().to_owned();
                        this.change(window, cx, |file, profile| {
                            if dir.is_empty() {
                                file.remove(profile, &["terminal", "working_directory"]);
                            } else {
                                file.set(
                                    profile,
                                    &["terminal", "working_directory"],
                                    Setting::String(dir),
                                );
                            }
                        });
                    }
                    TextFieldEvent::Cancelled => this.refresh_fields(true, window, cx),
                    TextFieldEvent::Edited => {}
                },
            ),
            cx.subscribe_in(
                &tab_title_field,
                window,
                |this, field, event, window, cx| match event {
                    TextFieldEvent::Confirmed => {
                        let title = field.read(cx).text().trim().to_owned();
                        this.change(window, cx, |file, profile| {
                            if title.is_empty() {
                                file.remove(profile, &["tabs", "title"]);
                            } else {
                                file.set(profile, &["tabs", "title"], Setting::String(title));
                            }
                        });
                    }
                    TextFieldEvent::Cancelled => this.refresh_fields(true, window, cx),
                    TextFieldEvent::Edited => {}
                },
            ),
            cx.subscribe_in(
                &editor_field,
                window,
                |this, field, event, window, cx| match event {
                    TextFieldEvent::Confirmed => {
                        let editor = field.read(cx).text().trim().to_owned();
                        this.change(window, cx, |file, profile| {
                            if editor.is_empty() {
                                file.remove(profile, &["terminal", "editor"]);
                            } else {
                                file.set(profile, &["terminal", "editor"], Setting::String(editor));
                            }
                        });
                    }
                    TextFieldEvent::Cancelled => this.refresh_fields(true, window, cx),
                    TextFieldEvent::Edited => {}
                },
            ),
        ];
        // The keys go to the window from the start, so Cmd-W closes it.
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        Self {
            section: Section::Appearance,
            profile,
            colors,
            focus_handle,
            problem: None,
            notice: None,
            fonts: None,
            font_picker: false,
            font_filter,
            command_field,
            directory_field,
            editor_field,
            tab_title_field,
            key_filter,
            new_profile: None,
            recording: None,
            _recorder: None,
            dragged_opacity: None,
            slider_bounds: Rc::default(),
            _subscriptions: subscriptions,
        }
    }

    /// Follows a reloaded configuration or a new system appearance.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = cx.global::<AppState>();
        if !state
            .config
            .profile_names()
            .contains(&self.profile.as_str())
        {
            self.profile = DEFAULT_PROFILE.to_owned();
        }
        self.colors = Colors::new(&state.theme(&state.default_profile(), window.appearance()));
        let field = self.colors.field();
        for entity in [
            &self.font_filter,
            &self.command_field,
            &self.directory_field,
            &self.editor_field,
            &self.tab_title_field,
            &self.key_filter,
        ]
        .into_iter()
        .chain(self.new_profile.as_ref())
        {
            entity.update(cx, |field_view, _| field_view.set_colors(field));
        }
        self.refresh_fields(false, window, cx);
        cx.notify();
    }

    /// Shows the profile's values in the text fields; `force` even in a
    /// field being edited.
    fn refresh_fields(&mut self, force: bool, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx
            .global::<AppState>()
            .config
            .profile(&self.profile)
            .clone();
        if force {
            window.blur(cx);
        }
        for (field, text) in [
            (&self.command_field, command_text(&settings)),
            (&self.directory_field, directory_text(&settings)),
            (&self.editor_field, editor_text(&settings)),
            (&self.tab_title_field, settings.tabs.title.clone()),
        ] {
            field.update(cx, |field, cx| field.set_text(&text, window, cx));
        }
    }

    // ----- Changes -----

    /// Changes the config file and reloads it. Changes to profile settings
    /// go to the profile being edited.
    fn change(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut ConfigFile, &str),
    ) {
        let Some(dir) = cx.global::<AppState>().config_dir.clone() else {
            self.problem = Some("This system has no place for a config file.".into());
            cx.notify();
            return;
        };
        let profile = self.profile.clone();
        let saved = ConfigFile::open(&dir).and_then(|mut file| {
            edit(&mut file, &profile);
            file.save()
        });
        match saved {
            Ok(()) => {
                self.problem = None;
                crate::reload_config(cx);
            }
            Err(error) => {
                log::error!("could not save the settings: {error:#}");
                self.problem = Some(format!("{error:#}"));
            }
        }
        cx.notify();
    }

    fn set(
        &mut self,
        key: &'static [&'static str],
        value: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(window, cx, |file, profile| file.set(profile, key, value));
    }

    fn reset(&mut self, key: &'static [&'static str], window: &mut Window, cx: &mut Context<Self>) {
        self.change(window, cx, |file, profile| file.remove(profile, key));
    }

    fn select_profile(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.profile = name.to_owned();
        self.font_picker = false;
        if !self.section.per_profile() {
            self.section = Section::Appearance;
        }
        self.refresh_fields(true, window, cx);
        cx.notify();
    }

    fn start_new_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.colors.field();
        let entity = cx.new(|cx| TextField::new("", "Profile name", field, window, cx));
        let subscription =
            cx.subscribe_in(
                &entity,
                window,
                |this, field, event, window, cx| match event {
                    TextFieldEvent::Confirmed => {
                        let name = field.read(cx).text().trim().to_owned();
                        this.new_profile = None;
                        let taken = cx
                            .global::<AppState>()
                            .config
                            .profile_names()
                            .iter()
                            .any(|existing| existing.eq_ignore_ascii_case(&name));
                        if !name.is_empty() && !taken {
                            this.change(window, cx, |file, _| file.add_profile(&name));
                            this.select_profile(&name, window, cx);
                        }
                        cx.notify();
                    }
                    TextFieldEvent::Cancelled => {
                        this.new_profile = None;
                        cx.notify();
                    }
                    TextFieldEvent::Edited => {}
                },
            );
        self._subscriptions.push(subscription);
        entity.update(cx, |field, cx| field.focus(window, cx));
        self.new_profile = Some(entity);
        cx.notify();
    }

    // ----- Shortcuts -----

    fn start_recording(
        &mut self,
        command: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        self.recording = Some(command);
        self.notice = None;
        let this = cx.entity().downgrade();
        let window_id = window.window_handle().window_id();
        self._recorder = Some(cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle().window_id() != window_id {
                return;
            }
            if let Some(this) = this.upgrade() {
                cx.stop_propagation();
                this.update(cx, |this, cx| this.record(event, window, cx));
            }
        }));
        cx.notify();
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        self.recording = None;
        self._recorder = None;
        cx.notify();
    }

    fn record(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(command) = self.recording else {
            return;
        };
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let plain = !(modifiers.platform || modifiers.control || modifiers.alt || modifiers.shift);
        if command == HOTKEY {
            self.record_hotkey(keystroke, plain, window, cx);
            return;
        }
        match keystroke.key.as_str() {
            // A modifier alone is not a shortcut.
            "shift" | "control" | "alt" | "platform" | "function" | "" => {}
            "escape" if plain => self.stop_recording(cx),
            "backspace" | "delete" if plain => {
                self.stop_recording(cx);
                self.change(window, cx, |file, _| set_shortcut(file, command, None));
                self.notice = Some(format!("{} has no shortcut now.", title_of(command)));
            }
            // A key alone, or with Shift, types text in the terminal.
            key if !(modifiers.platform || modifiers.control || modifiers.alt)
                && !is_function_key(key) =>
            {
                self.notice = Some("Shortcuts need Ctrl, Alt or Cmd, or an F key.".into());
                cx.notify();
            }
            _ => {
                let keys = keys::keystroke_text(keystroke);
                self.stop_recording(cx);
                let taken_by = keys::bound_keys(cx)
                    .into_iter()
                    .find(|(name, bound)| *name != command && bound.contains(&keys))
                    .map(|(name, _)| name);
                self.change(window, cx, |file, _| {
                    set_shortcut(file, command, Some(&keys))
                });
                self.notice = taken_by.map(|other| {
                    format!(
                        "{} was the shortcut for {}; now it runs {}.",
                        keys::pretty(&keys),
                        title_of(other),
                        title_of(command),
                    )
                });
            }
        }
    }

    /// Sets the hotkey window's shortcut from what was pressed.
    fn record_hotkey(
        &mut self,
        keystroke: &gpui::Keystroke,
        plain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match keystroke.key.as_str() {
            "shift" | "control" | "alt" | "platform" | "function" | "" => {}
            "escape" if plain => self.stop_recording(cx),
            "backspace" | "delete" if plain => {
                self.stop_recording(cx);
                self.reset_app(&["hotkey_window", "key"], window, cx);
                self.notice = Some("The hotkey window is off now.".into());
            }
            _ => {
                let keys = keys::keystroke_text(keystroke);
                match crate::hotkey::parse(&keys) {
                    Ok(_) => {
                        self.stop_recording(cx);
                        self.notice = None;
                        self.set_app(&["hotkey_window", "key"], Setting::String(keys), window, cx);
                    }
                    Err(_) => {
                        self.notice = Some("Shortcuts need Ctrl, Alt or Cmd, or an F key.".into());
                        cx.notify();
                    }
                }
            }
        }
    }

    /// Changes a setting that belongs to no profile.
    fn set_app(
        &mut self,
        key: &'static [&'static str],
        value: Setting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(window, cx, |file, _| file.set(DEFAULT_PROFILE, key, value));
    }

    fn reset_app(
        &mut self,
        key: &'static [&'static str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change(window, cx, |file, _| file.remove(DEFAULT_PROFILE, key));
    }

    fn render_updates(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = self.colors;
        let check = cx.global::<AppState>().config.updates.check;
        let defaults = hideterm_config::UpdateSettings::default();
        vec![
            row(
                "Version",
                Some("The one running now."),
                div()
                    .text_sm()
                    .child(format!("hideTerm {}", crate::update::current_version()))
                    .into_any_element(),
                None::<fn(&ClickEvent, &mut Window, &mut App)>,
                colors,
            ),
            row(
                "Check for updates",
                Some(
                    "Look for a new version at start, every hour and when the computer wakes; when there is one, a notice offers to install it.",
                ),
                toggle(
                    "updates-check",
                    check,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set_app(&["updates", "check"], Setting::Bool(*on), window, cx);
                    }),
                )
                .into_any_element(),
                (check != defaults.check).then(|| {
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.reset_app(&["updates", "check"], window, cx);
                    })
                }),
                colors,
            ),
            row(
                "Look now",
                Some("The answer shows in the terminal windows."),
                button("updates-check-now", "Check for Updates", colors)
                    .on_click(|_, _, cx| crate::update::check_now(cx))
                    .into_any_element(),
                None::<fn(&ClickEvent, &mut Window, &mut App)>,
                colors,
            ),
            row(
                "Release notes",
                Some("Every version and what changed in it."),
                button("updates-releases", "Open Releases", colors)
                    .on_click(|_, _, cx| cx.open_url(crate::update::RELEASES_PAGE))
                    .into_any_element(),
                None::<fn(&ClickEvent, &mut Window, &mut App)>,
                colors,
            ),
        ]
    }

    fn render_hotkey(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = self.colors;
        let state = cx.global::<AppState>();
        let settings = state.config.hotkey_window.clone();
        let defaults = HotkeyWindowSettings::default();
        let profiles: Vec<String> = state
            .config
            .profile_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let recording = self.recording == Some(HOTKEY);

        let shortcut = if recording {
            div()
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(colors.accent)
                .text_xs()
                .text_color(colors.on_accent)
                .child("Press keys…  Esc cancels, ⌫ turns it off")
                .into_any_element()
        } else {
            match &settings.key {
                Some(key) => key_chip(&keys::pretty(key), colors).into_any_element(),
                None => button("set-hotkey", "Set Shortcut…", colors).into_any_element(),
            }
        };
        let shortcut = div()
            .id("hotkey-shortcut")
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                if this.recording == Some(HOTKEY) {
                    this.stop_recording(cx);
                } else {
                    this.start_recording(HOTKEY, window, cx);
                }
            }))
            .child(shortcut)
            .into_any_element();

        let mut out: Vec<AnyElement> = Vec::new();
        if !crate::hotkey::available(cx) {
            out.push(notice_box(
                "This system offers no global shortcuts to hideTerm, so the hotkey window \
                 cannot be called up. On Linux they need X11; Wayland is not supported yet.",
                colors,
            ));
        }
        if let Some(notice) = &self.notice {
            out.push(notice_box(notice, colors));
        }
        let percent = (settings.height * 100.).round();
        out.extend([
            row(
                "Shortcut",
                Some("Shows the hotkey window, and hides it again. Click to change."),
                shortcut,
                settings.key.is_some().then(|| {
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.reset_app(&["hotkey_window", "key"], window, cx);
                    })
                }),
                colors,
            ),
            row(
                "Height",
                Some("How much of the screen it covers."),
                stepper(
                    "hotkey-height",
                    format!("{percent}%"),
                    colors,
                    self.app_step_listener(&["hotkey_window", "height"], percent, -5., cx),
                    self.app_step_listener(&["hotkey_window", "height"], percent, 5., cx),
                )
                .into_any_element(),
                ((settings.height - defaults.height).abs() > 0.001).then(|| {
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.reset_app(&["hotkey_window", "height"], window, cx);
                    })
                }),
                colors,
            ),
            row(
                "Hide when you click elsewhere",
                Some("Otherwise it stays until you press the shortcut again."),
                toggle(
                    "hotkey-autohide",
                    settings.hide_on_focus_loss,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set_app(
                            &["hotkey_window", "hide_on_focus_loss"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (settings.hide_on_focus_loss != defaults.hide_on_focus_loss).then(|| {
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.reset_app(&["hotkey_window", "hide_on_focus_loss"], window, cx);
                    })
                }),
                colors,
            ),
        ]);
        let current = settings
            .profile
            .as_deref()
            .and_then(|name| profiles.iter().position(|p| p == name))
            .unwrap_or(0);
        let labels: Vec<&str> = profiles.iter().map(String::as_str).collect();
        let names = profiles.clone();
        out.push(row(
            "Profile",
            Some("The profile its tabs open with."),
            segmented(
                "hotkey-profile",
                &labels,
                Some(current),
                colors,
                cx.listener(move |this, index: &usize, window, cx| {
                    let name = names[*index].clone();
                    this.set_app(
                        &["hotkey_window", "profile"],
                        Setting::String(name),
                        window,
                        cx,
                    );
                }),
            )
            .into_any_element(),
            settings.profile.is_some().then(|| {
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.reset_app(&["hotkey_window", "profile"], window, cx);
                })
            }),
            colors,
        ));
        out
    }

    /// A stepper's listener for the hotkey window's height, in percent.
    fn app_step_listener(
        &self,
        key: &'static [&'static str],
        percent: f32,
        step: f32,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            let next = (((percent + step) / 5.).round() * 5.).clamp(15., 100.);
            this.set_app(key, Setting::Float(f64::from(next / 100.)), window, cx);
        })
    }

    // ----- Rendering -----

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors;
        let state = cx.global::<AppState>();
        let default_profile = state.default_profile();
        let profiles: Vec<String> = state
            .config
            .profile_names()
            .into_iter()
            .map(str::to_owned)
            .collect();

        let sections = Section::ALL.map(|section| {
            let selected = section == self.section;
            div()
                .id(("section", section as usize))
                .flex()
                .items_center()
                .gap_2p5()
                .px_2p5()
                .h(px(32.))
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .when(selected, |row| {
                    row.bg(colors.accent).text_color(colors.on_accent)
                })
                .when(!selected, |row| {
                    row.text_color(colors.text)
                        .hover(|row| row.bg(colors.hover))
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.section = section;
                    this.notice = None;
                    this.font_picker = false;
                    this.stop_recording(cx);
                }))
                .child(
                    div()
                        .w(px(20.))
                        .flex()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .when(!selected, |icon| icon.text_color(colors.muted))
                        .child(match section.icon() {
                            Some(glyph) => icon(
                                glyph,
                                px(14.),
                                if selected {
                                    colors.on_accent
                                } else {
                                    colors.muted
                                },
                            )
                            .into_any_element(),
                            None => "Aa".into_any_element(),
                        }),
                )
                .child(section.title())
        });

        let profile_rows = profiles.into_iter().enumerate().map(|(i, name)| {
            let selected = name == self.profile && self.section.per_profile();
            let is_default = name == default_profile;
            let target = name.clone();
            div()
                .id(("profile", i))
                .flex()
                .items_center()
                .justify_between()
                .px_2p5()
                .h(px(30.))
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .text_color(colors.text)
                .when(selected, |row| row.bg(colors.hover))
                .when(!selected, |row| row.hover(|row| row.bg(colors.card)))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.select_profile(&target, window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(8.))
                                .rounded_full()
                                .when(selected, |dot| dot.bg(colors.accent))
                                .when(!selected, |dot| dot.border_1().border_color(colors.faint)),
                        )
                        .child(name),
                )
                .when(is_default, |row| {
                    row.child(div().text_xs().text_color(colors.muted).child("default"))
                })
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .bg(colors.sidebar)
            .border_r_1()
            .border_color(colors.border)
            .child(
                div()
                    .px_4()
                    .pt_5()
                    .pb_4()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .size(px(26.))
                            .rounded_md()
                            .bg(colors.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .text_color(colors.on_accent)
                            .child(icon(Icon::Terminal, px(14.), colors.on_accent)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.text)
                                    .child("hideTerm"),
                            )
                            .child(div().text_xs().text_color(colors.muted).child("Settings")),
                    ),
            )
            .child(div().flex().flex_col().gap_0p5().px_2().children(sections))
            .child(
                div()
                    .id("profiles")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .px_2()
                    .pt_5()
                    .child(caption("PROFILES", colors).px_2p5().pb_1())
                    .children(profile_rows)
                    .child(match self.new_profile.clone() {
                        Some(field) => div().px_1().py_1().child(field).into_any_element(),
                        None => div()
                            .id("new-profile")
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_2p5()
                            .h(px(30.))
                            .rounded_md()
                            .cursor_pointer()
                            .text_sm()
                            .text_color(colors.muted)
                            .hover(|row| row.bg(colors.card).text_color(colors.text))
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.start_new_profile(window, cx);
                            }))
                            .child("+  New Profile")
                            .into_any_element(),
                    }),
            )
            .child(
                div().p_3().border_t_1().border_color(colors.border).child(
                    div()
                        .id("open-file")
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(30.))
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .cursor_pointer()
                        .text_xs()
                        .text_color(colors.muted)
                        .hover(|button| button.bg(colors.hover).text_color(colors.text))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(keys::OpenConfig), cx);
                        })
                        .child("Edit config.toml…"),
                ),
            )
    }

    fn render_header(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors;
        let section = self.section;
        let state = cx.global::<AppState>();
        let default_profile = state.default_profile();
        let profile = self.profile.clone();
        let editable_profile = section.per_profile() && profile != DEFAULT_PROFILE;
        let is_default = profile == default_profile;

        div()
            .flex()
            .items_start()
            .justify_between()
            .gap_4()
            .px_8()
            .pt_6()
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.text)
                                    .child(section.title()),
                            )
                            .when(section.per_profile(), |title| {
                                title.child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_full()
                                        .bg(colors.card)
                                        .border_1()
                                        .border_color(colors.border)
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child(format!("Profile: {profile}")),
                                )
                            })
                            .when(!section.per_profile(), |title| {
                                title.child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted)
                                        .child("Shared by all profiles"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.muted)
                            .child(section.subtitle()),
                    ),
            )
            .when(editable_profile, |header| {
                let target = profile.clone();
                header.child(
                    div()
                        .flex()
                        .gap_2()
                        .flex_none()
                        .when(!is_default, |buttons| {
                            buttons.child(
                                button("use-profile", "Use for New Tabs", colors).on_click(
                                    cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        let name = target.clone();
                                        this.change(window, cx, |file, _| {
                                            file.set(
                                                DEFAULT_PROFILE,
                                                &["default_profile"],
                                                Setting::String(name),
                                            );
                                        });
                                    }),
                                ),
                            )
                        })
                        .child(
                            button("delete-profile", "Delete Profile", colors)
                                .text_color(colors.error)
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    let name = this.profile.clone();
                                    this.change(window, cx, |file, _| file.remove_profile(&name));
                                    this.select_profile(DEFAULT_PROFILE, window, cx);
                                })),
                        ),
                )
            })
    }

    fn render_problem(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let colors = self.colors;
        let message = self
            .problem
            .clone()
            .or_else(|| cx.global::<AppState>().error.clone())?;
        Some(
            div()
                .mx_8()
                .mb_4()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(colors.error)
                .bg(colors.error.opacity(0.12))
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .min_w_0()
                        .text_sm()
                        .text_color(colors.text)
                        .child(format!("The settings file has a problem: {message}")),
                )
                .child(
                    button("fix-file", "Open File", colors).on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(keys::OpenConfig), cx);
                    }),
                ),
        )
    }

    fn render_appearance(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let state = cx.global::<AppState>();
        let themes: Vec<(String, Theme)> = state
            .config
            .theme_names()
            .into_iter()
            .filter_map(|name| Some((name.clone(), state.config.theme(&name)?)))
            .collect();
        let follows_system = matches!(s.theme, ThemeChoice::ByAppearance { .. });

        let mode = segmented(
            "theme-mode",
            &["Match System", "Always the Same"],
            Some(if follows_system { 0 } else { 1 }),
            colors,
            cx.listener({
                let choice = s.theme.clone();
                let themes = themes.clone();
                move |this, index: &usize, window, cx| {
                    let is_light = |name: &str| {
                        themes
                            .iter()
                            .find(|(n, _)| n == name)
                            .is_some_and(|(_, theme)| theme.is_light())
                    };
                    let value = match (&choice, *index) {
                        (ThemeChoice::Named(name), 0) => Setting::ThemePair {
                            light: if is_light(name) {
                                name.clone()
                            } else {
                                "Alucard".into()
                            },
                            dark: if is_light(name) {
                                "Dracula".into()
                            } else {
                                name.clone()
                            },
                        },
                        (ThemeChoice::ByAppearance { dark, .. }, 1) => {
                            Setting::String(dark.clone())
                        }
                        _ => return,
                    };
                    this.set(&["theme"], value, window, cx);
                }
            }),
        );

        let mut out = vec![row(
            "Theme",
            Some("Follow the system's light and dark mode, or keep one theme."),
            mode.into_any_element(),
            (s.theme != base.theme).then(|| self.reset_listener(&["theme"], cx)),
            colors,
        )];

        let galleries: Vec<(&str, Option<bool>, String)> = match &s.theme {
            ThemeChoice::ByAppearance { light, dark } => vec![
                ("Dark mode", Some(false), dark.clone()),
                ("Light mode", Some(true), light.clone()),
            ],
            ThemeChoice::Named(name) => vec![("Theme", None, name.clone())],
        };
        for (title, light_slot, selected) in galleries {
            let cards = themes
                .iter()
                .filter(|(name, theme)| {
                    light_slot.is_none_or(|light| theme.is_light() == light)
                        || name.eq_ignore_ascii_case(&selected)
                })
                .map(|(name, theme)| {
                    let chosen = name.eq_ignore_ascii_case(&selected);
                    let name = name.clone();
                    let choice = s.theme.clone();
                    theme_card(name.clone(), theme, chosen, colors).on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            let value = match (&choice, light_slot) {
                                (ThemeChoice::ByAppearance { dark, .. }, Some(true)) => {
                                    Setting::ThemePair {
                                        light: name.clone(),
                                        dark: dark.clone(),
                                    }
                                }
                                (ThemeChoice::ByAppearance { light, .. }, Some(false)) => {
                                    Setting::ThemePair {
                                        light: light.clone(),
                                        dark: name.clone(),
                                    }
                                }
                                _ => Setting::String(name.clone()),
                            };
                            this.set(&["theme"], value, window, cx);
                        },
                    ))
                });
            out.push(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .py_3()
                    .child(caption(&title.to_uppercase(), colors))
                    .child(div().flex().flex_wrap().gap_3().children(cards))
                    .into_any_element(),
            );
        }

        let opacity = self
            .dragged_opacity
            .unwrap_or(s.window.opacity)
            .clamp(MIN_OPACITY, 1.);
        out.push(row(
            "Background opacity",
            Some("See through the window. Text stays solid."),
            self.slider(opacity, cx).into_any_element(),
            (s.window.opacity != base.window.opacity)
                .then(|| self.reset_listener(&["window", "opacity"], cx)),
            colors,
        ));
        out.push(row(
            "Blur behind the window",
            Some("Blurs what shows through a translucent background, where the system can."),
            toggle(
                "blur",
                s.window.blur,
                colors,
                cx.listener(|this, on: &bool, window, cx| {
                    this.set(&["window", "blur"], Setting::Bool(*on), window, cx);
                }),
            )
            .into_any_element(),
            (s.window.blur != base.window.blur)
                .then(|| self.reset_listener(&["window", "blur"], cx)),
            colors,
        ));
        if cfg!(target_os = "macos") && s.window.blur {
            let radius = i64::from(s.window.blur_radius);
            out.push(row(
                "Blur radius",
                Some("How far the blur spreads. Lower shows more of what is behind."),
                stepper(
                    "blur-radius",
                    s.window.blur_radius.to_string(),
                    colors,
                    self.int_step_listener(&["window", "blur_radius"], radius, -1, 0, 64, cx),
                    self.int_step_listener(&["window", "blur_radius"], radius, 1, 0, 64, cx),
                )
                .into_any_element(),
                (s.window.blur_radius != base.window.blur_radius)
                    .then(|| self.reset_listener(&["window", "blur_radius"], cx)),
                colors,
            ));
        }
        if cfg!(target_os = "windows") && s.window.blur {
            const MATERIALS: [(BlurMaterial, &str); 3] = [
                (BlurMaterial::Acrylic, "acrylic"),
                (BlurMaterial::Mica, "mica"),
                (BlurMaterial::MicaAlt, "mica_alt"),
            ];
            out.push(row(
                "Blur material",
                Some("Mica, tinted by the desktop picture, needs Windows 11."),
                segmented(
                    "blur-material",
                    &["Acrylic", "Mica", "Mica Alt"],
                    MATERIALS
                        .iter()
                        .position(|(material, _)| *material == s.window.blur_material),
                    colors,
                    cx.listener(|this, index: &usize, window, cx| {
                        this.set(
                            &["window", "blur_material"],
                            Setting::String(MATERIALS[*index].1.to_owned()),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.window.blur_material != base.window.blur_material)
                    .then(|| self.reset_listener(&["window", "blur_material"], cx)),
                colors,
            ));
        }
        out.extend(self.render_picture(s, base, cx));
        out
    }

    /// The background picture: which, how strongly it shows, how it fits.
    fn render_picture(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let picture = s
            .window
            .background_image
            .as_ref()
            .filter(|path| !path.as_os_str().is_empty());
        let name = picture.map_or_else(
            || "None".to_owned(),
            |path| {
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                )
            },
        );
        let choose = button("choose-picture", "Choose…", colors).on_click(cx.listener(
            |_, _: &ClickEvent, window, cx| {
                let chosen = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Use as Background".into()),
                });
                cx.spawn_in(window, async move |this, cx| {
                    let Ok(Ok(Some(paths))) = chosen.await else {
                        return;
                    };
                    let Some(path) = paths.into_iter().next() else {
                        return;
                    };
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.set(
                            &["window", "background_image"],
                            Setting::String(path.display().to_string()),
                            window,
                            cx,
                        );
                    });
                })
                .detach();
            },
        ));
        let mut out = vec![row(
            "Background picture",
            Some("A picture behind the text, in every pane."),
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .max_w(px(220.))
                        .truncate()
                        .text_sm()
                        .text_color(if picture.is_some() {
                            colors.text
                        } else {
                            colors.muted
                        })
                        .child(name),
                )
                .child(choose)
                .into_any_element(),
            (s.window.background_image != base.window.background_image)
                .then(|| self.reset_listener(&["window", "background_image"], cx)),
            colors,
        )];
        if picture.is_none() {
            return out;
        }
        out.push(row(
            "Picture strength",
            Some("How much the picture shows through the theme's background."),
            segmented(
                "picture-strength",
                &["15%", "30%", "50%", "75%", "100%"],
                PICTURE_STRENGTHS
                    .iter()
                    .position(|&v| (v - s.window.background_image_opacity).abs() < 0.01),
                colors,
                cx.listener(|this, index: &usize, window, cx| {
                    this.set(
                        &["window", "background_image_opacity"],
                        Setting::Float(f64::from(PICTURE_STRENGTHS[*index])),
                        window,
                        cx,
                    );
                }),
            )
            .into_any_element(),
            (s.window.background_image_opacity != base.window.background_image_opacity)
                .then(|| self.reset_listener(&["window", "background_image_opacity"], cx)),
            colors,
        ));
        out.push(row(
            "Picture fit",
            Some("Cover fills the pane, Contain shows all of the picture."),
            segmented(
                "picture-fit",
                &["Cover", "Contain", "Stretch", "Center"],
                PICTURE_FITS
                    .iter()
                    .position(|(fit, _)| *fit == s.window.background_image_fit),
                colors,
                cx.listener(|this, index: &usize, window, cx| {
                    this.set(
                        &["window", "background_image_fit"],
                        Setting::String(PICTURE_FITS[*index].1.to_owned()),
                        window,
                        cx,
                    );
                }),
            )
            .into_any_element(),
            (s.window.background_image_fit != base.window.background_image_fit)
                .then(|| self.reset_listener(&["window", "background_image_fit"], cx)),
            colors,
        ));
        out
    }

    fn render_text(
        &mut self,
        s: &Settings,
        base: &Settings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let family = s.font.family.clone();

        let font_button = div()
            .id("font-family")
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .w(px(260.))
            .h(px(32.))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(if self.font_picker {
                colors.accent
            } else {
                colors.border
            })
            .bg(colors.window)
            .cursor_pointer()
            .hover(|button| button.bg(colors.hover))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.font_picker = !this.font_picker;
                if this.font_picker {
                    this.font_filter
                        .update(cx, |field, cx| field.focus(window, cx));
                }
                cx.notify();
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(colors.text)
                    .font_family(SharedString::from(family.clone()))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(family.clone()),
            )
            .child(div().text_xs().text_color(colors.muted).child(icon(
                if self.font_picker {
                    Icon::ChevronUp
                } else {
                    Icon::ChevronDown
                },
                px(12.),
                colors.muted,
            )));

        let mut out = vec![row(
            "Font",
            Some("Monospace fonts installed on this computer."),
            font_button.into_any_element(),
            (s.font.family != base.font.family)
                .then(|| self.reset_listener(&["font", "family"], cx)),
            colors,
        )];
        if self.font_picker {
            out.push(self.font_picker(&family, cx).into_any_element());
        }

        out.push(row(
            "Size",
            None,
            stepper(
                "font-size",
                format!("{} pt", trim_number(s.font.size)),
                colors,
                self.step_listener(&["font", "size"], s.font.size, -1., 6., 72., cx),
                self.step_listener(&["font", "size"], s.font.size, 1., 6., 72., cx),
            )
            .into_any_element(),
            (s.font.size != base.font.size).then(|| self.reset_listener(&["font", "size"], cx)),
            colors,
        ));
        out.push(row(
            "Line height",
            Some("Space between lines, as a multiple of the font size."),
            stepper(
                "line-height",
                format!("{:.2}×", s.font.line_height),
                colors,
                self.step_listener(
                    &["font", "line_height"],
                    s.font.line_height,
                    -0.05,
                    0.8,
                    2.5,
                    cx,
                ),
                self.step_listener(
                    &["font", "line_height"],
                    s.font.line_height,
                    0.05,
                    0.8,
                    2.5,
                    cx,
                ),
            )
            .into_any_element(),
            (s.font.line_height != base.font.line_height)
                .then(|| self.reset_listener(&["font", "line_height"], cx)),
            colors,
        ));
        out.push(row(
            "Ligatures",
            Some("Draw -> and != as single symbols, when the font has them."),
            toggle(
                "ligatures",
                s.font.ligatures,
                colors,
                cx.listener(|this, on: &bool, window, cx| {
                    this.set(&["font", "ligatures"], Setting::Bool(*on), window, cx);
                }),
            )
            .into_any_element(),
            (s.font.ligatures != base.font.ligatures)
                .then(|| self.reset_listener(&["font", "ligatures"], cx)),
            colors,
        ));
        out.push(self.preview(s, window.appearance(), cx).into_any_element());
        out
    }

    /// A sample of text in the profile's font and colors.
    fn preview(
        &self,
        s: &Settings,
        appearance: gpui::WindowAppearance,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let state = cx.global::<AppState>();
        let view = state.view_settings(&self.profile, appearance);
        let palette = &view.palette;
        let colors = self.colors;
        let size = px(s.font.size);
        let line_height = size * s.font.line_height.max(0.5);
        let mut font = view.font.clone();
        font.weight = FontWeight::NORMAL;
        let prompt = div()
            .flex()
            .child(
                div()
                    .text_color(to_hsla(palette.colors[2]))
                    .child("~/projects"),
            )
            .child(div().text_color(to_hsla(palette.colors[5])).child(" ❯ "))
            .child(
                div()
                    .text_color(to_hsla(palette.foreground))
                    .child("ls --color"),
            );
        let listing = div()
            .flex()
            .gap(size)
            .child(div().text_color(to_hsla(palette.colors[4])).child("src/"))
            .child(
                div()
                    .text_color(to_hsla(palette.colors[2]))
                    .child("build.sh"),
            )
            .child(
                div()
                    .text_color(to_hsla(palette.foreground))
                    .child("README.md"),
            )
            .child(
                div()
                    .text_color(to_hsla(palette.colors[3]))
                    .child("Cargo.toml"),
            );
        div()
            .mt_4()
            .p(px(s.window.padding.clamp(8., 24.)))
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(to_hsla(palette.background))
            .font(font)
            .text_size(size)
            .line_height(line_height)
            .overflow_hidden()
            .child(prompt)
            .child(listing)
            .children(SAMPLE.map(|line| div().text_color(to_hsla(palette.foreground)).child(line)))
            .child(
                div()
                    .flex()
                    .child(
                        div()
                            .text_color(to_hsla(palette.colors[2]))
                            .child("~/projects"),
                    )
                    .child(div().text_color(to_hsla(palette.colors[5])).child(" ❯ "))
                    .child(
                        div()
                            .w(size * 0.6)
                            .h(line_height)
                            .bg(to_hsla(palette.cursor)),
                    ),
            )
    }

    fn font_picker(&mut self, current: &str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors;
        let fonts = self
            .fonts
            .get_or_insert_with(|| monospace_fonts(cx))
            .clone();
        let query = self.font_filter.read(cx).text().to_owned();
        let mut matches: Vec<(i32, String)> = fonts
            .into_iter()
            .filter_map(|name| Some((fuzzy_score(&query, &name)?, name)))
            .collect();
        if !query.is_empty() {
            matches.sort_by_key(|(score, _)| -score);
        }
        let empty = matches.is_empty();
        let rows = matches.into_iter().enumerate().map(|(i, (_, name))| {
            let chosen = name == current;
            let target = name.clone();
            div()
                .id(("font", i))
                .flex()
                .items_center()
                .justify_between()
                .px_3()
                .h(px(34.))
                .rounded_md()
                .cursor_pointer()
                .when(chosen, |row| row.bg(colors.hover))
                .hover(|row| row.bg(colors.hover))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.font_picker = false;
                    this.set(
                        &["font", "family"],
                        Setting::String(target.clone()),
                        window,
                        cx,
                    );
                }))
                .child(
                    div()
                        .text_color(colors.text)
                        .font_family(SharedString::from(name.clone()))
                        .child(name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .text_color(colors.muted)
                                .font_family(SharedString::from(name))
                                .child("0O1lI -> {}"),
                        )
                        .when(chosen, |row| {
                            row.child(icon(Icon::Check, px(14.), colors.accent))
                        }),
                )
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .mb_2()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.card)
            .child(self.font_filter.clone())
            .child(
                div()
                    .id("font-list")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(rows)
                    .when(empty, |list| {
                        list.child(
                            div()
                                .p_3()
                                .text_sm()
                                .text_color(colors.muted)
                                .child("No font matches"),
                        )
                    }),
            )
    }

    fn render_window(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let mut out = vec![
            row(
                "Padding",
                Some("Room between the text and the window's edges."),
                stepper(
                    "padding",
                    format!("{} px", trim_number(s.window.padding)),
                    colors,
                    self.step_listener(&["window", "padding"], s.window.padding, -2., 0., 64., cx),
                    self.step_listener(&["window", "padding"], s.window.padding, 2., 0., 64., cx),
                )
                .into_any_element(),
                (s.window.padding != base.window.padding)
                    .then(|| self.reset_listener(&["window", "padding"], cx)),
                colors,
            ),
            row(
                "Columns",
                Some("The width of new windows, in characters."),
                stepper(
                    "columns",
                    s.window.columns.to_string(),
                    colors,
                    self.int_step_listener(
                        &["window", "columns"],
                        s.window.columns.into(),
                        -10,
                        20,
                        500,
                        cx,
                    ),
                    self.int_step_listener(
                        &["window", "columns"],
                        s.window.columns.into(),
                        10,
                        20,
                        500,
                        cx,
                    ),
                )
                .into_any_element(),
                (s.window.columns != base.window.columns)
                    .then(|| self.reset_listener(&["window", "columns"], cx)),
                colors,
            ),
            row(
                "Rows",
                Some("The height of new windows, in lines."),
                stepper(
                    "rows",
                    s.window.rows.to_string(),
                    colors,
                    self.int_step_listener(
                        &["window", "rows"],
                        s.window.rows.into(),
                        -2,
                        5,
                        200,
                        cx,
                    ),
                    self.int_step_listener(
                        &["window", "rows"],
                        s.window.rows.into(),
                        2,
                        5,
                        200,
                        cx,
                    ),
                )
                .into_any_element(),
                (s.window.rows != base.window.rows)
                    .then(|| self.reset_listener(&["window", "rows"], cx)),
                colors,
            ),
        ];
        if cfg!(any(target_os = "macos", target_os = "windows")) {
            out.push(row(
                "Tabs in the title bar",
                Some("Tabs take the title bar's place, as in iTerm2. For new windows."),
                toggle(
                    "tabs-in-titlebar",
                    s.window.tabs_in_titlebar,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["window", "tabs_in_titlebar"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.window.tabs_in_titlebar != base.window.tabs_in_titlebar)
                    .then(|| self.reset_listener(&["window", "tabs_in_titlebar"], cx)),
                colors,
            ));
        }
        out
    }

    fn render_cursor(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let shapes = [
            (CursorStyle::Block, "Block", "block"),
            (CursorStyle::Bar, "Bar", "bar"),
            (CursorStyle::Underline, "Underline", "underline"),
        ];
        let cards = shapes
            .into_iter()
            .enumerate()
            .map(|(i, (shape, title, value))| {
                let chosen = s.cursor.shape == shape;
                div()
                    .id(("cursor-shape", i))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .w(px(112.))
                    .py_3()
                    .rounded_lg()
                    .border_2()
                    .border_color(if chosen { colors.accent } else { colors.border })
                    .bg(colors.card)
                    .cursor_pointer()
                    .hover(|card| card.bg(colors.hover))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.set(
                            &["cursor", "shape"],
                            Setting::String(value.into()),
                            window,
                            cx,
                        );
                    }))
                    .child(cursor_sample(shape, colors))
                    .child(
                        div()
                            .text_sm()
                            .text_color(if chosen { colors.text } else { colors.muted })
                            .child(title),
                    )
            });
        vec![
            row(
                "Shape",
                None,
                div().flex().gap_3().children(cards).into_any_element(),
                (s.cursor.shape != base.cursor.shape)
                    .then(|| self.reset_listener(&["cursor", "shape"], cx)),
                colors,
            ),
            row(
                "Blink",
                None,
                toggle(
                    "blink",
                    s.cursor.blink,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(&["cursor", "blink"], Setting::Bool(*on), window, cx);
                    }),
                )
                .into_any_element(),
                (s.cursor.blink != base.cursor.blink)
                    .then(|| self.reset_listener(&["cursor", "blink"], cx)),
                colors,
            ),
            row(
                "Glide",
                Some("The cursor slides to where it goes instead of jumping."),
                toggle(
                    "cursor-smooth",
                    s.cursor.smooth,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(&["cursor", "smooth"], Setting::Bool(*on), window, cx);
                    }),
                )
                .into_any_element(),
                (s.cursor.smooth != base.cursor.smooth)
                    .then(|| self.reset_listener(&["cursor", "smooth"], cx)),
                colors,
            ),
        ]
    }

    fn render_tabs(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let t = &s.tabs;
        let defaults = &base.tabs;
        let selected = TAB_TITLES
            .iter()
            .position(|(_, template)| *template == t.title);
        let labels: Vec<&str> = TAB_TITLES.iter().map(|(label, _)| *label).collect();
        let toggle_row = |title: &str,
                          description: &str,
                          id: &'static str,
                          key: &'static [&'static str],
                          on: bool,
                          default: bool,
                          this: &Self,
                          cx: &mut Context<Self>| {
            row(
                title,
                Some(description),
                toggle(
                    id,
                    on,
                    colors,
                    cx.listener(move |this, on: &bool, window, cx| {
                        this.set(key, Setting::Bool(*on), window, cx);
                    }),
                )
                .into_any_element(),
                (on != default).then(|| this.reset_listener(key, cx)),
                colors,
            )
        };
        vec![
            caption("NAME", colors).into_any_element(),
            row(
                "Tabs are called",
                Some("Double-click a tab to give it a name of its own."),
                segmented(
                    "tab-title",
                    &labels,
                    selected,
                    colors,
                    cx.listener(|this, index: &usize, window, cx| {
                        let template = TAB_TITLES[*index].1.to_owned();
                        this.set(&["tabs", "title"], Setting::String(template), window, cx);
                    }),
                )
                .into_any_element(),
                (t.title != defaults.title).then(|| self.reset_listener(&["tabs", "title"], cx)),
                colors,
            ),
            row(
                "Template",
                Some(
                    "In braces: title, program, job, shell, directory, path, profile, user, host, number. Those with nothing to say are left out.",
                ),
                div()
                    .w(px(300.))
                    .child(self.tab_title_field.clone())
                    .into_any_element(),
                (t.title != defaults.title).then(|| self.reset_listener(&["tabs", "title"], cx)),
                colors,
            ),
            caption("WHAT RUNS", colors).into_any_element(),
            toggle_row(
                "Follow programs",
                "Looks up what runs in each tab, about once a second while something runs. Off, tabs know only their title and folder.",
                "tabs-follow",
                &["tabs", "follow_programs"],
                t.follow_programs,
                defaults.follow_programs,
                self,
                cx,
            ),
            toggle_row(
                "Program icon",
                "The tab's icon shows what runs: an editor, ssh, git, a build, an assistant.",
                "tabs-icon",
                &["tabs", "program_icon"],
                t.program_icon,
                defaults.program_icon,
                self,
                cx,
            ),
            caption("SHOWN", colors).into_any_element(),
            toggle_row(
                "Activity",
                "A tab in the background shows a dot when its output changes, and a bell when it rings.",
                "tabs-activity",
                &["tabs", "activity"],
                t.activity,
                defaults.activity,
                self,
                cx,
            ),
            toggle_row(
                "Shortcuts",
                "The keys that go to each of the first nine tabs.",
                "tabs-shortcuts",
                &["tabs", "shortcuts"],
                t.shortcuts,
                defaults.shortcuts,
                self,
                cx,
            ),
        ]
    }

    fn render_notifications(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        let n = &s.notifications;
        let defaults = &base.notifications;
        let labels: Vec<String> = COMMAND_FINISHED_CHOICES
            .iter()
            .map(|&seconds| match seconds {
                0 => "Off".to_owned(),
                s if s % 60 == 0 => format!("{} min", s / 60),
                s => format!("{s} s"),
            })
            .collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let selected = COMMAND_FINISHED_CHOICES
            .iter()
            .position(|&seconds| seconds == n.command_finished_after);
        let toggle_row = |title: &str,
                          description: &str,
                          id: &'static str,
                          key: &'static [&'static str],
                          on: bool,
                          default: bool,
                          this: &Self,
                          cx: &mut Context<Self>| {
            row(
                title,
                Some(description),
                toggle(
                    id,
                    on,
                    colors,
                    cx.listener(move |this, on: &bool, window, cx| {
                        this.set(key, Setting::Bool(*on), window, cx);
                    }),
                )
                .into_any_element(),
                (on != default).then(|| this.reset_listener(key, cx)),
                colors,
            )
        };
        let mut out = vec![
            caption("NOTIFY ME", colors).into_any_element(),
            row(
                "When a long command finishes",
                Some(if selected.is_none() {
                    "Commands that ran at least this long. Yours is set in the file. Needs shell integration."
                } else {
                    "Commands that ran at least this long. Needs shell integration."
                }),
                segmented(
                    "command-finished",
                    &labels,
                    selected,
                    colors,
                    cx.listener(|this, index: &usize, window, cx| {
                        let seconds = COMMAND_FINISHED_CHOICES[*index];
                        this.set(
                            &["notifications", "command_finished_after"],
                            Setting::Integer(seconds.into()),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (n.command_finished_after != defaults.command_finished_after)
                    .then(|| self.reset_listener(&["notifications", "command_finished_after"], cx)),
                colors,
            ),
        ];
        out.push(toggle_row(
            "When a program asks",
            "Programs can send notifications, such as a build or an assistant needing you.",
            "notify-programs",
            &["notifications", "from_programs"],
            n.from_programs,
            defaults.from_programs,
            self,
            cx,
        ));
        out.push(toggle_row(
            "When the bell rings",
            "Notify when a program rings the bell.",
            "notify-bell",
            &["notifications", "bell"],
            n.bell,
            defaults.bell,
            self,
            cx,
        ));
        out.push(toggle_row(
            "Play a sound",
            "Notifications play the system's notification sound.",
            "notify-sound",
            &["notifications", "sound"],
            n.sound,
            defaults.sound,
            self,
            cx,
        ));
        out.push(row(
            "Try it",
            Some("Sends one now, with the sound as set above."),
            button("notify-test", "Send Test Notification", colors)
                .on_click(|_, _, cx| crate::notification::send_test(cx))
                .into_any_element(),
            None::<fn(&ClickEvent, &mut Window, &mut App)>,
            colors,
        ));
        out.push(
            div()
                .mt_1()
                .mb_3()
                .text_xs()
                .text_color(colors.muted)
                .child(
                    "Notifications only come while you are not looking at the pane: its window \
                     is in the background, or another pane has the focus.",
                )
                .into_any_element(),
        );
        out.push(caption("BELL", colors).into_any_element());
        out.push(toggle_row(
            "Sound",
            "Play the system's alert sound, as when Backspace has nothing left to delete.",
            "audible-bell",
            &["notifications", "audible_bell"],
            n.audible_bell,
            defaults.audible_bell,
            self,
            cx,
        ));
        out.push(toggle_row(
            "Flash",
            "Briefly light up the pane when the bell rings.",
            "visual-bell",
            &["notifications", "visual_bell"],
            n.visual_bell,
            defaults.visual_bell,
            self,
            cx,
        ));
        out
    }

    fn render_terminal(
        &mut self,
        s: &Settings,
        base: &Settings,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let colors = self.colors;
        // The keys as bound now, the user's own included.
        let replay_text = match crate::keys::shortcuts(cx).get("instant_replay") {
            Some(keys) => format!("Output kept per pane to look back in time with {keys}."),
            None => "Output kept per pane to look back in time.".to_owned(),
        };
        let labels: Vec<String> = SCROLLBACK_CHOICES.iter().map(|&n| short_count(n)).collect();
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let selected = SCROLLBACK_CHOICES
            .iter()
            .position(|&n| n == s.terminal.scrollback);
        let mut out = vec![
            row(
                "Command",
                Some("What new tabs run. Press Enter to save."),
                div()
                    .w(px(300.))
                    .child(self.command_field.clone())
                    .into_any_element(),
                (s.terminal.command != base.terminal.command)
                    .then(|| self.reset_listener(&["terminal", "command"], cx)),
                colors,
            ),
            row(
                "Working directory",
                Some("Where new tabs start. Press Enter to save."),
                div()
                    .w(px(300.))
                    .child(self.directory_field.clone())
                    .into_any_element(),
                (s.terminal.working_directory != base.terminal.working_directory)
                    .then(|| self.reset_listener(&["terminal", "working_directory"], cx)),
                colors,
            ),
            row(
                "Open files with",
                Some(
                    "Cmd-click a file path (Ctrl-click on Linux and Windows) to open it at its line: code, zed, nvim, or a command with {file} and {line}.",
                ),
                div()
                    .w(px(300.))
                    .child(self.editor_field.clone())
                    .into_any_element(),
                (s.terminal.editor != base.terminal.editor)
                    .then(|| self.reset_listener(&["terminal", "editor"], cx)),
                colors,
            ),
            row(
                "Open new tabs where you are",
                Some("New tabs and splits start in the current pane's folder."),
                toggle(
                    "inherit-directory",
                    s.terminal.inherit_directory,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["terminal", "inherit_directory"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.inherit_directory != base.terminal.inherit_directory)
                    .then(|| self.reset_listener(&["terminal", "inherit_directory"], cx)),
                colors,
            ),
            row(
                "Shell integration",
                Some(
                    "Marks beside prompts, jumping between commands, copying a command's output. bash, zsh and fish.",
                ),
                toggle(
                    "shell-integration",
                    s.terminal.shell_integration,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["terminal", "shell_integration"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.shell_integration != base.terminal.shell_integration)
                    .then(|| self.reset_listener(&["terminal", "shell_integration"], cx)),
                colors,
            ),
            row(
                "Scrollback",
                Some(if selected.is_none() {
                    "Lines kept above the screen. Yours is set in the file."
                } else {
                    "Lines kept above the screen."
                }),
                segmented(
                    "scrollback",
                    &labels,
                    selected,
                    colors,
                    cx.listener(|this, index: &usize, window, cx| {
                        let lines = SCROLLBACK_CHOICES[*index] as i64;
                        this.set(
                            &["terminal", "scrollback"],
                            Setting::Integer(lines),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.scrollback != base.terminal.scrollback)
                    .then(|| self.reset_listener(&["terminal", "scrollback"], cx)),
                colors,
            ),
            row(
                "Instant replay",
                Some(&replay_text),
                segmented(
                    "instant-replay",
                    &["Off", "4 MB", "8 MB", "16 MB", "64 MB"],
                    REPLAY_CHOICES
                        .iter()
                        .position(|&mb| mb == s.terminal.instant_replay_memory),
                    colors,
                    cx.listener(|this, index: &usize, window, cx| {
                        this.set(
                            &["terminal", "instant_replay_memory"],
                            Setting::Integer(REPLAY_CHOICES[*index].into()),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.instant_replay_memory != base.terminal.instant_replay_memory)
                    .then(|| self.reset_listener(&["terminal", "instant_replay_memory"], cx)),
                colors,
            ),
            row(
                "Copy on select",
                Some("Selecting text copies it, as in iTerm2."),
                toggle(
                    "copy-on-select",
                    s.terminal.copy_on_select,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["terminal", "copy_on_select"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.copy_on_select != base.terminal.copy_on_select)
                    .then(|| self.reset_listener(&["terminal", "copy_on_select"], cx)),
                colors,
            ),
            row(
                "Smooth scrolling",
                Some("The scrollback glides with the trackpad and the wheel."),
                toggle(
                    "smooth-scroll",
                    s.terminal.smooth_scroll,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["terminal", "smooth_scroll"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.smooth_scroll != base.terminal.smooth_scroll)
                    .then(|| self.reset_listener(&["terminal", "smooth_scroll"], cx)),
                colors,
            ),
            row(
                "Command blocks",
                Some(
                    "With shell integration: a line between commands, and each one's status, time and actions under the mouse.",
                ),
                toggle(
                    "command-blocks",
                    s.terminal.command_blocks,
                    colors,
                    cx.listener(|this, on: &bool, window, cx| {
                        this.set(
                            &["terminal", "command_blocks"],
                            Setting::Bool(*on),
                            window,
                            cx,
                        );
                    }),
                )
                .into_any_element(),
                (s.terminal.command_blocks != base.terminal.command_blocks)
                    .then(|| self.reset_listener(&["terminal", "command_blocks"], cx)),
                colors,
            ),
        ];
        if cfg!(target_os = "macos") {
            out.push(row(
                "Option as Meta",
                Some("Option sends Esc+key, as Emacs and readline expect, instead of typing symbols."),
                toggle("option-as-meta", s.terminal.option_as_meta, colors, cx.listener(
                    |this, on: &bool, window, cx| {
                        this.set(&["terminal", "option_as_meta"], Setting::Bool(*on), window, cx);
                    },
                ))
                .into_any_element(),
                (s.terminal.option_as_meta != base.terminal.option_as_meta)
                    .then(|| self.reset_listener(&["terminal", "option_as_meta"], cx)),
                colors,
            ));
        }
        let persistent = cx.global::<AppState>().config.sessions.persistent;
        let default = hideterm_config::SessionSettings::default().persistent;
        out.push(row(
            "Keep shells running after quitting",
            Some(
                "Quitting, a crash or an update leaves the shells running, and the next start shows every window as it was. Closing a window still ends its shells. From the next start.",
            ),
            toggle(
                "sessions-persistent",
                persistent,
                colors,
                cx.listener(|this, on: &bool, window, cx| {
                    this.set_app(&["sessions", "persistent"], Setting::Bool(*on), window, cx);
                }),
            )
            .into_any_element(),
            (persistent != default).then(|| {
                cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.reset_app(&["sessions", "persistent"], window, cx);
                })
            }),
            colors,
        ));
        out
    }

    fn render_keys(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = self.colors;
        let bound = keys::bound_keys(cx);
        let user_bindings: Vec<(String, String)> = cx
            .global::<AppState>()
            .config
            .keys
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let query = self.key_filter.read(cx).text().to_owned();
        let mut commands: Vec<(i32, usize)> = COMMANDS
            .iter()
            .enumerate()
            .filter_map(|(i, command)| {
                let score = fuzzy_score(&query, command.title)
                    .or_else(|| fuzzy_score(&query, command.name))?;
                Some((score, i))
            })
            .collect();
        if !query.is_empty() {
            commands.sort_by_key(|(score, _)| -score);
        }

        let mut out = vec![
            div()
                .flex()
                .items_center()
                .gap_3()
                .pb_3()
                .child(div().w(px(320.)).child(self.key_filter.clone()))
                .child(
                    button("reset-all-keys", "Reset All", colors).on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.stop_recording(cx);
                            this.notice = Some("Every shortcut is back to its default.".into());
                            this.change(window, cx, |file, _| {
                                for (keys, _) in file.bindings() {
                                    file.unbind(&keys);
                                }
                            });
                        },
                    )),
                )
                .into_any_element(),
        ];
        if let Some(notice) = &self.notice {
            out.push(notice_box(notice, colors));
        }

        let list = commands.into_iter().map(|(_, i)| {
            let command = &COMMANDS[i];
            let name = command.name;
            let recording = self.recording == Some(name);
            let modified = user_bindings.iter().any(|(keys, value)| {
                value == name || (value == UNBIND && keys::default_keys(name).any(|d| d == keys))
            });
            let chips: Vec<AnyElement> = if recording {
                vec![
                    div()
                        .px_2()
                        .py_0p5()
                        .rounded_md()
                        .bg(colors.accent)
                        .text_xs()
                        .text_color(colors.on_accent)
                        .child("Press keys…  Esc cancels, ⌫ clears")
                        .into_any_element(),
                ]
            } else {
                match bound.get(name).filter(|keys| !keys.is_empty()) {
                    Some(keys) => keys
                        .iter()
                        .map(|keys| key_chip(&keys::pretty(keys), colors).into_any_element())
                        .collect(),
                    None => vec![
                        div()
                            .text_xs()
                            .text_color(colors.faint)
                            .child("No shortcut")
                            .into_any_element(),
                    ],
                }
            };
            div()
                .id(("command", i))
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .px_3()
                .h(px(40.))
                .rounded_md()
                .cursor_pointer()
                .when(recording, |row| row.bg(colors.hover))
                .hover(|row| row.bg(colors.card))
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if this.recording == Some(name) {
                        this.stop_recording(cx);
                    } else {
                        this.start_recording(name, window, cx);
                    }
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(div().text_sm().text_color(colors.text).child(command.title))
                        .when(modified, |title| {
                            title.child(div().size(px(6.)).rounded_full().bg(colors.accent))
                        }),
                )
                .child(div().flex().items_center().gap_2().children(chips).when(
                    modified && !recording,
                    |chips| {
                        chips.child(
                            div()
                                .id(("reset-command", i))
                                .group(SharedString::from(format!("reset-command-{i}")))
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_1p5()
                                .rounded_md()
                                .text_xs()
                                .text_color(colors.muted)
                                .hover(|reset| reset.bg(colors.hover).text_color(colors.text))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.notice = None;
                                    this.change(window, cx, |file, _| reset_shortcut(file, name));
                                }))
                                .child(muted_icon(
                                    Icon::Reset,
                                    format!("reset-command-{i}"),
                                    colors,
                                ))
                                .child("Reset"),
                        )
                    },
                ))
                .into_any_element()
        });
        out.extend(list);
        out
    }

    // ----- Controls that need the window's state -----

    fn reset_listener(
        &self,
        key: &'static [&'static str],
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.dragged_opacity = None;
            this.reset(key, window, cx);
            if key.first() == Some(&"terminal") {
                this.refresh_fields(true, window, cx);
            }
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn step_listener(
        &self,
        key: &'static [&'static str],
        value: f32,
        step: f32,
        min: f32,
        max: f32,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            // Snapped to the step, so 13.97 goes to 14, not 14.97.
            let next = ((value + step) / step.abs()).round() * step.abs();
            let next = next.clamp(min, max);
            this.set(key, Setting::Float(f64::from(next)), window, cx);
        })
    }

    fn int_step_listener(
        &self,
        key: &'static [&'static str],
        value: i64,
        step: i64,
        min: i64,
        max: i64,
        cx: &mut Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        cx.listener(move |this, _: &ClickEvent, window, cx| {
            let next = ((value + step) / step.abs() * step.abs()).clamp(min, max);
            this.set(key, Setting::Integer(next), window, cx);
        })
    }

    fn slider(&self, value: f32, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = self.colors;
        let fraction = ((value - MIN_OPACITY) / (1. - MIN_OPACITY)).clamp(0., 1.);
        let bounds = self.slider_bounds.clone();
        let width = 220.;
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .id("opacity")
                    .relative()
                    .w(px(width))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            this.drag_opacity(event.position.x, cx);
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(colors.border)
                            .child(
                                div()
                                    .h_full()
                                    .w(px(width * fraction))
                                    .rounded_full()
                                    .bg(colors.accent),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(width * fraction - 9.))
                            .top(px(1.))
                            .size(px(18.))
                            .rounded_full()
                            .bg(gpui::white())
                            .border_2()
                            .border_color(colors.accent)
                            .shadow_sm(),
                    )
                    .child(
                        canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    ),
            )
            .child(
                div()
                    .w(px(44.))
                    .text_sm()
                    .text_color(colors.text)
                    .child(format!("{}%", (value * 100.).round())),
            )
    }

    fn drag_opacity(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let bounds = self.slider_bounds.get();
        let width = f32::from(bounds.size.width).max(1.);
        let fraction = (f32::from(x - bounds.origin.x) / width).clamp(0., 1.);
        let value = MIN_OPACITY + fraction * (1. - MIN_OPACITY);
        self.dragged_opacity = Some((value * 100.).round() / 100.);
        cx.notify();
    }

    fn finish_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(opacity) = self.dragged_opacity.take() {
            self.set(
                &["window", "opacity"],
                Setting::Float(f64::from(opacity)),
                window,
                cx,
            );
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = self.colors;
        let state = cx.global::<AppState>();
        let settings = state.config.profile(&self.profile).clone();
        // What "reset" goes back to: the defaults, or for another profile,
        // the default profile's values.
        let base = if self.profile == DEFAULT_PROFILE {
            Settings::default()
        } else {
            state.config.profile(DEFAULT_PROFILE).clone()
        };

        let rows = match self.section {
            Section::Appearance => self.render_appearance(&settings, &base, cx),
            Section::Text => self.render_text(&settings, &base, window, cx),
            Section::Window => self.render_window(&settings, &base, cx),
            Section::Cursor => self.render_cursor(&settings, &base, cx),
            Section::Terminal => self.render_terminal(&settings, &base, cx),
            Section::Tabs => self.render_tabs(&settings, &base, cx),
            Section::Notifications => self.render_notifications(&settings, &base, cx),
            Section::Keys => self.render_keys(cx),
            Section::Hotkey => self.render_hotkey(cx),
            Section::Updates => self.render_updates(cx),
        };

        // Where the compositor draws no frame (GNOME on Wayland), the
        // window draws its own title bar.
        let client_frame = crate::chrome::client_frame(window);
        div()
            .id("settings")
            .key_context("Settings")
            .track_focus(&self.focus_handle)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(colors.window)
            .text_color(colors.text)
            .font_family(".SystemUIFont")
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let keystroke = &event.keystroke;
                let secondary = if cfg!(target_os = "macos") {
                    keystroke.modifiers.platform
                } else {
                    keystroke.modifiers.control
                };
                if secondary && keystroke.key == "w" && this.recording.is_none() {
                    // Handled here, or macOS offers Cmd-W to the terminal
                    // windows next, and one closes a pane.
                    cx.stop_propagation();
                    crate::close_window(window, cx);
                }
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if this.dragged_opacity.is_some() {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.drag_opacity(event.position.x, cx);
                    } else {
                        this.finish_drag(window, cx);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| this.finish_drag(window, cx)),
            )
            .children(client_frame.then(|| {
                div()
                    .flex()
                    .flex_none()
                    .h(px(32.))
                    .bg(colors.sidebar)
                    .border_b_1()
                    .border_color(colors.border)
                    .child(crate::chrome::drag_area(
                        "settings-drag",
                        div()
                            .flex_1()
                            .h_full()
                            .flex()
                            .items_center()
                            .px_3()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("hideTerm Settings"),
                    ))
                    .child(crate::chrome::caption_buttons(
                        window,
                        crate::chrome::Captions {
                            minimize: true,
                            maximize: true,
                            text: colors.muted,
                            hover: colors.hover,
                        },
                        crate::close_window,
                    ))
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.render_header(cx))
                            .children(self.render_problem(cx))
                            .child(
                                div()
                                    .id(("content", self.section as usize))
                                    .flex_1()
                                    .overflow_y_scroll()
                                    .px_8()
                                    .pb_8()
                                    .child(div().flex().flex_col().children(rows)),
                            ),
                    ),
            )
            .children((client_frame && !window.is_maximized()).then(crate::chrome::resize_edges))
    }
}

// ----- Building blocks -----

/// A setting: its name and what it does on the left, the control on the
/// right, and a reset button when it differs from the default.
fn row(
    title: &str,
    description: Option<&str>,
    control: AnyElement,
    reset: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    colors: Colors,
) -> AnyElement {
    let id = SharedString::from(format!("reset-{title}"));
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_6()
        .py_3()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(title.to_owned()),
                        )
                        .when_some(reset, |title, reset| {
                            title.child(
                                div()
                                    .id(id.clone())
                                    .group(id.clone())
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .px_1p5()
                                    .rounded_md()
                                    .text_xs()
                                    .text_color(colors.muted)
                                    .cursor_pointer()
                                    .hover(|reset| reset.bg(colors.hover).text_color(colors.text))
                                    .on_click(reset)
                                    .child(muted_icon(Icon::Reset, id, colors))
                                    .child("Reset"),
                            )
                        }),
                )
                .when_some(description, |column, text| {
                    column.child(
                        div()
                            .text_xs()
                            .text_color(colors.muted)
                            .child(text.to_owned()),
                    )
                }),
        )
        .child(div().flex_none().child(control))
        .into_any_element()
}

/// A highlighted note above a section's rows.
fn notice_box(text: &str, colors: Colors) -> AnyElement {
    div()
        .mb_3()
        .px_3()
        .py_2()
        .rounded_md()
        .bg(colors.accent.opacity(0.14))
        .border_1()
        .border_color(colors.accent.opacity(0.5))
        .text_sm()
        .text_color(colors.text)
        .child(text.to_owned())
        .into_any_element()
}

fn caption(text: &str, colors: Colors) -> gpui::Div {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.faint)
        .child(text.to_owned())
}

fn button(id: &'static str, label: &'static str, colors: Colors) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .px_3()
        .h(px(28.))
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .cursor_pointer()
        .text_xs()
        .text_color(colors.text)
        .hover(|button| button.bg(colors.hover))
        .child(label)
}

/// An icon in the muted text color, lit when the mouse is over `group`.
fn muted_icon(glyph: Icon, group: impl Into<SharedString>, colors: Colors) -> gpui::Svg {
    icon(glyph, px(12.), colors.muted).group_hover(group, move |icon| icon.text_color(colors.text))
}

/// An on/off switch.
fn toggle(
    id: &'static str,
    on: bool,
    colors: Colors,
    changed: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(px(40.))
        .h(px(22.))
        .p(px(2.))
        .flex()
        .rounded_full()
        .cursor_pointer()
        .when(on, |track| track.bg(colors.accent).justify_end())
        .when(!on, |track| track.bg(colors.border))
        .on_click(move |_, window, cx| changed(&!on, window, cx))
        .child(
            div()
                .size(px(18.))
                .rounded_full()
                .bg(gpui::white())
                .shadow_sm(),
        )
}

/// `−  value  +`.
fn stepper(
    id: &'static str,
    value: String,
    colors: Colors,
    decrease: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    increase: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let step = |suffix: &'static str, glyph: Icon| {
        let group = SharedString::from(format!("{id}-{suffix}"));
        div()
            .id(group.clone())
            .group(group.clone())
            .size(px(30.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_color(colors.muted)
            .hover(|step| step.bg(colors.hover).text_color(colors.text))
            .child(muted_icon(glyph, group, colors))
    };
    div()
        .flex()
        .items_center()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.window)
        .overflow_hidden()
        .child(step("less", Icon::Minus).on_click(decrease))
        .child(
            div()
                .w(px(76.))
                .h(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .border_x_1()
                .border_color(colors.border)
                .text_sm()
                .child(value),
        )
        .child(step("more", Icon::Plus).on_click(increase))
}

/// A row of buttons of which one is chosen.
fn segmented(
    id: &'static str,
    labels: &[&str],
    selected: Option<usize>,
    colors: Colors,
    changed: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let changed = Rc::new(changed);
    div()
        .flex()
        .p(px(3.))
        .gap(px(2.))
        .rounded_lg()
        .bg(colors.card)
        .border_1()
        .border_color(colors.border)
        .children(labels.iter().enumerate().map(|(i, label)| {
            let chosen = selected == Some(i);
            let changed = changed.clone();
            div()
                .id(SharedString::from(format!("{id}-{i}")))
                .px_3()
                .h(px(26.))
                .flex()
                .items_center()
                .rounded_md()
                .cursor_pointer()
                .text_xs()
                .when(chosen, |segment| {
                    segment
                        .bg(colors.accent)
                        .text_color(colors.on_accent)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!chosen, |segment| {
                    segment
                        .text_color(colors.muted)
                        .hover(|segment| segment.bg(colors.hover).text_color(colors.text))
                })
                .on_click(move |_, window, cx| {
                    if !chosen {
                        changed(&i, window, cx);
                    }
                })
                .child((*label).to_owned())
        }))
}

/// A theme as a little terminal: a prompt and its colors.
fn theme_card(
    name: String,
    theme: &Theme,
    chosen: bool,
    colors: Colors,
) -> gpui::Stateful<gpui::Div> {
    let fg = to_hsla(theme.foreground);
    let swatches = (1..7).map(|i| {
        div()
            .flex_1()
            .h(px(6.))
            .rounded_sm()
            .bg(to_hsla(theme.palette[i]))
    });
    div()
        .id(SharedString::from(format!("theme-{name}")))
        .w(px(CARD_WIDTH))
        .flex()
        .flex_col()
        .rounded_lg()
        .border_2()
        .border_color(if chosen {
            colors.accent
        } else {
            colors.border.opacity(0.7)
        })
        .overflow_hidden()
        .cursor_pointer()
        .hover(|card| card.border_color(if chosen { colors.accent } else { colors.faint }))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .p_2p5()
                .h(px(70.))
                .bg(to_hsla(theme.background))
                .font_family(hideterm_config::default_font_family())
                .text_xs()
                .child(
                    div()
                        .flex()
                        .child(div().text_color(to_hsla(theme.palette[2])).child("~"))
                        .child(div().text_color(to_hsla(theme.palette[5])).child(" ❯ "))
                        .child(div().text_color(fg).child("ls")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().text_color(to_hsla(theme.palette[4])).child("src"))
                        .child(div().text_color(to_hsla(theme.palette[3])).child("a.rs"))
                        .child(div().text_color(fg).child("b")),
                )
                .child(div().flex().gap_1().mt_auto().children(swatches)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px_2p5()
                .h(px(30.))
                .bg(colors.card)
                .text_xs()
                .text_color(if chosen { colors.text } else { colors.muted })
                .when(chosen, |label| label.font_weight(FontWeight::SEMIBOLD))
                .child(div().whitespace_nowrap().overflow_hidden().child(name))
                .when(chosen, |label| {
                    label.child(
                        div()
                            .size(px(16.))
                            .rounded_full()
                            .bg(colors.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(Icon::Check, px(10.), colors.on_accent)),
                    )
                }),
        )
}

/// The letter `A` with a cursor of `shape` on it.
fn cursor_sample(shape: CursorStyle, colors: Colors) -> impl IntoElement {
    let cursor = div().absolute().bg(colors.accent);
    let cursor = match shape {
        CursorStyle::Block => cursor.inset_0().opacity(0.85),
        CursorStyle::Bar => cursor.left_0().top_0().bottom_0().w(px(2.5)),
        CursorStyle::Underline => cursor.left_0().right_0().bottom_0().h(px(2.5)),
    };
    div()
        .relative()
        .w(px(18.))
        .h(px(28.))
        .flex()
        .items_center()
        .justify_center()
        .font_family(hideterm_config::default_font_family())
        .text_lg()
        .text_color(colors.text)
        .child(cursor)
        .child(div().relative().child("A"))
}

fn key_chip(keys: &str, colors: Colors) -> impl IntoElement {
    div()
        .px_2()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.card)
        .text_xs()
        .text_color(colors.text)
        .child(keys.to_owned())
}

// ----- Helpers -----

/// Gives `command` the keys `keys`, or none, replacing its other keys.
fn set_shortcut(file: &mut ConfigFile, command: &str, keys: Option<&str>) {
    for (bound, name) in file.bindings() {
        if name == command {
            file.unbind(&bound);
        }
    }
    for default in keys::default_keys(command) {
        if Some(default) == keys {
            file.unbind(default);
        } else {
            file.bind(default, UNBIND);
        }
    }
    if let Some(keys) = keys
        && !keys::default_keys(command).any(|default| default == keys)
    {
        file.bind(keys, command);
    }
}

/// Gives `command` back its default keys.
fn reset_shortcut(file: &mut ConfigFile, command: &str) {
    for (bound, name) in file.bindings() {
        let unbound_default = name == UNBIND && keys::default_keys(command).any(|d| d == bound);
        if name == command || unbound_default {
            file.unbind(&bound);
        }
    }
}

/// `f1` to `f24`.
fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

fn title_of(command: &str) -> &'static str {
    keys::find(command).map_or("a command", |command| command.title)
}

fn command_text(settings: &Settings) -> String {
    settings
        .terminal
        .command
        .iter()
        .flatten()
        .map(|arg| {
            if arg.is_empty() || arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn directory_text(settings: &Settings) -> String {
    settings
        .terminal
        .working_directory
        .as_ref()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

/// The tab names Settings offers, and their templates.
const TAB_TITLES: &[(&str, &str)] = &[
    ("Automatic", "{title}"),
    ("Program · Folder", "{program} · {directory}"),
    ("Folder", "{directory}"),
    ("user@host", "{user}@{host}: {directory}"),
];

fn editor_text(settings: &Settings) -> String {
    settings.terminal.editor.clone().unwrap_or_default()
}

/// `ssh "my host" -p 22` → `["ssh", "my host", "-p", "22"]`.
pub(crate) fn split_command(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut started = false;
    for c in text.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            (None, c) => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

/// `14.0` → `14`, `13.5` → `13.5`.
fn trim_number(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// `10000` → `10k`.
fn short_count(n: usize) -> String {
    if n >= 1000 && n.is_multiple_of(1000) {
        format!("{}k", n / 1000)
    } else {
        n.to_string()
    }
}

/// The installed fonts whose letters all have the same width.
fn monospace_fonts(cx: &App) -> Vec<String> {
    let text_system = cx.text_system();
    let mut names = text_system.all_font_names();
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    let mut seen = HashMap::new();
    names
        .into_iter()
        .filter(|name| !name.starts_with('.'))
        .filter(|name| {
            let id = text_system.resolve_font(&font(name.clone()));
            let width = |c| {
                text_system
                    .advance(id, px(16.), c)
                    .map(|size| size.width)
                    .ok()
            };
            match (width('i'), width('W'), width('.')) {
                (Some(i), Some(w), Some(dot)) => i == w && w == dot && i > px(0.),
                _ => false,
            }
        })
        .filter(|name| seen.insert(name.to_lowercase(), ()).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_split_like_a_shell() {
        assert_eq!(split_command("ssh  work"), ["ssh", "work"]);
        assert_eq!(
            split_command("ssh \"my host\" -p 22"),
            ["ssh", "my host", "-p", "22"]
        );
        assert_eq!(split_command("fish -c ''"), ["fish", "-c", ""]);
        assert!(split_command("   ").is_empty());
    }

    #[test]
    fn function_keys() {
        assert!(is_function_key("f1") && is_function_key("f12"));
        assert!(!is_function_key("f") && !is_function_key("f0") && !is_function_key("a"));
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(trim_number(14.), "14");
        assert_eq!(trim_number(13.5), "13.5");
        assert_eq!(short_count(10_000), "10k");
        assert_eq!(short_count(1_500), "1500");
    }

    #[test]
    fn shortcuts_replace_and_reset() {
        let dir = std::env::temp_dir().join(format!("hideterm-keys-{}", std::process::id()));
        let mut file = ConfigFile::open(&dir).unwrap();
        let default = keys::default_keys("new_tab").next().unwrap();

        set_shortcut(&mut file, "new_tab", Some("ctrl-alt-y"));
        let bindings = file.bindings();
        assert!(bindings.contains(&("ctrl-alt-y".into(), "new_tab".into())));
        assert!(bindings.contains(&(default.into(), UNBIND.into())));

        set_shortcut(&mut file, "new_tab", Some(default));
        assert!(file.bindings().is_empty(), "{:?}", file.bindings());

        set_shortcut(&mut file, "new_tab", None);
        reset_shortcut(&mut file, "new_tab");
        assert!(file.bindings().is_empty(), "{:?}", file.bindings());
    }
}
