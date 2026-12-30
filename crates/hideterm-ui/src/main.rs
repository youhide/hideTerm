//! hideTerm: a GPU-accelerated, cross-platform terminal.

// A release opened from Explorer needs no console window behind it.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod about_window;
mod app_state;
mod background;
mod chrome;
mod command_palette;
#[cfg(any(target_os = "linux", test))]
mod fonts;
mod hotkey;
mod icon;
mod icons;
mod images;
mod input;
mod keys;
mod kitty_keys;
#[cfg(target_os = "macos")]
mod macos;
mod notification;
mod open_command;
mod open_file;
#[cfg(all(feature = "pictures", target_os = "macos"))]
mod pictures;
mod placement;
mod sessions;
mod settings_window;
mod tab_info;
mod terminal_view;
mod text_field;
mod triggers;
mod update;
mod workspace;

use std::io::Write as _;

use futures::StreamExt;
use gpui::{
    App, Bounds, Global, Menu, MenuItem, TitlebarOptions, Window, WindowBounds, WindowOptions,
    point, prelude::*, px, size,
};
use gpui_platform::application;
use hideterm_config::ConfigWatcher;
use hideterm_mux::OpenRequest;

use crate::app_state::AppState;
use crate::keys::*;
use crate::open_command::{Launch, Requests};
use crate::workspace::{TITLEBAR_HEIGHT, TRAFFIC_LIGHTS, Workspace};

/// How much the zoom commands change the font size, in points.
const ZOOM_STEP: f32 = 1.;
/// How long a closing window stays put away before GPUI closes it: a few
/// screen updates.
const CLOSE_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

/// How long after a display change the windows are checked: AppKit first
/// moves the windows of a display that went away on its own.
#[cfg(target_os = "macos")]
const DISPLAY_SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// Brings every window back wholly on screen, after a display went away or
/// changed resolution.
#[cfg(target_os = "macos")]
fn keep_windows_on_screen(cx: &mut App) {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(DISPLAY_SETTLE).await;
        cx.update(|cx| {
            for handle in cx.windows() {
                let _ = handle.update(cx, |_, window, _| macos::keep_on_screen(window));
            }
        });
    })
    .detach();
}

/// Keeps the configuration watched for as long as the application runs.
struct Watcher(#[allow(dead_code)] ConfigWatcher);

impl Global for Watcher {}

fn main() {
    env_logger::init();
    let command = match open_command::parse(std::env::args_os().skip(1)) {
        Ok(Launch::App) => None,
        Ok(Launch::Run(command)) => Some(command),
        Ok(Launch::Server) => return sessions::serve(),
        Ok(Launch::Version) => {
            // Whoever asked may be gone, or have given no output to write to.
            let _ = writeln!(std::io::stdout(), "hideterm {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Err(message) => {
            eprintln!("hideterm: {message}");
            std::process::exit(2);
        }
    };
    let Some(mut requests) = Requests::start(command) else {
        // The hideTerm already open runs it.
        return;
    };

    #[cfg(target_os = "macos")]
    macos::leave_arguments_alone();
    let app = application().with_assets(icons::Assets);
    #[cfg(target_os = "macos")]
    requests.take_files(&app);
    // Clicking the Dock icon, or opening hideTerm again, with no terminal
    // window shown opens one, even while the app keeps running for the
    // hotkey window.
    app.on_reopen(|cx| {
        if terminal_windows(cx) == 0 {
            open_window(cx);
        }
    });
    app.run(move |cx: &mut App| {
        #[cfg(target_os = "linux")]
        fonts::lend(cx.text_system());
        let mut state = AppState::load(hideterm_config::config_dir());
        state.installed_fonts = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .map(|name| name.to_lowercase())
            .collect();
        cx.set_global(state);
        apply_key_bindings(cx);
        watch_config(cx);
        hotkey::init(cx);
        apply_hotkey(cx);
        notification::init(cx);
        update::init(cx);

        cx.on_action(|_: &Quit, cx| {
            sessions::leave(cx);
            cx.quit();
        });
        // Quit from the Dock, or by the system logging out: no action then.
        cx.on_app_quit(|cx| {
            sessions::leave(cx);
            async {}
        })
        .detach();
        cx.on_action(|_: &CheckForUpdates, cx| update::check_now(cx));
        #[cfg(target_os = "macos")]
        cx.observe_displays(|_, cx| keep_windows_on_screen(cx))
            .detach();
        cx.on_action(|_: &Hide, cx| {
            // After the key press: the hotkey window may be the one handling
            // it, and cannot be closed while it does.
            cx.defer(|cx| {
                // It stays out of Hide, to show without the others later.
                hotkey::dismiss(cx);
                cx.hide();
            });
        });
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
        cx.on_action(|_: &NewWindow, cx| open_window(cx));
        // With no terminal window to take it, a new tab opens a window.
        cx.on_action(|_: &NewTab, cx| open_window(cx));
        cx.on_action(|_: &About, cx| about_window::open(cx));
        cx.on_action(|_: &OpenDocs, cx| cx.open_url(about_window::DOCS));
        cx.on_action(|_: &OpenSettings, cx| settings_window::open(cx));
        cx.on_action(|_: &OpenConfig, cx| open_config(cx));
        cx.on_action(|_: &ReloadConfig, cx| reload_config(cx));
        cx.on_action(|_: &IncreaseFontSize, cx| zoom(ZOOM_STEP, cx));
        cx.on_action(|_: &DecreaseFontSize, cx| zoom(-ZOOM_STEP, cx));
        cx.on_action(|_: &ResetFontSize, cx| {
            cx.update_global::<AppState, _>(|state, _| state.font_delta = 0.);
        });
        cx.set_menus([
            Menu::new("hideTerm").items([
                MenuItem::action("About hideTerm", About),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::action("Open Settings File", OpenConfig),
                MenuItem::action("Check for Updates…", CheckForUpdates),
                MenuItem::separator(),
                #[cfg(target_os = "macos")]
                MenuItem::action("Hide hideTerm", Hide),
                #[cfg(target_os = "macos")]
                MenuItem::action("Hide Others", HideOthers),
                #[cfg(target_os = "macos")]
                MenuItem::action("Show All", ShowAll),
                #[cfg(target_os = "macos")]
                MenuItem::separator(),
                MenuItem::action("Quit hideTerm", Quit),
            ]),
            Menu::new("Shell").items([
                MenuItem::action("New Window", NewWindow),
                MenuItem::action("New Tab", NewTab),
                MenuItem::action("Rename Tab…", RenameTab),
                MenuItem::separator(),
                MenuItem::action("Split Right", SplitRight),
                MenuItem::action("Split Down", SplitDown),
                MenuItem::separator(),
                MenuItem::action("Close Pane", ClosePane),
                MenuItem::action("Close Tab", CloseTab),
                MenuItem::separator(),
                MenuItem::action("Merge All Windows", MergeAllWindows),
            ]),
            Menu::new("Edit").items([
                MenuItem::action("Copy", Copy),
                MenuItem::action("Paste", Paste),
                MenuItem::action("Select All", SelectAll),
                MenuItem::separator(),
                MenuItem::action("Clear Scrollback", ClearScrollback),
            ]),
            Menu::new("View").items([
                MenuItem::action("Command Palette", ToggleCommandPalette),
                MenuItem::separator(),
                MenuItem::action("Make Text Bigger", IncreaseFontSize),
                MenuItem::action("Make Text Smaller", DecreaseFontSize),
                MenuItem::action("Reset Text Size", ResetFontSize),
                MenuItem::separator(),
                MenuItem::action("Zoom Pane", ToggleZoom),
            ]),
            Menu::new("Help").items([MenuItem::action("hideTerm Documentation", OpenDocs)]),
        ]);

        // Closing the last window quits, on every platform, unless the
        // hotkey window may be called up.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() && !hotkey::keeps_app_running(cx) {
                cx.quit();
            }
        })
        .detach();

        sessions::connect(cx);
        let mut opening: Vec<_> = sessions::saved_windows(cx)
            .into_iter()
            .map(|(key, window)| open_window_with(Opening::Saved(key, window), cx))
            .collect();
        let asked = requests.waiting();
        if opening.is_empty() && asked.is_empty() {
            opening.push(open_window_with(Opening::Fresh, cx));
        }
        requests.serve(asked, opening, cx);
        cx.activate(true);
        #[cfg(all(feature = "pictures", target_os = "macos"))]
        pictures::start(cx);
    });
}

/// Binds the keys, reporting mistakes in `[keys]` with the other settings
/// errors.
fn apply_key_bindings(cx: &mut App) {
    let errors = keys::bind_keys(cx);
    if !errors.is_empty() {
        let message = errors.join("; ");
        log::error!("{message}");
        cx.update_global::<AppState, _>(|state, _| {
            state.error = Some(match state.error.take() {
                Some(error) => format!("{error}; {message}"),
                None => message,
            });
        });
    }
}

/// Reloads the configuration whenever its files change.
fn watch_config(cx: &mut App) {
    let Some(dir) = cx.global::<AppState>().config_dir.clone() else {
        return;
    };
    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    match hideterm_config::watch(&dir, move |result| {
        let _ = tx.unbounded_send(result);
    }) {
        Ok(watcher) => cx.set_global(Watcher(watcher)),
        Err(error) => {
            log::warn!("settings will not reload by themselves: {error:#}");
            return;
        }
    }
    cx.spawn(async move |cx| {
        while let Some(result) = rx.next().await {
            cx.update(|cx| {
                cx.update_global::<AppState, _>(|state, _| state.reloaded(result));
                apply_key_bindings(cx);
            });
        }
    })
    .detach();
}

fn reload_config(cx: &mut App) {
    let Some(dir) = cx.global::<AppState>().config_dir.clone() else {
        return;
    };
    let result = hideterm_config::Config::load(&dir);
    cx.update_global::<AppState, _>(|state, _| state.reloaded(result));
    apply_key_bindings(cx);
    apply_hotkey(cx);
}

/// Closes `window`: use this rather than [`Window::remove_window`].
pub fn close_window(window: &mut Window, cx: &mut App) {
    if cfg!(target_os = "macos") {
        // Off the screen now, closed once AppKit has let go of its views
        // (see `macos::put_away`).
        #[cfg(target_os = "macos")]
        macos::put_away(window);
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(CLOSE_DELAY).await;
            let _ = cx.update_window(handle, |_, window, _| window.remove_window());
        })
        .detach();
    } else {
        window.remove_window();
    }
}

/// Registers the hotkey window's shortcut, reporting why it could not be
/// with the other settings errors.
fn apply_hotkey(cx: &mut App) {
    if let Some(message) = hotkey::apply_settings(cx) {
        log::error!("{message}");
        cx.update_global::<AppState, _>(|state, _| {
            state.error = Some(match state.error.take() {
                Some(error) => format!("{error}; {message}"),
                None => message,
            });
        });
    }
}

/// Opens the config file in the system's editor, creating it first.
fn open_config(cx: &mut App) {
    let Some(path) = cx.global::<AppState>().config_file() else {
        log::warn!("this system has no place for a config file");
        return;
    };
    if !path.exists() {
        let written = path
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, hideterm_config::TEMPLATE));
        if let Err(error) = written {
            log::error!("could not create {}: {error}", path.display());
            return;
        }
    }
    cx.open_with_system(&path);
}

fn zoom(points: f32, cx: &mut App) {
    cx.update_global::<AppState, _>(|state, _| state.zoom(points));
}

/// Opens a window with a tab of the default profile, sized to the
/// configured number of cells.
fn open_window(cx: &mut App) {
    open_window_with(Opening::Fresh, cx).detach_and_log_err(cx);
}

/// Opens a window for what another program asked hideTerm to run, or for why
/// it does not.
pub fn open_window_for(opened: Result<OpenRequest, String>, cx: &mut App) -> OpeningWindow {
    open_window_with(Opening::Asked(opened), cx)
}

/// How many terminal windows are open, leaving out the hotkey window and
/// the settings window.
fn terminal_windows(cx: &App) -> usize {
    cx.windows()
        .into_iter()
        .filter(|window| window.downcast::<Workspace>().is_some() && !hotkey::is(*window, cx))
        .count()
}

/// What a new window shows, and where.
enum Opening {
    /// A tab of the default profile, where the last window was.
    Fresh,
    /// A tab running what another program asked for, where the last window
    /// was.
    Asked(Result<OpenRequest, String>),
    /// A window as the last run left it.
    Saved(String, sessions::SavedWindow),
    /// A tab dragged out of another window, at `bounds`.
    Moved {
        tabs: workspace::Detached,
        bounds: Bounds<gpui::Pixels>,
        display: Option<gpui::DisplayId>,
    },
}

/// Opens a window with `tabs`, a tab dragged out of another one, at
/// `bounds`.
pub fn open_moved_tab(
    tabs: workspace::Detached,
    bounds: Bounds<gpui::Pixels>,
    display: Option<gpui::DisplayId>,
    cx: &mut App,
) {
    open_window_with(
        Opening::Moved {
            tabs,
            bounds,
            display,
        },
        cx,
    )
    .detach_and_log_err(cx);
}

/// A window on its way: GPUI opens windows a moment later, and until then
/// they are not among the app's.
pub type OpeningWindow = gpui::Task<anyhow::Result<gpui::WindowHandle<Workspace>>>;

/// Opens a window as `opening` says.
fn open_window_with(opening: Opening, cx: &mut App) -> OpeningWindow {
    let state = cx.global::<AppState>();
    let profile = state.default_profile();
    let settings = state.view_settings(&profile, gpui::WindowAppearance::Dark);
    let (columns, rows) = state.window_cells();
    let background = state.window_background();
    let titlebar_tabs = state.tabs_in_titlebar();

    let text_system = cx.text_system();
    let font_id = text_system.resolve_font(&settings.font);
    let cell_width = text_system
        .advance(font_id, settings.font_size, 'm')
        .map(|advance| advance.width)
        .unwrap_or(settings.font_size * 0.6);
    let cell_height = (settings.font_size * settings.line_height).round();
    let window_size = size(
        cell_width * f32::from(columns) + settings.padding * 2. + px(1.),
        cell_height * f32::from(rows)
            + settings.padding * 2.
            + if titlebar_tabs {
                px(TITLEBAR_HEIGHT)
            } else {
                px(workspace::TAB_BAR_HEIGHT)
            },
    );

    // Where this window, or else the last one, was; a new window next to
    // others opens a little below and right of the last one.
    let saved_place = match &opening {
        Opening::Saved(_, saved) => saved.placement.clone(),
        _ => None,
    };
    let place = match saved_place {
        Some(place) => Some(place),
        None => placement::last().map(|place| {
            if terminal_windows(cx) == 0 {
                place
            } else {
                place.moved_by(placement::CASCADE)
            }
        }),
    };
    let (window_bounds, display_id) = match &opening {
        Opening::Moved {
            bounds, display, ..
        } => (WindowBounds::Windowed(*bounds), *display),
        _ => place
            .and_then(|place| place.to_window(cx))
            .unwrap_or_else(|| {
                let bounds = Bounds::centered(None, window_size, cx);
                (WindowBounds::Windowed(bounds), None)
            }),
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            display_id,
            titlebar: Some(TitlebarOptions {
                title: Some("hideTerm".into()),
                appears_transparent: titlebar_tabs,
                traffic_light_position: titlebar_tabs
                    .then(|| point(px(TRAFFIC_LIGHTS.0), px(TRAFFIC_LIGHTS.1))),
            }),
            window_background: background,
            // The tabs are the title bar and move the window themselves; macOS
            // must not take the mouse first, or a tab's icon needs a second
            // click before it can be dragged.
            app_owns_titlebar_drag: titlebar_tabs,
            window_min_size: Some(size(px(200.), px(120.))),
            app_id: Some("hideterm".into()),
            icon: crate::icon::window_icon(),
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                match opening {
                    Opening::Saved(key, saved) => {
                        Workspace::reopen(key, &saved, &profile, window, cx)
                    }
                    Opening::Fresh => Workspace::new_persistent(&profile, window, cx),
                    Opening::Asked(opened) => Workspace::new_running(opened, window, cx),
                    Opening::Moved { tabs, .. } => {
                        Workspace::with_moved_tab(tabs, &profile, window, cx)
                    }
                }
                .with_titlebar_tabs(titlebar_tabs)
                .with_tab_bar_always()
            })
        },
    )
}
