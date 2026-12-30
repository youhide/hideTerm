//! The hotkey window: a terminal that drops down from the top of the screen
//! with a shortcut that works from any application, as in iTerm2.
//!
//! GPUI cannot hide a window, so hiding closes it and keeps its tabs and
//! sessions aside (see [`Workspace::detach`]); showing it again opens a new
//! window with them, as they were.

use std::time::{Duration, Instant};

use futures::StreamExt;
use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui::{
    App, AppContext, Bounds, Context, Global, Window, WindowBounds, WindowDecorations,
    WindowHandle, WindowKind, WindowOptions, point, px, size,
};

use crate::app_state::AppState;
use crate::terminal_view::SessionId;
use crate::workspace::{Detached, Workspace};

/// The smallest and largest share of the screen the window takes.
const HEIGHT_RANGE: (f32, f32) = (0.15, 1.);
/// How long the window may lose the focus without being hidden. Pressing a
/// global shortcut takes the focus away for a moment on X11.
const FOCUS_GRACE: Duration = Duration::from_millis(250);

#[derive(Default)]
struct HotkeyWindow {
    /// `None` where the system offers no global shortcuts.
    manager: Option<GlobalHotKeyManager>,
    registered: Option<HotKey>,
    /// The window, while it is shown.
    window: Option<WindowHandle<Workspace>>,
    /// Its tabs and sessions, while it is hidden.
    detached: Option<Detached>,
    /// A window is being opened.
    opening: bool,
    /// When the window last lost the focus.
    deactivated_at: Option<Instant>,
}

impl Global for HotkeyWindow {}

/// Listens for the shortcut and registers the configured one.
pub fn init(cx: &mut App) {
    let manager = GlobalHotKeyManager::new()
        .inspect_err(|error| log::warn!("no global shortcuts, so no hotkey window: {error}"))
        .ok();
    cx.set_global(HotkeyWindow {
        manager,
        ..HotkeyWindow::default()
    });

    let (tx, mut rx) = futures::channel::mpsc::unbounded();
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state() == HotKeyState::Pressed {
            let _ = tx.unbounded_send(());
        }
    }));
    cx.spawn(async move |cx| {
        while rx.next().await.is_some() {
            cx.update(toggle);
        }
    })
    .detach();
}

/// Registers the shortcut in the settings, replacing the previous one.
/// Returns why it could not, if it could not.
pub fn apply_settings(cx: &mut App) -> Option<String> {
    let spec = cx.global::<AppState>().config.hotkey_window.key.clone();
    let hotkey = match spec.as_deref().map(parse) {
        None => None,
        Some(Ok(hotkey)) => Some(hotkey),
        Some(Err(error)) => return Some(format!("hotkey_window.key: {error}")),
    };
    let state = cx.global_mut::<HotkeyWindow>();
    if state.registered == hotkey {
        return None;
    }
    let Some(manager) = &state.manager else {
        return hotkey.map(|_| "this system offers no global shortcuts".to_owned());
    };
    if let Some(old) = state.registered.take()
        && let Err(error) = manager.unregister(old)
    {
        log::warn!("could not release the old hotkey: {error}");
    }
    let hotkey = hotkey?;
    match manager.register(hotkey) {
        Ok(()) => {
            state.registered = Some(hotkey);
            None
        }
        Err(error) => Some(format!(
            "the hotkey {} is not available: {error}",
            spec.unwrap_or_default()
        )),
    }
}

/// Whether this system lets hideTerm listen for a global shortcut.
pub fn available(cx: &App) -> bool {
    cx.try_global::<HotkeyWindow>()
        .is_some_and(|state| state.manager.is_some())
}

/// Whether `window` is the hotkey window.
pub fn is(window: gpui::AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<HotkeyWindow>()
        .and_then(|state| state.window)
        .is_some_and(|handle| handle.window_id() == window.window_id())
}

/// Whether the application should keep running with no window open, to
/// answer the shortcut.
pub fn keeps_app_running(cx: &App) -> bool {
    cx.try_global::<HotkeyWindow>()
        .is_some_and(|state| state.registered.is_some())
}

/// Shows the window, focuses it if it is shown but not focused, and hides
/// it if it has the focus.
pub fn toggle(cx: &mut App) {
    if let Some(handle) = cx.global::<HotkeyWindow>().window {
        let deactivated_at = cx.global::<HotkeyWindow>().deactivated_at;
        let shown = handle.update(cx, |workspace, window, cx| {
            // The shortcut itself may have just taken the focus away.
            let recently_active = deactivated_at.is_some_and(|at| at.elapsed() < FOCUS_GRACE);
            if window.is_window_active() || recently_active {
                hide(workspace, window, cx);
            } else {
                window.activate_window();
                activate_app(cx);
            }
        });
        if shown.is_ok() {
            return;
        }
        // It was closed some other way.
        cx.global_mut::<HotkeyWindow>().window = None;
    }
    show(cx);
}

/// Shows the window with a session's tab and pane in front, if it is hidden
/// and has the session.
pub fn show_session(id: SessionId, cx: &mut App) -> bool {
    let has_it = cx
        .global_mut::<HotkeyWindow>()
        .detached
        .as_mut()
        .is_some_and(|detached| detached.select_session(id));
    if has_it {
        show(cx);
    }
    has_it
}

fn show(cx: &mut App) {
    let state = cx.global_mut::<HotkeyWindow>();
    if state.opening {
        return;
    }
    state.opening = true;
    let detached = state.detached.take();

    let app_state = cx.global::<AppState>();
    let settings = app_state.config.hotkey_window.clone();
    let profile = settings
        .profile
        .filter(|name| app_state.config.has_profile(name))
        .unwrap_or_else(|| app_state.default_profile());
    let background = app_state.window_background();
    let display = cx.primary_display();
    let screen = match &display {
        Some(display) => display.visible_bounds(),
        None => Bounds::new(point(px(0.), px(0.)), size(px(1280.), px(800.))),
    };
    let share = settings.height.clamp(HEIGHT_RANGE.0, HEIGHT_RANGE.1);
    let bounds = Bounds::new(
        screen.origin,
        size(screen.size.width, screen.size.height * share),
    );
    let hide_on_focus_loss = settings.hide_on_focus_loss;

    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: KIND,
            is_movable: false,
            is_minimizable: false,
            display_id: display.map(|display| display.id()),
            window_background: background,
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("hideterm-hotkey".into()),
            icon: crate::icon::window_icon(),
            // On macOS it is shown below, once it may stay out of Hide.
            show: !cfg!(target_os = "macos"),
            ..WindowOptions::default()
        },
        move |window, cx| {
            #[cfg(target_os = "macos")]
            {
                window.set_native_titlebar_visibility(false);
                // Showing it while hideTerm is hidden (Cmd-H) would
                // otherwise bring back every window Hide put away.
                crate::macos::keep_out_of_hide(window);
                window.activate_window();
            }
            cx.new(|cx| {
                let mut workspace = match detached {
                    Some(detached) => Workspace::restore(detached, &profile, window, cx),
                    None => Workspace::new(&profile, window, cx),
                };
                if hide_on_focus_loss {
                    workspace.keep(hide_when_inactive(window, cx));
                }
                workspace
            })
        },
    );
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let state = cx.global_mut::<HotkeyWindow>();
            state.opening = false;
            match opened {
                Ok(handle) => {
                    state.window = Some(handle);
                    activate_app(cx);
                }
                Err(error) => log::error!("could not open the hotkey window: {error:#}"),
            }
        });
    })
    .detach();
}

/// On macOS, a panel that takes the keys without making hideTerm the
/// active application, as Spotlight does: the application used before stays
/// in front, and hideTerm's other windows are left alone instead of coming
/// forward with it. It shows on every Space, over full-screen apps too.
#[cfg(target_os = "macos")]
const KIND: WindowKind = WindowKind::PopUp;
#[cfg(not(target_os = "macos"))]
const KIND: WindowKind = WindowKind::Normal;

/// Brings hideTerm to the front for the window, where it has to be.
fn activate_app(cx: &mut App) {
    // The macOS panel takes the keys on its own.
    if !cfg!(target_os = "macos") {
        cx.activate(true);
    }
}

/// Hides the window when another one takes the focus, unless it gets it
/// back at once.
fn hide_when_inactive(window: &mut Window, cx: &mut Context<Workspace>) -> gpui::Subscription {
    cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            return;
        }
        cx.global_mut::<HotkeyWindow>().deactivated_at = Some(Instant::now());
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(FOCUS_GRACE).await;
            let _ = this.update_in(cx, |workspace, window, cx| {
                if !window.is_window_active() {
                    hide(workspace, window, cx);
                }
            });
        })
        .detach();
    })
}

/// Hides the window if it is shown.
pub fn dismiss(cx: &mut App) {
    if let Some(handle) = cx
        .try_global::<HotkeyWindow>()
        .and_then(|state| state.window)
    {
        let _ = handle.update(cx, |workspace, window, cx| hide(workspace, window, cx));
    }
}

/// Closes the window, keeping its tabs and sessions for the next time.
fn hide(workspace: &Workspace, window: &mut Window, cx: &mut App) {
    let detached = workspace.detach(cx);
    let state = cx.global_mut::<HotkeyWindow>();
    if state.window.is_none() {
        return;
    }
    state.window = None;
    state.detached = Some(detached);
    state.deactivated_at = None;
    let others = cx.windows().len().saturating_sub(1);
    crate::close_window(window, cx);
    // Give the focus back to the application used before, as iTerm2 does.
    if others == 0 {
        cx.hide();
    }
}

/// `"alt-space"` (the syntax of `[keys]`) as a global shortcut.
pub fn parse(spec: &str) -> Result<HotKey, String> {
    let spec = spec.trim().to_lowercase();
    let (modifiers, key) = match spec.strip_suffix("--") {
        Some(modifiers) => (modifiers, "-"),
        None => spec.rsplit_once('-').unwrap_or(("", spec.as_str())),
    };
    if key.is_empty() {
        return Err(format!("{spec:?} has no key"));
    }
    let mut parts = Vec::new();
    for modifier in modifiers.split('-').filter(|part| !part.is_empty()) {
        parts.push(match modifier {
            "ctrl" | "control" => "ctrl",
            "alt" | "option" => "alt",
            "shift" => "shift",
            "cmd" | "super" | "win" | "platform" => "super",
            "secondary" if cfg!(target_os = "macos") => "super",
            "secondary" => "ctrl",
            other => return Err(format!("unknown modifier {other:?} in {spec:?}")),
        });
    }
    if parts.is_empty() && !is_function_key(key) {
        return Err(format!(
            "{spec:?} needs a modifier, or it would be taken from every app"
        ));
    }
    parts.push(match key {
        "-" => "minus",
        key => key,
    });
    parts
        .join("+")
        .parse::<HotKey>()
        .map_err(|error| format!("{spec:?}: {error}"))
}

fn is_function_key(key: &str) -> bool {
    key.strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n))
}

#[cfg(test)]
mod tests {
    use global_hotkey::hotkey::{Code, Modifiers};

    use super::*;

    #[test]
    fn reads_the_key_syntax() {
        assert_eq!(
            parse("alt-space"),
            Ok(HotKey::new(Some(Modifiers::ALT), Code::Space))
        );
        assert_eq!(
            parse("ctrl-`"),
            Ok(HotKey::new(Some(Modifiers::CONTROL), Code::Backquote))
        );
        assert_eq!(
            parse("cmd-shift-t"),
            Ok(HotKey::new(
                Some(Modifiers::META | Modifiers::SHIFT),
                Code::KeyT
            ))
        );
        assert_eq!(
            parse("ctrl--"),
            Ok(HotKey::new(Some(Modifiers::CONTROL), Code::Minus))
        );
        assert_eq!(parse("f12"), Ok(HotKey::new(None, Code::F12)));
    }

    #[test]
    fn refuses_what_would_break_typing() {
        assert!(parse("a").is_err());
        assert!(parse("space").is_err());
        assert!(parse("hyper-a").is_err());
        assert!(parse("ctrl-").is_err());
    }
}
