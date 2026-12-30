//! A window's tabs, the split panes in each, and the tab bar.

use std::collections::HashMap;

use gpui::{
    AnyWindowHandle, App, Bounds, ClickEvent, Context, CursorStyle, DispatchPhase, DisplayId,
    Entity, FocusHandle, Hsla, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, Render, SharedString, Subscription, WeakEntity, Window, anchored,
    canvas, deferred, div, point, prelude::*, px,
};
use hideterm_core::Rgb;
use hideterm_mux::{
    Axis, Direction, Divider, Layout, LayoutTree, OpenRequest, Pane, PaneId, PtySize, Rect, Tmux,
    TmuxEvent, TmuxLayout,
};

use crate::app_state::{AppState, ViewSettings};
use crate::command_palette::{CommandPalette, PaletteEvent, PaletteItem};
use crate::icons::Icon;
use crate::keys::*;
use crate::terminal_view::{Session, SessionId, TerminalView, TerminalViewEvent};
use crate::text_field::{FieldColors, TextField, TextFieldEvent};

/// The key context workspace shortcuts are bound in.
pub const KEY_CONTEXT: &str = "Workspace";

/// The size a new pane starts with; it fits itself to its place on the
/// first frame.
const INITIAL_SIZE: PtySize = PtySize {
    cols: 80,
    rows: 24,
    cell_width: 0,
    cell_height: 0,
};
pub const TAB_BAR_HEIGHT: f32 = 34.;
/// The tab bar's height when it is the title bar.
pub const TITLEBAR_HEIGHT: f32 = if cfg!(target_os = "windows") {
    36.
} else {
    38.
};
/// Where macOS's window buttons go in a window whose tabs are in the title
/// bar, and the room they take.
pub const TRAFFIC_LIGHTS: (f32, f32) = (13., 12.);
const TRAFFIC_LIGHTS_WIDTH: f32 = 78.;
/// The width of Windows's caption buttons.
/// The space between split panes, where the divider line is drawn.
const DIVIDER: f32 = 1.;
/// How far on each side of a divider the mouse can grab it.
const DIVIDER_GRAB: f32 = 4.;
/// How much a resize command moves a divider, as a share of the split.
const RESIZE_STEP: f32 = 0.05;

struct Tab {
    layout: Layout,
    panes: HashMap<PaneId, PaneView>,
    /// The tmux window this tab shows, if it shows one.
    tmux: Option<TmuxTab>,
    /// The name the user gave it, over the template's.
    name: Option<String>,
    /// Output came while it was in the background.
    output: bool,
    /// The bell rang while it was in the background.
    rang: bool,
}

/// A tab showing a tmux window, through a tmux session in control mode.
#[derive(Clone)]
struct TmuxTab {
    tmux: Tmux,
    window: u32,
    name: String,
    /// Which of our panes shows each tmux pane.
    panes: HashMap<u32, PaneId>,
}

struct PaneView {
    view: Entity<TerminalView>,
    _subscription: Subscription,
}

impl Tab {
    fn focused_view(&self) -> &Entity<TerminalView> {
        &self.panes[&self.layout.focused()].view
    }

    fn shows_tmux_window(&self, tmux: &Tmux, window: u32) -> bool {
        self.tmux
            .as_ref()
            .is_some_and(|t| t.tmux == *tmux && t.window == window)
    }

    /// The tmux session and pane of the pane in focus, in a tmux tab.
    fn focused_tmux_pane(&self) -> Option<(Tmux, u32)> {
        let info = self.tmux.as_ref()?;
        let focused = self.layout.focused();
        let pane = info.panes.iter().find(|(_, id)| **id == focused)?.0;
        Some((info.tmux.clone(), *pane))
    }
}

/// How far the mouse moves with a tab's icon held before the tab follows it.
const TAB_DRAG_THRESHOLD: f32 = 5.;
/// How far below a tab bar a dragged tab still drops into it.
const TAB_DROP_SLACK: f32 = 12.;
/// macOS has the menu bar; elsewhere the tab bar has a button for the menu.
const HAS_MENU_BUTTON: bool = !cfg!(target_os = "macos");

/// A tab being dragged by its icon.
struct TabDrag {
    index: usize,
    /// Where the mouse went down, in the window.
    start: Point<Pixels>,
    /// Whether it went far enough to be a drag rather than a click.
    moved: bool,
    target: DropTarget,
}

/// Where a dragged tab would land if let go now.
#[derive(Clone, Copy, PartialEq)]
enum DropTarget {
    /// Nowhere: letting go does nothing.
    Nowhere,
    /// In this window's tab bar, before tab `usize`.
    Here(usize),
    /// In another window's tab bar, before its tab `usize`.
    Window(AnyWindowHandle, usize),
    /// Out of every tab bar: into a window of its own, at this point on the
    /// display.
    NewWindow(Point<Pixels>),
}

/// A window's tabs and sessions without the window, to show them again in
/// another one (see [`Workspace::detach`]).
/// How long a window, or a tab that came to it, takes to settle before its
/// output marks tabs.
const QUIET_START: std::time::Duration = std::time::Duration::from_secs(2);

/// A tab being renamed.
struct Renaming {
    index: usize,
    field: Entity<TextField>,
    _subscriptions: [Subscription; 2],
}

/// A tab between windows: its layout, its sessions, its tmux window and
/// the name the user gave it.
type DetachedTab = (
    Layout,
    HashMap<PaneId, Session>,
    Option<TmuxTab>,
    Option<String>,
);

pub struct Detached {
    tabs: Vec<DetachedTab>,
    active: usize,
    next_pane: u64,
}

impl Detached {
    /// Puts the tab and pane of a session in front, if it is among these.
    pub fn select_session(&mut self, id: SessionId) -> bool {
        for (index, (layout, sessions, ..)) in self.tabs.iter_mut().enumerate() {
            if let Some((pane, _)) = sessions.iter().find(|(_, session)| session.id() == id) {
                layout.focus(*pane);
                self.active = index;
                return true;
            }
        }
        false
    }
}

/// Brings hideTerm to the front, with the tab and pane of a session if it
/// is still open: the user clicked a notification `about` it.
pub fn show_session(about: Option<SessionId>, cx: &mut App) {
    if let Some(id) = about {
        for handle in cx.windows() {
            let found = handle.update(cx, |root, window, cx| {
                let Ok(workspace) = root.downcast::<Workspace>() else {
                    return false;
                };
                workspace.update(cx, |workspace, cx| {
                    let found = !workspace.is_closing() && workspace.select_session(id, window, cx);
                    if found {
                        window.activate_window();
                    }
                    found
                })
            });
            if found.unwrap_or(false) {
                cx.activate(true);
                return;
            }
        }
        if crate::hotkey::show_session(id, cx) {
            return;
        }
    }
    cx.activate(true);
}

/// The colors of the window's own parts, taken from the focused pane's theme.
#[derive(Clone, Copy)]
pub struct Chrome {
    pub background: Hsla,
    pub bar: Hsla,
    pub hover: Hsla,
    pub text: Hsla,
    pub muted_text: Hsla,
    pub divider: Hsla,
    pub accent: Hsla,
    pub error: Hsla,
}

impl Chrome {
    pub fn from_settings(settings: &ViewSettings) -> Self {
        let palette = &settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let color = |rgb: Rgb| crate::terminal_view::to_hsla(rgb);
        Self {
            background: color(bg).opacity(settings.opacity),
            bar: color(bg.mix(fg, 0.07)).opacity(settings.opacity.max(0.85)),
            hover: color(bg.mix(fg, 0.14)),
            text: color(fg),
            // Icons and labels in it stay visible on any theme.
            muted_text: color(bg.mix(fg, 0.6).readable_on(bg.mix(fg, 0.07), 3.)),
            divider: color(bg.mix(fg, 0.25)),
            accent: color(palette.colors[4]),
            error: color(palette.colors[1]),
        }
    }
}

/// A window: tabs of terminal panes.
pub struct Workspace {
    tabs: Vec<Tab>,
    active: usize,
    next_pane: u64,
    focus_handle: FocusHandle,
    /// The divider being dragged with the mouse.
    dragging: Option<Divider>,
    palette: Option<(Entity<CommandPalette>, Subscription)>,
    /// A message hidden by the user, so it is not shown again until it changes.
    dismissed_notice: Option<String>,
    /// The blur radius last given to macOS for this window.
    #[cfg(target_os = "macos")]
    blur_radius: Option<u8>,
    /// Why the last pane could not be started, if it failed.
    spawn_error: Option<String>,
    /// The tab bar is the window's title bar.
    titlebar_tabs: bool,
    /// The tab bar shows even with one tab, so the tab has something to
    /// drag it by: in every window but the hotkey one.
    tab_bar_always: bool,
    /// The application menu is open, from its button in the tab bar
    /// (Windows and Linux, which have no menu bar).
    app_menu: bool,
    /// Where the menu button was last drawn: a press on it closes the open
    /// menu, and must not open it again.
    app_menu_button: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The tab being renamed, and the field its name is typed in.
    renaming: Option<Renaming>,
    /// Output before this, as shells redraw their screens on start, does
    /// not mark tabs.
    marks_from: std::time::Instant,
    /// A tab being dragged by its icon.
    tab_drag: Option<TabDrag>,
    /// Where a tab dragged over this window's tab bar would go, to mark it.
    drop_marker: Option<usize>,
    /// The mouse went down on a tab in the title bar: dragging it moves the
    /// window.
    window_move_armed: bool,
    /// The key this window's layout is kept under on the session server,
    /// if its shells run there.
    session_key: Option<String>,
    /// Where the window is, once it moved or was resized; kept with the
    /// layout and for the next window.
    placement: Option<crate::placement::Placement>,
    /// Saves the place a moment after the window stops moving.
    placement_save: Option<gpui::Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// What a new pane runs.
#[derive(Clone, Copy)]
enum Run<'a> {
    /// What its profile says: the shell, most often.
    Profile,
    /// This program with its arguments, in the profile's place.
    Command(&'a [String]),
    /// What another program asked for.
    Request(&'a OpenRequest),
}

impl Workspace {
    /// A window with one tab of `profile`. If its shell cannot start, the
    /// window shows why instead.
    pub fn new(profile: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.open_tab(profile, window, cx);
        workspace
    }

    /// A window with one tab of `profile`, whose shells run on the session
    /// server when there is one, and outlive the app.
    pub fn new_persistent(profile: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.make_persistent(crate::sessions::new_window_key(), window, cx);
        workspace.open_tab(profile, window, cx);
        workspace
    }

    /// A window with one tab, running what another program asked for.
    pub fn new_running(
        opened: Result<OpenRequest, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.make_persistent(crate::sessions::new_window_key(), window, cx);
        workspace.open_request(opened, window, cx);
        workspace
    }

    /// Whether the window is about to go away, its last tab gone. One that
    /// shows why its shell did not start stays.
    pub fn is_closing(&self) -> bool {
        self.tabs.is_empty() && self.spawn_error.is_none()
    }

    /// Runs what another program asked for in a new tab of the default
    /// profile, or shows why it does not.
    pub fn open_request(
        &mut self,
        opened: Result<OpenRequest, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A refusal shows again even if an equal one was dismissed.
        self.dismissed_notice = None;
        match opened {
            Ok(request) => {
                let profile = cx.global::<AppState>().default_profile();
                self.open_tab_running(&profile, Run::Request(&request), window, cx);
            }
            Err(refusal) => {
                self.spawn_error = Some(refusal);
                cx.notify();
            }
        }
    }

    /// A window as the last run left it: its tabs and splits, showing the
    /// shells still running on the session server. Shells gone meanwhile
    /// are left out; if none is left, a new tab of `profile` opens.
    pub fn reopen(
        key: String,
        saved: &crate::sessions::SavedWindow,
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.make_persistent(key, window, cx);
        workspace.placement = saved.placement.clone();
        if let Some(client) = crate::sessions::client(cx) {
            for (index, saved_tab) in saved.tabs.iter().enumerate() {
                let mut panes = HashMap::new();
                let mut focused = None;
                let tree = saved_tab.tree.to_layout(&mut |remote, profile| {
                    let (tx, rx) = futures::channel::mpsc::unbounded();
                    let pane = Pane::attach(&client, remote, move |event| {
                        let _ = tx.unbounded_send(event);
                    })
                    .inspect_err(|error| log::warn!("shell {remote} is gone: {error:#}"))
                    .ok()?;
                    let id = PaneId(workspace.next_pane);
                    workspace.next_pane += 1;
                    if remote == saved_tab.focused {
                        focused = Some(id);
                    }
                    let session = Session::new(pane, rx, profile.to_owned());
                    panes.insert(id, session);
                    Some(id)
                });
                let Some(tree) = tree else {
                    continue;
                };
                let layout = Layout::from_tree(tree, focused.unwrap_or(PaneId(u64::MAX)));
                let panes = panes
                    .into_iter()
                    .map(|(id, session)| (id, workspace.show_session(id, session, window, cx)))
                    .collect();
                if index == saved.active {
                    workspace.active = workspace.tabs.len();
                }
                workspace.tabs.push(Tab {
                    layout,
                    panes,
                    tmux: None,
                    name: saved_tab.name.clone(),
                    output: false,
                    rang: false,
                });
            }
        }
        if workspace.tabs.is_empty() {
            workspace.open_tab(profile, window, cx);
        } else {
            workspace.after_change(window, cx);
        }
        workspace
    }

    /// Runs this window's shells on the session server, keeping its layout
    /// there under `key` until the user closes it.
    fn make_persistent(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let forget = key.clone();
        window.on_window_should_close(cx, move |_, cx| {
            crate::sessions::forget_window(&forget, cx);
            true
        });
        self.session_key = Some(key);
        // Only regular windows: the hotkey window has its own place.
        self._subscriptions
            .push(cx.observe_window_bounds(window, |this, window, cx| {
                this.placement_changed(window, cx);
            }));
    }

    /// Remembers where the window is, once it has stayed there a moment.
    fn placement_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.placement = Some(crate::placement::Placement::of(window, cx));
        self.placement_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(placement) = this.placement.clone() {
                    crate::placement::remember(placement);
                }
                this.save_layout(cx);
            });
        }));
    }

    /// Gives the keyboard to the command palette if it is open, else to the
    /// active tab's focused pane.
    fn focus_active_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = match &self.palette {
            Some((palette, _)) => palette.read(cx).focus_handle().clone(),
            None => match self.tabs.get(self.active) {
                Some(tab) => tab.focused_view().read(cx).focus_handle().clone(),
                None => return,
            },
        };
        focus.focus(window, cx);
    }

    /// Keeps the tabs and splits on the session server, for the next start.
    fn save_layout(&self, cx: &App) {
        let Some(key) = &self.session_key else {
            return;
        };
        let Some(client) = crate::sessions::client(cx) else {
            return;
        };
        if self.tabs.is_empty() {
            client.remove_layout(key);
            return;
        }
        let mut saved = crate::sessions::SavedWindow {
            placement: self.placement.clone(),
            ..Default::default()
        };
        for (index, tab) in self.tabs.iter().enumerate() {
            if tab.tmux.is_some() {
                continue;
            }
            let remote = |id: PaneId| {
                let view = tab.panes.get(&id)?.view.read(cx);
                Some((view.session().remote_id()?, view.profile().to_owned()))
            };
            let Some(tree) = crate::sessions::SavedTree::from_layout(&tab.layout.tree(), &remote)
            else {
                continue;
            };
            let Some((focused, _)) = remote(tab.layout.focused()) else {
                continue;
            };
            if index == self.active {
                saved.active = saved.tabs.len();
            }
            saved.tabs.push(crate::sessions::SavedTab {
                tree,
                focused,
                name: tab.name.clone(),
            });
        }
        match serde_json::to_string(&saved) {
            Ok(json) => client.set_layout(key, json),
            Err(error) => log::error!("could not save the window's layout: {error}"),
        }
    }

    /// The tabs and sessions of a closed window, shown in this one. Sessions
    /// whose shell exited meanwhile are left out; if none is left, a new
    /// tab of `profile` opens.
    pub fn restore(
        detached: Detached,
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.next_pane = detached.next_pane;
        for (index, (mut layout, sessions, tmux, name)) in detached.tabs.into_iter().enumerate() {
            let mut panes = HashMap::new();
            let mut emptied = false;
            for (id, session) in sessions {
                if session.has_exited() {
                    emptied |= !layout.remove(id);
                } else {
                    panes.insert(id, workspace.show_session(id, session, window, cx));
                }
            }
            if emptied || panes.is_empty() {
                continue;
            }
            if index == detached.active {
                workspace.active = workspace.tabs.len();
            }
            workspace.tabs.push(Tab {
                layout,
                panes,
                tmux,
                name,
                output: false,
                rang: false,
            });
        }
        if workspace.tabs.is_empty() {
            workspace.open_tab(profile, window, cx);
        } else {
            workspace.after_change(window, cx);
        }
        workspace
    }

    /// A window showing a tab dragged out of another one. Its shells keep
    /// running on the session server when they did.
    pub fn with_moved_tab(
        tabs: Detached,
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut workspace = Self::empty(window, cx);
        workspace.make_persistent(crate::sessions::new_window_key(), window, cx);
        workspace.adopt(tabs, 0, window, cx);
        if workspace.tabs.is_empty() {
            workspace.open_tab(profile, window, cx);
        }
        workspace
    }

    /// Draws the tab bar as the window's title bar: the window was opened
    /// with a transparent one.
    pub fn with_titlebar_tabs(mut self, on: bool) -> Self {
        self.titlebar_tabs = on;
        self
    }

    /// Shows the tab bar even with one tab, as a window of its own does.
    pub fn with_tab_bar_always(mut self) -> Self {
        self.tab_bar_always = true;
        self
    }

    /// Whether the tab bar shows, and how tall it is.
    fn tab_bar_height(&self) -> f32 {
        if self.titlebar_tabs {
            TITLEBAR_HEIGHT
        } else if self.tabs.len() > 1 || self.tab_bar_always {
            TAB_BAR_HEIGHT
        } else {
            0.
        }
    }

    /// Keeps `subscription` for as long as the window is open.
    pub fn keep(&mut self, subscription: Subscription) {
        self._subscriptions.push(subscription);
    }

    /// Takes the tabs and sessions out, to show them in another window once
    /// this one is closed.
    pub fn detach(&self, cx: &App) -> Detached {
        Detached {
            tabs: self
                .tabs
                .iter()
                .map(|tab| {
                    let sessions = tab
                        .panes
                        .iter()
                        .map(|(id, pane)| (*id, pane.view.read(cx).session()))
                        .collect();
                    (
                        tab.layout.clone(),
                        sessions,
                        tab.tmux.clone(),
                        tab.name.clone(),
                    )
                })
                .collect(),
            active: self.active,
            next_pane: self.next_pane,
        }
    }

    fn empty(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        let subscriptions = vec![
            cx.observe_global_in::<AppState>(window, |this, window, cx| {
                this.refresh_settings(window, cx);
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                this.refresh_settings(window, cx);
            }),
        ];
        Self {
            tabs: Vec::new(),
            active: 0,
            next_pane: 0,
            focus_handle,
            dragging: None,
            palette: None,
            dismissed_notice: None,
            #[cfg(target_os = "macos")]
            blur_radius: None,
            spawn_error: None,
            titlebar_tabs: false,
            tab_bar_always: false,
            app_menu: false,
            app_menu_button: Default::default(),
            renaming: None,
            marks_from: std::time::Instant::now() + QUIET_START,
            tab_drag: None,
            drop_marker: None,
            window_move_armed: false,
            session_key: None,
            placement: None,
            placement_save: None,
            _subscriptions: subscriptions,
        }
    }

    // ----- Panes -----

    /// Starts a pane of `profile`. Shows why if it cannot.
    fn spawn_pane(
        &mut self,
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(PaneId, PaneView)> {
        self.spawn_pane_running(profile, Run::Profile, window, cx)
    }

    /// Starts a pane of `profile` that runs what `run` says.
    fn spawn_pane_running(
        &mut self,
        profile: &str,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(PaneId, PaneView)> {
        let mut options = cx.global::<AppState>().spawn_options(profile);
        let directory = match run {
            Run::Profile => self.inherited_directory(profile, cx),
            Run::Command(command) => {
                options.command = Some(command.to_vec());
                self.inherited_directory(profile, cx)
            }
            Run::Request(request) => {
                options.command = Some(request.command.clone());
                // It runs as asked for, with nothing added to it.
                options.shell_integration = None;
                request.directory.clone()
            }
        };
        if directory.is_some() {
            options.working_directory = directory;
        }
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let on_event = move |event| {
            let _ = tx.unbounded_send(event);
        };
        let server = self
            .session_key
            .is_some()
            .then(|| crate::sessions::client(cx))
            .flatten();
        let spawned = match server {
            // Once and no more: a server that did not answer may have
            // started it all the same.
            Some(client) if matches!(run, Run::Request(_)) => {
                Pane::spawn_remote(&client, &options, INITIAL_SIZE, on_event)
            }
            Some(client) => Pane::spawn_remote(&client, &options, INITIAL_SIZE, on_event.clone())
                .or_else(|error| {
                    log::error!("the session server could not start a shell: {error:#}");
                    Pane::spawn(&options, INITIAL_SIZE, on_event)
                }),
            None => Pane::spawn(&options, INITIAL_SIZE, on_event),
        };
        let pane = match spawned {
            Ok(pane) => pane,
            Err(error) => {
                let message = format!("Could not start {}: {error:#}", describe(&options));
                log::error!("{message}");
                self.spawn_error = Some(message);
                cx.notify();
                return None;
            }
        };
        self.spawn_error = None;
        let id = PaneId(self.next_pane);
        self.next_pane += 1;
        let session = Session::new(pane, rx, profile.to_owned());
        Some((id, self.show_session(id, session, window, cx)))
    }

    /// A view of `session` as pane `id` of this window.
    fn show_session(
        &mut self,
        id: PaneId,
        session: Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneView {
        let settings = cx
            .global::<AppState>()
            .view_settings(session.profile(), window.appearance());
        let view = cx.new(|cx| TerminalView::new(session, settings, window, cx));
        crate::tab_info::track(&view, cx);
        let subscription = cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            this.on_terminal_event(id, event, window, cx);
        });
        PaneView {
            view,
            _subscription: subscription,
        }
    }

    /// Where a new pane of `profile` starts, when it follows the pane in
    /// focus: same profile, and the profile asks for it.
    fn inherited_directory(&self, profile: &str, cx: &App) -> Option<std::path::PathBuf> {
        let state = cx.global::<AppState>();
        if !state.config.profile(profile).terminal.inherit_directory {
            return None;
        }
        let view = self.tabs.get(self.active)?.focused_view().read(cx);
        (view.profile() == profile)
            .then(|| view.working_directory())
            .flatten()
    }

    fn on_terminal_event(
        &mut self,
        id: PaneId,
        event: &TerminalViewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalViewEvent::TitleChanged | TerminalViewEvent::TabChanged => {
                self.update_title(window, cx);
                cx.notify();
            }
            TerminalViewEvent::Output | TerminalViewEvent::Bell => {
                if std::time::Instant::now() < self.marks_from {
                    return;
                }
                let Some(index) = self.tabs.iter().position(|tab| tab.layout.contains(id)) else {
                    return;
                };
                if index == self.active {
                    return;
                }
                let tab = &mut self.tabs[index];
                let mark = if matches!(event, TerminalViewEvent::Bell) {
                    &mut tab.rang
                } else {
                    &mut tab.output
                };
                if !std::mem::replace(mark, true) {
                    cx.notify();
                }
            }
            TerminalViewEvent::Focused => {
                if let Some(tab) = self.tabs.get_mut(self.active)
                    && tab.layout.contains(id)
                    && tab.layout.focused() != id
                {
                    tab.layout.focus(id);
                    self.update_title(window, cx);
                    cx.notify();
                }
            }
            TerminalViewEvent::Exited => self.close_pane_id(id, window, cx),
            TerminalViewEvent::TmuxStarted(_) => cx.notify(),
            TerminalViewEvent::Tmux(event) => self.on_tmux_event(id, event.clone(), window, cx),
            TerminalViewEvent::OpenTab(command) => {
                let profile = self
                    .tabs
                    .iter()
                    .find_map(|tab| tab.panes.get(&id))
                    .map(|pane| pane.view.read(cx).profile().to_owned());
                if let Some(profile) = profile {
                    self.open_tab_running(&profile, Run::Command(command), window, cx);
                }
            }
        }
    }

    fn close_pane_id(&mut self, id: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.layout.contains(id)) else {
            return;
        };
        let tab = &mut self.tabs[index];
        let gateway = tab
            .panes
            .get(&id)
            .and_then(|p| p.view.read(cx).tmux_session());
        if tab.layout.remove(id) {
            tab.panes.remove(&id);
        } else {
            self.tabs.remove(index);
            if self.active > index || self.active >= self.tabs.len() {
                self.active = self.active.saturating_sub(1);
            }
        }
        if let Some(tmux) = gateway {
            self.end_tmux(&tmux);
        }
        self.after_change(window, cx);
    }

    /// Closes the pane in focus; in a tmux tab, asks tmux to.
    fn close_focused_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if let Some((tmux, pane)) = tab.focused_tmux_pane() {
            tmux.kill_pane(pane);
            return;
        }
        let id = tab.layout.focused();
        self.close_pane_id(id, window, cx);
    }

    // ----- tmux -----

    /// Leaves control mode for good when its pane goes, and closes the
    /// tabs of its windows.
    fn end_tmux(&mut self, tmux: &Tmux) {
        tmux.detach_client();
        self.drop_tmux_tabs(tmux);
    }

    fn drop_tmux_tabs(&mut self, tmux: &Tmux) {
        let mut index = 0;
        self.tabs.retain(|tab| {
            let keep = tab.tmux.as_ref().is_none_or(|t| t.tmux != *tmux);
            if !keep && index < self.active {
                self.active -= 1;
            }
            index += 1;
            keep
        });
    }

    /// Shows pane `pane` of `tmux` as a new pane of this window.
    fn show_tmux_pane(
        &mut self,
        tmux: &Tmux,
        pane: u32,
        size: (u16, u16),
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (PaneId, PaneView) {
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let pane = Pane::tmux(tmux, pane, size.0, size.1, move |event| {
            let _ = tx.unbounded_send(event);
        });
        let id = PaneId(self.next_pane);
        self.next_pane += 1;
        let session = Session::new(pane, rx, profile.to_owned());
        (id, self.show_session(id, session, window, cx))
    }

    fn tmux_tab_index(&self, tmux: &Tmux, tmux_window: u32) -> Option<usize> {
        self.tabs
            .iter()
            .position(|tab| tab.shows_tmux_window(tmux, tmux_window))
    }

    /// News from the tmux session running in pane `gateway`.
    fn on_tmux_event(
        &mut self,
        gateway: PaneId,
        event: TmuxEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event == TmuxEvent::Ended {
            self.tabs
                .retain(|tab| tab.tmux.as_ref().is_none_or(|t| !t.tmux.has_ended()));
            self.after_change(window, cx);
            return;
        }
        let Some(view) = self
            .tabs
            .iter()
            .find_map(|tab| tab.panes.get(&gateway))
            .map(|pane| pane.view.clone())
        else {
            return;
        };
        let (tmux, profile) = {
            let view = view.read(cx);
            (view.tmux_session(), view.profile().to_owned())
        };
        let Some(tmux) = tmux else {
            return;
        };
        match event {
            TmuxEvent::WindowAdded {
                window: tmux_window,
                name,
                layout,
            } => {
                if self.tmux_tab_index(&tmux, tmux_window).is_some() {
                    return;
                }
                let mut ids = HashMap::new();
                let mut panes = HashMap::new();
                for (pane, cols, rows) in layout.pane_sizes() {
                    let (id, view) =
                        self.show_tmux_pane(&tmux, pane, (cols, rows), &profile, window, cx);
                    ids.insert(pane, id);
                    panes.insert(id, view);
                }
                self.tabs.push(Tab {
                    layout: layout.to_layout(&|pane| ids[&pane], None),
                    panes,
                    tmux: Some(TmuxTab {
                        tmux,
                        window: tmux_window,
                        name,
                        panes: ids,
                    }),
                    name: None,
                    output: false,
                    rang: false,
                });
                self.active = self.tabs.len() - 1;
                self.after_change(window, cx);
            }
            TmuxEvent::LayoutChanged {
                window: tmux_window,
                layout,
            } => {
                let Some(index) = self.tmux_tab_index(&tmux, tmux_window) else {
                    return;
                };
                self.relayout_tmux_tab(index, &layout, &profile, window, cx);
            }
            TmuxEvent::WindowRenamed {
                window: tmux_window,
                name,
            } => {
                if let Some(index) = self.tmux_tab_index(&tmux, tmux_window)
                    && let Some(info) = &mut self.tabs[index].tmux
                {
                    info.name = name;
                    self.update_title(window, cx);
                    cx.notify();
                }
            }
            TmuxEvent::WindowClosed {
                window: tmux_window,
            } => {
                if let Some(index) = self.tmux_tab_index(&tmux, tmux_window) {
                    self.tabs.remove(index);
                    if self.active > index || self.active >= self.tabs.len() {
                        self.active = self.active.saturating_sub(1);
                    }
                    self.after_change(window, cx);
                }
            }
            TmuxEvent::PaneFocused {
                window: tmux_window,
                pane,
            } => {
                if let Some(index) = self.tmux_tab_index(&tmux, tmux_window) {
                    let tab = &mut self.tabs[index];
                    if let Some(id) = tab.tmux.as_ref().and_then(|t| t.panes.get(&pane))
                        && tab.layout.focused() != *id
                    {
                        tab.layout.focus(*id);
                        if index == self.active {
                            self.after_change(window, cx);
                        }
                    }
                }
            }
            TmuxEvent::WindowFocused {
                window: tmux_window,
            } => {
                if let Some(index) = self.tmux_tab_index(&tmux, tmux_window) {
                    self.select_tab(index, window, cx);
                }
            }
            TmuxEvent::Ended => {}
        }
    }

    /// Brings tab `index` in line with its tmux window's new layout: panes
    /// that came get views, panes that went lose theirs.
    fn relayout_tmux_tab(
        &mut self,
        index: usize,
        layout: &TmuxLayout,
        profile: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(info) = self.tabs[index].tmux.clone() else {
            return;
        };
        let wanted = layout.pane_sizes();
        let mut ids = info.panes.clone();
        let tab = &mut self.tabs[index];
        ids.retain(|pane, id| {
            let keep = wanted.iter().any(|(p, _, _)| p == pane);
            if !keep {
                tab.panes.remove(id);
            }
            keep
        });
        let focused = tab.focused_tmux_pane().map(|(_, pane)| pane);
        let mut added = None;
        for (pane, cols, rows) in wanted {
            if ids.contains_key(&pane) {
                continue;
            }
            let (id, view) =
                self.show_tmux_pane(&info.tmux, pane, (cols, rows), profile, window, cx);
            ids.insert(pane, id);
            self.tabs[index].panes.insert(id, view);
            added = Some(pane);
        }
        let tab = &mut self.tabs[index];
        // A new pane is one the user just split off: it gets focus, as in tmux.
        tab.layout = layout.to_layout(&|pane| ids[&pane], added.or(focused));
        if let Some(info) = &mut tab.tmux {
            info.panes = ids;
        }
        if index == self.active {
            self.after_change(window, cx);
        } else {
            cx.notify();
        }
    }

    /// Brings focus, titles and dimming in line after tabs or panes changed,
    /// and closes the window once the last tab is gone.
    fn after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_layout(cx);
        if self.tabs.is_empty() {
            crate::close_window(window, cx);
            return;
        }
        self.active = self.active.min(self.tabs.len() - 1);
        let tab = &mut self.tabs[self.active];
        tab.output = false;
        tab.rang = false;
        let tab = &self.tabs[self.active];
        let split = tab.layout.len() > 1 && tab.layout.zoomed().is_none();
        for pane in tab.panes.values() {
            pane.view
                .update(cx, |view, cx| view.set_dim_unfocused(split, cx));
        }
        if self.palette.is_none() {
            let focus = tab.focused_view().read(cx).focus_handle().clone();
            focus.focus(window, cx);
        }
        self.update_title(window, cx);
        cx.notify();
    }

    fn update_title(&self, window: &mut Window, cx: &App) {
        if let Some(tab) = self.tabs.get(self.active) {
            window.set_window_title(&tab_title(tab, self.active, cx));
        }
    }

    fn open_tab(&mut self, profile: &str, window: &mut Window, cx: &mut Context<Self>) {
        // From a tmux tab, a new tab is a new tmux window.
        if let Some(info) = self.tabs.get(self.active).and_then(|tab| tab.tmux.as_ref()) {
            info.tmux.new_window();
            return;
        }
        self.open_tab_running(profile, Run::Profile, window, cx);
    }

    fn open_tab_running(
        &mut self,
        profile: &str,
        run: Run,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((id, pane)) = self.spawn_pane_running(profile, run, window, cx) else {
            return;
        };
        self.tabs.push(Tab {
            layout: Layout::new(id),
            panes: HashMap::from([(id, pane)]),
            tmux: None,
            name: None,
            output: false,
            rang: false,
        });
        self.active = self.tabs.len() - 1;
        self.after_change(window, cx);
    }

    fn split(&mut self, axis: Axis, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(self.active) else {
            return;
        };
        if let Some((tmux, pane)) = tab.focused_tmux_pane() {
            tmux.split(pane, axis);
            return;
        }
        let profile = tab.focused_view().read(cx).profile().to_owned();
        let Some((id, pane)) = self.spawn_pane(&profile, window, cx) else {
            return;
        };
        let tab = &mut self.tabs[self.active];
        let target = tab.layout.focused();
        tab.layout.split(target, axis, id);
        tab.panes.insert(id, pane);
        self.after_change(window, cx);
    }

    /// The area panes share, in the pane area's own coordinates.
    fn pane_area(&self, window: &Window) -> Rect {
        let size = window.viewport_size();
        let top = self.tab_bar_height();
        Rect::new(0., 0., f32::from(size.width), f32::from(size.height) - top)
    }

    fn with_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Layout, Rect),
    ) {
        let area = self.pane_area(window);
        if let Some(tab) = self.tabs.get_mut(self.active) {
            change(&mut tab.layout, area);
            self.after_change(window, cx);
        }
    }

    fn focus_direction(
        &mut self,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.with_layout(window, cx, |layout, area| {
            if let Some(next) = layout.neighbor(layout.focused(), direction, area) {
                layout.focus(next);
            }
        });
    }

    fn focus_cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        self.with_layout(window, cx, |layout, _| {
            let panes = layout.panes();
            let i = panes
                .iter()
                .position(|&p| p == layout.focused())
                .unwrap_or(0);
            let next = (i as isize + step).rem_euclid(panes.len() as isize) as usize;
            layout.focus(panes[next]);
        });
    }

    fn resize(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        self.with_layout(window, cx, |layout, _| {
            layout.resize(layout.focused(), direction, RESIZE_STEP);
        });
    }

    fn select_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index < self.tabs.len() {
            self.active = index;
            self.after_change(window, cx);
        }
    }

    /// Goes to the tab and pane showing a session, if they are here.
    fn select_session(
        &mut self,
        id: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let found = self.tabs.iter().enumerate().find_map(|(index, tab)| {
            let pane = tab
                .panes
                .iter()
                .find(|(_, pane)| pane.view.read(cx).session().id() == id)?;
            Some((index, *pane.0))
        });
        let Some((index, pane)) = found else {
            return false;
        };
        self.tabs[index].layout.focus(pane);
        self.select_tab(index, window, cx);
        true
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        self.renaming = None;
        if let Some(info) = &tab.tmux {
            info.tmux.kill_window(info.window);
            return;
        }
        let gateways: Vec<Tmux> = tab
            .panes
            .values()
            .filter_map(|pane| pane.view.read(cx).tmux_session())
            .collect();
        self.tabs.remove(index);
        if self.active > index {
            self.active -= 1;
        }
        for tmux in gateways {
            self.end_tmux(&tmux);
        }
        self.after_change(window, cx);
    }

    /// Gives every view the current settings, after the config, the font
    /// size or the system's appearance changed.
    fn refresh_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let appearance = window.appearance();
        for tab in &self.tabs {
            for pane in tab.panes.values() {
                pane.view.update(cx, |view, cx| {
                    let settings = ViewSettings::of(view.profile(), appearance, cx);
                    view.set_settings(settings, cx);
                });
            }
        }
        window.set_background_appearance(cx.global::<AppState>().window_background());
        cx.notify();
    }

    // ----- Dragging tabs -----

    /// Tab `index`'s icon, which drags the tab: to another place in the
    /// bar, into another window's bar, or out into a window of its own.
    fn tab_handle(
        &self,
        index: usize,
        chrome: Chrome,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let held = self
            .tab_drag
            .as_ref()
            .is_some_and(|drag| drag.index == index);
        div()
            .id(("tab-handle", index))
            .group("tab-handle")
            .flex_none()
            .p(px(3.))
            .rounded(px(5.))
            .cursor(if held {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .hover(|handle| handle.bg(chrome.accent.opacity(0.2)))
            .when(held, |handle| handle.bg(chrome.accent.opacity(0.32)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.start_tab_drag(index, event.position, cx);
                }),
            )
            .child(self.tab_glyph(index, chrome, active || held, cx))
    }

    /// The icon of what runs in tab `index`, or the terminal's.
    fn tab_glyph(&self, index: usize, chrome: Chrome, lit: bool, cx: &App) -> gpui::Svg {
        let icon = self
            .tabs
            .get(index)
            .filter(|tab| tab.tmux.is_none())
            .map(|tab| tab.focused_view().read(cx))
            .filter(|view| view.settings().tabs.program_icon)
            .map_or(Icon::Terminal, |view| {
                crate::tab_info::program_icon(view.job())
            });
        let color = if lit {
            chrome.accent
        } else {
            chrome.muted_text
        };
        crate::icons::icon(icon, px(15.), color)
            // Lights up under the mouse, as something to grab.
            .group_hover("tab-handle", move |glyph| glyph.text_color(chrome.accent))
    }

    /// Opens tab `index`'s name for editing, in place.
    fn start_rename(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(index) else {
            return;
        };
        let name = tab_name(tab, index, cx);
        let chrome = self.chrome(cx);
        let colors = FieldColors {
            text: chrome.text,
            placeholder: chrome.muted_text,
            background: chrome.background.opacity(1.),
            border: chrome.divider,
            focus: chrome.accent,
        };
        let field = cx.new(|cx| {
            let mut field = TextField::new(&name, "Name from settings", colors, window, cx);
            field.compact();
            field
        });
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            TextFieldEvent::Confirmed => this.finish_rename(true, window, cx),
            TextFieldEvent::Cancelled => this.finish_rename(false, window, cx),
            TextFieldEvent::Edited => {}
        });
        let focus = field.read(cx).focus_handle().clone();
        let blur = cx.on_blur(&focus, window, |this, window, cx| {
            this.finish_rename(true, window, cx);
        });
        self.active = index;
        focus.focus(window, cx);
        self.renaming = Some(Renaming {
            index,
            field,
            _subscriptions: [events, blur],
        });
        cx.notify();
    }

    /// Gives the tab being renamed what was typed (`keep`), or leaves its
    /// name. An empty name goes back to the template.
    fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(renaming) = self.renaming.take() else {
            return;
        };
        if keep && let Some(tab) = self.tabs.get_mut(renaming.index) {
            let text = renaming.field.read(cx).text().trim().to_owned();
            let template = tab_name_from_template(tab, renaming.index, cx);
            // Typing the name it had anyway does not pin it.
            tab.name = (!text.is_empty() && text != template).then_some(text);
        }
        self.after_change(window, cx);
    }

    /// The mouse went down on tab `index`'s icon.
    fn start_tab_drag(&mut self, index: usize, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.tab_drag = Some(TabDrag {
            index,
            start: position,
            moved: false,
            target: DropTarget::Nowhere,
        });
        cx.notify();
    }

    fn on_tab_drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.tab_drag else {
            return;
        };
        if !drag.moved {
            let moved = event.position - drag.start;
            if moved.x.abs().max(moved.y.abs()) < px(TAB_DRAG_THRESHOLD) {
                return;
            }
            drag.moved = true;
        }
        let index = drag.index;
        let target = self.drop_target(index, event.position, window, cx);
        self.set_drop_target(target, cx);
        cx.notify();
    }

    fn end_tab_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.tab_drag.take() else {
            return;
        };
        self.set_drop_target(DropTarget::Nowhere, cx);
        cx.notify();
        if !drag.moved {
            self.select_tab(drag.index, window, cx);
            return;
        }
        match drag.target {
            DropTarget::Nowhere => {}
            DropTarget::Here(to) => self.move_tab(drag.index, to, window, cx),
            DropTarget::Window(handle, at) => {
                let Some(tabs) = self.take_tab(drag.index, cx) else {
                    return;
                };
                let moved = handle.update(cx, |root, target, cx| {
                    if let Ok(workspace) = root.downcast::<Workspace>() {
                        workspace.update(cx, |workspace, cx| {
                            workspace.adopt(tabs, at, target, cx);
                        });
                    }
                    target.activate_window();
                });
                if moved.is_err() {
                    log::warn!("the window the tab was dropped on is gone");
                }
                self.after_change(window, cx);
            }
            DropTarget::NewWindow(at) => {
                let Some(tabs) = self.take_tab(drag.index, cx) else {
                    return;
                };
                // The new window opens with its tab under the mouse, as
                // large as this one.
                let size = window.bounds().size;
                let grab = point(px(TRAFFIC_LIGHTS_WIDTH + 40.), px(TITLEBAR_HEIGHT / 2.));
                let bounds = Bounds::new(at - grab, size);
                let display = window.display(cx).map(|display| display.id());
                crate::open_moved_tab(tabs, bounds, display, cx);
                self.after_change(window, cx);
            }
        }
    }

    /// Where tab `index`, dragged to `position` in this window, would go.
    fn drop_target(
        &self,
        index: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> DropTarget {
        let movable = self.tab_can_leave(index, cx);
        if let Some(at) = self.bar_drop_index(position, window) {
            return DropTarget::Here(at);
        }
        let display = window.display(cx).map(|display| display.id());
        let global = window.bounds().origin + point(px(0.), content_top(window)) + position;
        // Wayland keeps where windows are from the application, so a point
        // cannot be matched to another window: the tab goes to a window of
        // its own, and Merge All Windows brings tabs together.
        if movable && cx.compositor_name() != "Wayland" {
            let me = window.window_handle();
            // Front to back where the system says; on X11 it does not.
            let mut windows = cx.window_stack().unwrap_or_default();
            for handle in cx.windows() {
                if !windows.contains(&handle) {
                    windows.push(handle);
                }
            }
            for handle in windows {
                if handle == me {
                    continue;
                }
                let at = handle
                    .update(cx, |root, target, cx| {
                        let workspace = root.downcast::<Workspace>().ok()?;
                        workspace.read(cx).bar_drop_at(global, display, target, cx)
                    })
                    .ok()
                    .flatten();
                if let Some(at) = at {
                    return DropTarget::Window(handle, at);
                }
            }
        }
        // Out of every tab bar: a window of its own, unless it is this
        // window's only tab.
        if movable && self.tabs.len() > 1 {
            DropTarget::NewWindow(global)
        } else {
            DropTarget::Nowhere
        }
    }

    /// Whether tab `index` can go to another window: tmux tabs, and panes
    /// running tmux, belong to this one.
    fn tab_can_leave(&self, index: usize, cx: &App) -> bool {
        self.tabs.get(index).is_some_and(|tab| {
            tab.tmux.is_none()
                && tab
                    .panes
                    .values()
                    .all(|pane| pane.view.read(cx).tmux_session().is_none())
        })
    }

    /// Where a tab dropped at `position` in this window goes in its tab
    /// bar, if that is on the bar.
    fn bar_drop_index(&self, position: Point<Pixels>, window: &Window) -> Option<usize> {
        let height = match self.tab_bar_height() {
            0. => TAB_BAR_HEIGHT,
            height => height,
        };
        let width = window.viewport_size().width.as_f32();
        let (x, y) = (position.x.as_f32(), position.y.as_f32());
        if x < 0. || x > width || y < -content_top(window).as_f32() || y > height + TAB_DROP_SLACK {
            return None;
        }
        let (start, end) = self.tab_span(window);
        let count = self.tabs.len().max(1);
        if self.titlebar_tabs && self.tabs.len() == 1 {
            return Some(usize::from(x > (start + end) / 2.));
        }
        let tab_width = ((end - start) / count as f32).max(1.);
        Some((((x - start) / tab_width).round().max(0.) as usize).min(self.tabs.len()))
    }

    /// Where a tab dropped at `global`, a point on `display`, goes in this
    /// window's tab bar, if that is on it.
    fn bar_drop_at(
        &self,
        global: Point<Pixels>,
        display: Option<DisplayId>,
        window: &Window,
        cx: &App,
    ) -> Option<usize> {
        if window.display(cx).map(|display| display.id()) != display {
            return None;
        }
        let local = global - window.bounds().origin - point(px(0.), content_top(window));
        self.bar_drop_index(local, window)
    }

    /// Where the tabs start and end across the tab bar, in pixels.
    fn tab_span(&self, window: &Window) -> (f32, f32) {
        let width = window.viewport_size().width.as_f32();
        let start = if self.titlebar_tabs && cfg!(target_os = "macos") && !window.is_fullscreen() {
            TRAFFIC_LIGHTS_WIDTH
        } else {
            0.
        };
        let mut trailing = TAB_BAR_HEIGHT;
        if HAS_MENU_BUTTON {
            trailing += TAB_BAR_HEIGHT;
        }
        if self.titlebar_tabs {
            trailing += 28.;
            if crate::chrome::draws_captions(window, true) {
                trailing += 3. * crate::chrome::CAPTION_BUTTON_WIDTH;
            }
        }
        (start, (width - trailing).max(start + 1.))
    }

    /// Marks where the dragged tab would land, here or in another window.
    fn set_drop_target(&mut self, target: DropTarget, cx: &mut Context<Self>) {
        let Some(drag) = &mut self.tab_drag else {
            if let DropTarget::Nowhere = target {
                self.drop_marker = None;
            }
            return;
        };
        let old = std::mem::replace(&mut drag.target, target);
        if old == target {
            return;
        }
        let mark = |handle: AnyWindowHandle, marker: Option<usize>, cx: &mut App| {
            let _ = handle.update(cx, |root, _, cx| {
                if let Ok(workspace) = root.downcast::<Workspace>() {
                    workspace.update(cx, |workspace, cx| {
                        workspace.drop_marker = marker;
                        cx.notify();
                    });
                }
            });
        };
        if let DropTarget::Window(handle, _) = old {
            mark(handle, None, cx);
        }
        self.drop_marker = None;
        match target {
            DropTarget::Here(at) => self.drop_marker = Some(at),
            DropTarget::Window(handle, at) => mark(handle, Some(at), cx),
            DropTarget::Nowhere | DropTarget::NewWindow(_) => {}
        }
    }

    /// Moves tab `from` to before tab `to`, in this window.
    fn move_tab(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        if from >= self.tabs.len() {
            return;
        }
        let to = if to > from { to - 1 } else { to }.min(self.tabs.len() - 1);
        let active = self.active;
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.active = if active == from {
            to
        } else {
            let mut active = active;
            if from < active {
                active -= 1;
            }
            if to <= active {
                active += 1;
            }
            active
        };
        self.after_change(window, cx);
    }

    /// Takes tab `index` out of this window, its shells still running, to
    /// show it in another.
    fn take_tab(&mut self, index: usize, cx: &App) -> Option<Detached> {
        if index >= self.tabs.len() {
            return None;
        }
        let tab = self.tabs.remove(index);
        if self.active > index {
            self.active -= 1;
        }
        let sessions = tab
            .panes
            .iter()
            .map(|(id, pane)| (*id, pane.view.read(cx).session()))
            .collect();
        Some(Detached {
            tabs: vec![(tab.layout, sessions, None, tab.name)],
            active: 0,
            next_pane: 0,
        })
    }

    /// Shows `tabs`, taken from another window, here, from tab `at` on.
    fn adopt(&mut self, tabs: Detached, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let mut at = at.min(self.tabs.len());
        let mut first = None;
        for (mut layout, sessions, _, name) in tabs.tabs {
            let mut ids = HashMap::new();
            let mut panes = HashMap::new();
            for (old, session) in sessions {
                if session.has_exited() {
                    layout.remove(old);
                    continue;
                }
                let id = PaneId(self.next_pane);
                self.next_pane += 1;
                ids.insert(old, id);
                panes.insert(id, self.show_session(id, session, window, cx));
            }
            let Some(tree) = renumber(layout.tree(), &ids) else {
                continue;
            };
            let focused = ids
                .get(&layout.focused())
                .copied()
                .or_else(|| ids.values().next().copied());
            let Some(focused) = focused else {
                continue;
            };
            self.tabs.insert(
                at,
                Tab {
                    layout: Layout::from_tree(tree, focused),
                    panes,
                    tmux: None,
                    name,
                    output: false,
                    rang: false,
                },
            );
            first.get_or_insert(at);
            at += 1;
        }
        if let Some(first) = first {
            self.active = first;
            self.after_change(window, cx);
        }
    }

    // ----- Command palette -----

    fn toggle_palette(
        &mut self,
        _: &ToggleCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        let chrome = self.chrome(cx);
        let palette = cx.new(|cx| CommandPalette::new(chrome, cx));
        let subscription =
            cx.subscribe_in(&palette, window, |this, _, event, window, cx| match event {
                PaletteEvent::Dismissed => this.close_palette(window, cx),
                PaletteEvent::Run(item) => {
                    let item = item.clone();
                    this.close_palette(window, cx);
                    this.run_palette_item(item, window, cx);
                }
            });
        let focus = palette.read(cx).focus_handle().clone();
        focus.focus(window, cx);
        self.palette = Some((palette, subscription));
        cx.notify();
    }

    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        self.after_change(window, cx);
    }

    fn run_palette_item(&mut self, item: PaletteItem, window: &mut Window, cx: &mut Context<Self>) {
        match item {
            PaletteItem::Command(command) => {
                // Run it from the focused pane, as if its keys were pressed.
                let action = (command.action)();
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            PaletteItem::Theme(name) => {
                cx.update_global::<AppState, _>(|state, _| state.theme_override = Some(name));
            }
            PaletteItem::Profile(profile) => self.open_tab(&profile, window, cx),
        }
    }

    fn chrome(&self, cx: &App) -> Chrome {
        let settings = match self.tabs.get(self.active) {
            Some(tab) => tab.focused_view().read(cx).settings().clone(),
            None => {
                let state = cx.global::<AppState>();
                state.view_settings(&state.default_profile(), gpui::WindowAppearance::Dark)
            }
        };
        Chrome::from_settings(&settings)
    }

    // ----- Dividers -----

    fn on_divider_drag(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(divider) = self.dragging.clone() else {
            return;
        };
        if !event.dragging() {
            self.dragging = None;
            self.save_layout(cx);
            return;
        }
        let top = self.tab_bar_height();
        let position = match divider.axis {
            Axis::Horizontal => f32::from(event.position.x),
            Axis::Vertical => f32::from(event.position.y) - top,
        };
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.layout.drag_divider(&divider, position);
        }
        let _ = window;
        cx.notify();
    }

    // ----- Drawing -----

    fn render_tab_bar(
        &self,
        chrome: Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let titlebar = self.titlebar_tabs;
        // In the title bar, one tab is just the window's title.
        let lone_title: Option<SharedString> =
            (titlebar && self.tabs.len() == 1).then(|| tab_title(&self.tabs[0], 0, cx).into());
        // Renaming the lone tab: the field takes the title's place, out of
        // the area that moves the window.
        let lone_field = lone_title
            .as_ref()
            .and(self.renaming.as_ref())
            .map(|renaming| rename_field(&renaming.field));
        let shown_title = lone_title.clone().filter(|_| lone_field.is_none());
        // Each of the first nine tabs shows the keys that go to it.
        let shortcuts = crate::keys::shortcuts(cx);
        let tab_keys = |i: usize| -> Option<String> {
            (i < 9)
                .then(|| {
                    shortcuts
                        .get(format!("select_tab_{}", i + 1).as_str())
                        .cloned()
                })
                .flatten()
        };
        let marker = self.drop_marker;
        let count = self.tabs.len();
        // The tab being dragged out fades, to show it is leaving.
        let leaving = self
            .tab_drag
            .as_ref()
            .filter(|drag| drag.moved && !matches!(drag.target, DropTarget::Here(_)))
            .map(|drag| drag.index);
        let moves_window = titlebar && cfg!(target_os = "macos");
        let tabs = self
            .tabs
            .iter()
            .enumerate()
            .filter(|_| lone_title.is_none())
            .map(|(i, tab)| {
                let active = i == self.active;
                let title: SharedString = tab_title(tab, i, cx).into();
                let tabs_settings = tab.focused_view().read(cx).settings().tabs.clone();
                let keys = tab_keys(i).filter(|_| tabs_settings.shortcuts);
                let marks = (tabs_settings.activity && !active).then(|| {
                    if tab.rang {
                        Some(crate::icons::icon(Icon::Bell, px(11.), chrome.accent))
                    } else if tab.output {
                        Some(crate::icons::icon(Icon::Dot, px(10.), chrome.accent))
                    } else {
                        None
                    }
                });
                let field = self
                    .renaming
                    .as_ref()
                    .filter(|renaming| renaming.index == i)
                    .map(|renaming| rename_field(&renaming.field));
                let handle = self.tab_handle(i, chrome, active, cx);
                div()
                    .id(("tab", i))
                    .group("tab")
                    .flex_1()
                    .min_w(px(60.))
                    .h_full()
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_1()
                    .border_r_1()
                    .border_color(chrome.divider.opacity(0.5))
                    .text_color(if active {
                        chrome.text
                    } else {
                        chrome.muted_text
                    })
                    .relative()
                    .when(active, |tab| {
                        tab.bg(chrome.background).child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(2.))
                                .bg(chrome.accent),
                        )
                    })
                    .when(!active, |tab| tab.hover(|tab| tab.bg(chrome.hover)))
                    .when(leaving == Some(i), |tab| tab.opacity(0.4))
                    .when(marker == Some(i), |tab| {
                        tab.child(drop_line(chrome).left(px(-1.)))
                    })
                    .when(marker == Some(count) && i + 1 == count, |tab| {
                        tab.child(drop_line(chrome).right(px(-1.)))
                    })
                    // In the title bar, dragging a tab moves the window, as
                    // the rest of a title bar does; its icon moves the tab.
                    .when(moves_window, |tab| {
                        tab.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                // A double click renames the tab.
                                if event.click_count >= 2 {
                                    this.start_rename(i, window, cx);
                                } else {
                                    this.window_move_armed = true;
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseUpEvent, _, _| {
                                this.window_move_armed = false;
                            }),
                        )
                        .on_mouse_move(cx.listener(
                            |this, event: &MouseMoveEvent, window, _| {
                                if this.window_move_armed
                                    && event.pressed_button == Some(MouseButton::Left)
                                {
                                    this.window_move_armed = false;
                                    window.start_window_move();
                                }
                            },
                        ))
                    })
                    .when(!moves_window, |tab| {
                        tab.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                if event.click_count >= 2 {
                                    this.start_rename(i, window, cx);
                                }
                            }),
                        )
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.select_tab(i, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.close_tab(i, window, cx);
                        }),
                    )
                    .child(handle)
                    .when_some(field, |tab, field| tab.child(field))
                    .when(self.renaming.as_ref().is_none_or(|r| r.index != i), |tab| {
                        tab.child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_center()
                                .child(title),
                        )
                    })
                    .children(marks.flatten())
                    .children(keys.map(|keys| {
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(chrome.muted_text)
                            .group_hover("tab", |keys| keys.invisible())
                            .child(keys)
                    }))
                    .child(
                        div()
                            .id(("close-tab", i))
                            .group(SharedString::from(format!("close-tab-{i}")))
                            .w(px(18.))
                            .h(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_sm()
                            .text_color(chrome.muted_text)
                            .invisible()
                            .group_hover("tab", |close| close.visible())
                            .hover(|close| close.bg(chrome.hover).text_color(chrome.text))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(i, window, cx);
                            }))
                            .child(muted_icon(Icon::Close, format!("close-tab-{i}"), chrome)),
                    )
            })
            .collect::<Vec<_>>();
        let height = self.tab_bar_height();
        let leading =
            (titlebar && cfg!(target_os = "macos") && !window.is_fullscreen()).then(|| {
                title_drag_area(
                    "title-lights",
                    div().flex_none().w(px(TRAFFIC_LIGHTS_WIDTH)).h_full(),
                )
            });
        // The free part of a title bar moves the window.
        // With tabs, they fill the bar, as in iTerm, leaving a sliver to
        // grab; alone, the title takes the room.
        // The lone tab's icon sits beside the title, not on it: on Windows
        // the system takes a press anywhere in a drag area to move the
        // window, and the tab could not be dragged back into another one.
        let lone_handle = lone_title.is_some().then(|| {
            div()
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .pl_2()
                .relative()
                .when(marker == Some(0), |area| {
                    area.child(drop_line(chrome).left(px(0.)))
                })
                .child(self.tab_handle(0, chrome, true, cx))
        });
        let filler = titlebar.then(|| {
            title_drag_area(
                "title-free",
                div()
                    .when(shown_title.is_some(), |area| area.flex_1())
                    .when(shown_title.is_none(), |area| area.flex_none().w(px(28.)))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(lone_title.is_some(), |area| {
                        area.justify_start().px_2().gap_2()
                    })
                    .relative()
                    .when(lone_title.is_some() && marker == Some(1), |area| {
                        area.child(drop_line(chrome).right(px(0.)))
                    })
                    .text_color(chrome.text)
                    .children(shown_title.clone().map(|title| {
                        div().flex().items_center().gap_2().overflow_hidden().child(
                            div()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(title),
                        )
                    })),
            )
        });
        let session = self.session_key.clone();
        let captions = (titlebar && crate::chrome::draws_captions(window, true)).then(|| {
            crate::chrome::caption_buttons(
                window,
                crate::chrome::Captions {
                    minimize: true,
                    maximize: true,
                    text: chrome.text,
                    hover: chrome.hover,
                },
                move |window, cx| {
                    if let Some(key) = &session {
                        crate::sessions::forget_window(key, cx);
                    }
                    crate::close_window(window, cx);
                },
            )
        });
        let menu = HAS_MENU_BUTTON.then(|| self.menu_button(chrome, height, cx));
        let bar = div()
            .flex()
            .flex_none()
            .h(px(height))
            .w_full()
            .bg(chrome.bar)
            // A tab dragged over the bar would land here.
            .when(marker.is_some(), |bar| bar.bg(chrome.accent.opacity(0.14)))
            .text_sm()
            .border_b_1()
            .border_color(chrome.divider.opacity(0.5))
            .children(leading)
            .children(tabs)
            .children(lone_handle)
            .children(lone_field.map(|field| div().flex_1().px_2().child(field)));
        // Alone with the title, the buttons keep to the side.
        let bar = if lone_title.is_some() {
            bar.children(filler)
                .child(new_tab_button(chrome, cx))
                .children(menu)
        } else {
            bar.child(new_tab_button(chrome, cx))
                .children(menu)
                .children(filler)
        };
        bar.children(captions)
    }

    /// The button that opens the application menu, where macOS would have
    /// the menu bar.
    fn menu_button(
        &self,
        chrome: Chrome,
        bar_height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let open = self.app_menu;
        let line = || div().w(px(12.)).h(px(1.5)).rounded(px(1.)).bg(chrome.text);
        let bounds = self.app_menu_button.clone();
        div()
            .id("app-menu")
            .flex_none()
            .w(px(TAB_BAR_HEIGHT))
            .h_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .relative()
            .opacity(if open { 1. } else { 0.75 })
            .when(open, |button| button.bg(chrome.hover))
            .hover(|button| button.bg(chrome.hover).opacity(1.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.app_menu = !this.app_menu;
                    cx.notify();
                }),
            )
            .child(
                canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .child(line())
            .child(line())
            .child(line())
            .children(open.then(|| {
                div()
                    .absolute()
                    .right_0()
                    .top(px(bar_height))
                    .child(self.render_app_menu(chrome, cx))
            }))
    }

    /// The application menu: what the menu bar holds on macOS.
    fn render_app_menu(&self, chrome: Chrome, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        enum Item {
            Action(&'static str, &'static str, Box<dyn gpui::Action>),
            Separator,
        }
        let items = [
            Item::Action("New Tab", "new_tab", Box::new(NewTab)),
            Item::Action("Rename Tab…", "rename_tab", Box::new(RenameTab)),
            Item::Action("New Window", "new_window", Box::new(NewWindow)),
            Item::Action(
                "Merge All Windows",
                "merge_all_windows",
                Box::new(MergeAllWindows),
            ),
            Item::Separator,
            Item::Action("Split Right", "split_right", Box::new(SplitRight)),
            Item::Action("Split Down", "split_down", Box::new(SplitDown)),
            Item::Action("Zoom Pane", "toggle_zoom", Box::new(ToggleZoom)),
            Item::Action("Close Pane", "close_pane", Box::new(ClosePane)),
            Item::Action("Close Tab", "close_tab", Box::new(CloseTab)),
            Item::Separator,
            Item::Action(
                "Make Text Bigger",
                "increase_font_size",
                Box::new(IncreaseFontSize),
            ),
            Item::Action(
                "Make Text Smaller",
                "decrease_font_size",
                Box::new(DecreaseFontSize),
            ),
            Item::Action(
                "Reset Text Size",
                "reset_font_size",
                Box::new(ResetFontSize),
            ),
            Item::Separator,
            Item::Action(
                "Command Palette",
                "command_palette",
                Box::new(ToggleCommandPalette),
            ),
            Item::Action("Settings…", "open_settings", Box::new(OpenSettings)),
            Item::Action("Open Settings File", "open_config", Box::new(OpenConfig)),
            Item::Separator,
            Item::Action(
                "Check for Updates…",
                "check_for_updates",
                Box::new(CheckForUpdates),
            ),
            Item::Action("Documentation", "open_docs", Box::new(OpenDocs)),
            Item::Action("About hideTerm", "about", Box::new(About)),
            Item::Separator,
            Item::Action("Quit hideTerm", "quit", Box::new(Quit)),
        ];
        let shortcuts = crate::keys::shortcuts(cx);
        let rows = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| match item {
                Item::Separator => div()
                    .my_1()
                    .mx_1()
                    .h(px(1.))
                    .bg(chrome.divider)
                    .into_any_element(),
                Item::Action(label, command, action) => div()
                    .id(("app-menu-item", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_6()
                    .px_2()
                    .py(px(3.))
                    .rounded(px(4.))
                    .text_color(chrome.text)
                    .cursor_pointer()
                    .hover(|row| row.bg(chrome.accent.opacity(0.28)))
                    .child(label)
                    .children(
                        shortcuts
                            .get(command)
                            .cloned()
                            .map(|keys| div().text_color(chrome.muted_text).child(keys)),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.app_menu = false;
                        cx.notify();
                        window.dispatch_action(action.boxed_clone(), cx);
                    }))
                    .into_any_element(),
            });
        deferred(
            anchored()
                .anchor(gpui::Anchor::TopRight)
                .snap_to_window_with_margin(px(8.))
                .child(
                    div()
                        .id("app-menu-list")
                        .occlude()
                        .min_w(px(240.))
                        .p_1()
                        .rounded_lg()
                        .border_1()
                        .border_color(chrome.divider)
                        .bg(chrome.hover.opacity(1.))
                        .shadow_lg()
                        .text_sm()
                        .cursor_default()
                        .on_mouse_down_out(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                            // The menu button closes it itself.
                            let on_button = this
                                .app_menu_button
                                .get()
                                .is_some_and(|bounds| bounds.contains(&event.position));
                            if !on_button {
                                this.app_menu = false;
                                cx.notify();
                            }
                        }))
                        .children(rows),
                ),
        )
        .with_priority(1)
    }

    /// Brings the tabs of every other window here, as iTerm2's Window menu
    /// does: the windows they leave empty close. tmux tabs stay where they
    /// are, with their session.
    fn merge_all_windows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = window.window_handle();
        if crate::hotkey::is(me, cx) {
            return;
        }
        let mut moved = Vec::new();
        for handle in cx.windows() {
            if handle == me || crate::hotkey::is(handle, cx) {
                continue;
            }
            let _ = handle.update(cx, |root, other, cx| {
                let Ok(workspace) = root.downcast::<Workspace>() else {
                    return;
                };
                workspace.update(cx, |workspace, cx| {
                    let mut index = 0;
                    while index < workspace.tabs.len() {
                        if workspace.tab_can_leave(index, cx) {
                            moved.extend(workspace.take_tab(index, cx));
                        } else {
                            index += 1;
                        }
                    }
                    workspace.after_change(other, cx);
                });
            });
        }
        if moved.is_empty() {
            return;
        }
        let active = self.active;
        for tabs in moved {
            self.adopt(tabs, self.tabs.len(), window, cx);
        }
        self.active = active;
        self.after_change(window, cx);
    }

    fn render_panes(
        &self,
        chrome: Chrome,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let area = self.pane_area(window);
        let mut panes = div().relative().flex_1().w_full().overflow_hidden();
        let Some(tab) = self.tabs.get(self.active) else {
            return panes;
        };
        for (id, rect) in tab.layout.rects(area, DIVIDER) {
            let view = tab.panes[&id].view.clone();
            panes = panes.child(place(div(), rect).child(view));
        }
        for (i, divider) in tab.layout.dividers(area, DIVIDER).into_iter().enumerate() {
            let grab = match divider.axis {
                Axis::Horizontal => Rect::new(
                    divider.rect.x - DIVIDER_GRAB,
                    divider.rect.y,
                    divider.rect.width + 2. * DIVIDER_GRAB,
                    divider.rect.height,
                ),
                Axis::Vertical => Rect::new(
                    divider.rect.x,
                    divider.rect.y - DIVIDER_GRAB,
                    divider.rect.width,
                    divider.rect.height + 2. * DIVIDER_GRAB,
                ),
            };
            panes = panes.child(place(div(), divider.rect).bg(chrome.divider));
            let handle = place(div().id(("divider", i)), grab)
                .when(divider.axis == Axis::Horizontal, |d| d.cursor_col_resize())
                .when(divider.axis == Axis::Vertical, |d| d.cursor_row_resize())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.dragging = Some(divider.clone());
                    }),
                );
            panes = panes.child(handle);
        }
        if self.dragging.is_some() {
            let view = cx.entity().downgrade();
            panes = panes.child(
                canvas(
                    |_, _, _| {},
                    move |_, _, window, _| follow_drag(view, window),
                )
                .absolute()
                .size_full(),
            );
        }
        panes
    }

    fn render_notice(
        &self,
        chrome: Chrome,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let state = cx.global::<AppState>();
        let message = self.spawn_error.clone().or_else(|| {
            state
                .error
                .clone()
                .map(|e| format!("Settings not applied: {e}"))
        })?;
        if self.dismissed_notice.as_ref() == Some(&message) {
            return None;
        }
        let dismissed = message.clone();
        Some(
            div()
                .absolute()
                .bottom_3()
                .left_3()
                .right_3()
                .flex()
                .items_start()
                .gap_2()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(chrome.error)
                .bg(chrome.bar)
                .text_color(chrome.text)
                .text_sm()
                .shadow_lg()
                .child(div().flex_1().min_w_0().overflow_hidden().child(message))
                .child(
                    div()
                        .id("dismiss-notice")
                        .group("dismiss-notice")
                        .p_1()
                        .rounded_sm()
                        .text_color(chrome.muted_text)
                        .hover(|button| button.bg(chrome.hover).text_color(chrome.text))
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.dismissed_notice = Some(dismissed.clone());
                            cx.notify();
                        }))
                        .child(muted_icon(Icon::Close, "dismiss-notice", chrome)),
                ),
        )
    }
}

impl Workspace {
    /// News of an update, in the bottom right corner.
    fn render_update_notice(
        &self,
        chrome: Chrome,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        use crate::update::{self, UpdateState, Updater};
        let updater = cx.global::<Updater>();
        if let UpdateState::Available(release) | UpdateState::Installed(release) = &updater.state
            && updater.dismissed.as_ref() == Some(&release.version)
        {
            return None;
        }
        let button = |id: &'static str, label: &'static str, primary: bool| {
            div()
                .id(id)
                .px_2()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .when(primary, |button| {
                    button
                        .bg(chrome.accent)
                        .text_color(chrome.background.opacity(1.))
                })
                .when(!primary, |button| {
                    button.hover(|style| style.bg(chrome.hover))
                })
                .child(label)
        };
        let dismiss = |id: &'static str| {
            div()
                .id(id)
                .group(id)
                .p_1()
                .rounded_sm()
                .text_color(chrome.muted_text)
                .cursor_pointer()
                .hover(|button| button.bg(chrome.hover).text_color(chrome.text))
                .child(muted_icon(Icon::Close, id, chrome))
        };
        let set_idle = |cx: &mut App| {
            cx.update_global::<Updater, _>(|updater, _| updater.state = UpdateState::Idle);
            cx.refresh_windows();
        };
        let open_page =
            |page: String| move |_: &ClickEvent, _: &mut Window, cx: &mut App| cx.open_url(&page);

        let (message, actions): (String, Vec<gpui::AnyElement>) = match updater.state.clone() {
            UpdateState::Idle => return None,
            UpdateState::Checking => ("Looking for a new version…".into(), Vec::new()),
            UpdateState::UpToDate => (
                format!(
                    "hideTerm {} is the latest version.",
                    update::current_version()
                ),
                vec![
                    dismiss("update-dismiss")
                        .on_click(move |_, _, cx| set_idle(cx))
                        .into_any_element(),
                ],
            ),
            UpdateState::Available(release) => {
                let version = release.version.clone();
                let page = release.page.clone();
                let title = format!("hideTerm {} is out.", release.version);
                let mut actions = vec![
                    button("update-notes", "What's New", false)
                        .on_click(open_page(release.page.clone()))
                        .into_any_element(),
                ];
                if release.package.is_some() && update::can_install_in_place() {
                    actions.push(
                        button("update-install", "Install", true)
                            .on_click(move |_, _, cx| update::install(release.clone(), cx))
                            .into_any_element(),
                    );
                } else {
                    actions.push(
                        button("update-download", "Download", true)
                            .on_click(open_page(page))
                            .into_any_element(),
                    );
                }
                actions.push(
                    dismiss("update-dismiss")
                        .on_click(move |_, _, cx| {
                            cx.update_global::<Updater, _>(|updater, _| {
                                updater.dismissed = Some(version.clone());
                            });
                            cx.refresh_windows();
                        })
                        .into_any_element(),
                );
                (title, actions)
            }
            UpdateState::Installing(release) => (
                format!("Installing hideTerm {}…", release.version),
                Vec::new(),
            ),
            UpdateState::Installed(release) => {
                let version = release.version.clone();
                (
                    format!(
                        "hideTerm {} is installed. Restart to use it; open tabs will close.",
                        release.version
                    ),
                    vec![
                        button("update-later", "Later", false)
                            .on_click(move |_, _, cx| {
                                cx.update_global::<Updater, _>(|updater, _| {
                                    updater.dismissed = Some(version.clone());
                                });
                                cx.refresh_windows();
                            })
                            .into_any_element(),
                        button("update-restart", "Restart Now", true)
                            .on_click(|_, _, cx| update::restart(cx))
                            .into_any_element(),
                    ],
                )
            }
            UpdateState::Failed(release, error) => (
                if release.version == update::current_version() {
                    format!("Could not look for updates: {error}")
                } else {
                    format!("Could not install hideTerm {}: {error}", release.version)
                },
                vec![
                    button("update-download", "Download", false)
                        .on_click(open_page(release.page.clone()))
                        .into_any_element(),
                    dismiss("update-dismiss")
                        .on_click(move |_, _, cx| set_idle(cx))
                        .into_any_element(),
                ],
            ),
        };
        Some(
            div()
                .absolute()
                .bottom_3()
                .right_3()
                .max_w(px(460.))
                .flex()
                .items_center()
                .gap_2()
                .p_2()
                .pl_3()
                .rounded_md()
                .border_1()
                .border_color(chrome.divider)
                .bg(chrome.bar)
                .text_color(chrome.text)
                .text_sm()
                .shadow_lg()
                .child(div().flex_1().min_w_0().child(message))
                .children(actions),
        )
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(target_os = "macos")]
        {
            let radius = cx.global::<AppState>().blur_radius();
            if self.blur_radius != Some(radius) {
                crate::macos::set_blur_radius(window, radius);
                self.blur_radius = Some(radius);
            }
        }
        // A click outside the panes (the tab bar, or dragging the window by
        // it) focuses the window itself; hand the keys back to the pane, or
        // typing stops until the pane is clicked.
        if self.focus_handle.is_focused(window) {
            cx.defer_in(window, |this, window, cx| {
                this.focus_active_pane(window, cx)
            });
        }
        // Where the compositor draws no frame (GNOME on Wayland), the tab
        // bar becomes the title bar, as on macOS and Windows.
        // The hotkey window, the one without a standing tab bar, keeps its
        // plain frameless look.
        let client_frame = crate::chrome::client_frame(window) && self.tab_bar_always;
        if client_frame && !self.titlebar_tabs {
            self.titlebar_tabs = true;
        }
        let resize_edges =
            (client_frame && !window.is_maximized()).then(crate::chrome::resize_edges);
        let chrome = self.chrome(cx);
        let tab_bar = (self.tab_bar_height() > 0.).then(|| self.render_tab_bar(chrome, window, cx));
        let panes = self.render_panes(chrome, window, cx);
        let notice = self.render_notice(chrome, cx);
        let update_notice = self.render_update_notice(chrome, cx);
        let palette = self.palette.as_ref().map(|(palette, _)| palette.clone());
        let tab_drag = self.tab_drag.is_some().then(|| {
            let view = cx.entity().downgrade();
            canvas(
                |_, _, _| {},
                move |_, _, window, _| follow_tab_drag(view, window),
            )
            .absolute()
            .size_full()
        });

        div()
            .track_focus(&self.focus_handle)
            .key_context(KEY_CONTEXT)
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                let profile = cx.global::<AppState>().default_profile();
                this.open_tab(&profile, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.split(Axis::Horizontal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.split(Axis::Vertical, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ClosePane, window, cx| {
                this.close_focused_pane(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameTab, window, cx| {
                this.start_rename(this.active, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                this.close_tab(this.active, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MergeAllWindows, window, cx| {
                this.merge_all_windows(window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                let next = (this.active + 1) % this.tabs.len().max(1);
                this.select_tab(next, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                let count = this.tabs.len().max(1);
                this.select_tab((this.active + count - 1) % count, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab1, w, cx| this.select_tab(0, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab2, w, cx| this.select_tab(1, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab3, w, cx| this.select_tab(2, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab4, w, cx| this.select_tab(3, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab5, w, cx| this.select_tab(4, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab6, w, cx| this.select_tab(5, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab7, w, cx| this.select_tab(6, w, cx)))
            .on_action(cx.listener(|this, _: &SelectTab8, w, cx| this.select_tab(7, w, cx)))
            .on_action(cx.listener(|this, _: &SelectLastTab, w, cx| {
                this.select_tab(this.tabs.len().saturating_sub(1), w, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneLeft, w, cx| {
                this.focus_direction(Direction::Left, w, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneRight, w, cx| {
                this.focus_direction(Direction::Right, w, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneUp, w, cx| {
                this.focus_direction(Direction::Up, w, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPaneDown, w, cx| {
                this.focus_direction(Direction::Down, w, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, w, cx| this.focus_cycle(1, w, cx)))
            .on_action(cx.listener(|this, _: &FocusPreviousPane, w, cx| {
                this.focus_cycle(-1, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizePaneLeft, w, cx| {
                this.resize(Direction::Left, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizePaneRight, w, cx| {
                this.resize(Direction::Right, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizePaneUp, w, cx| {
                this.resize(Direction::Up, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ResizePaneDown, w, cx| {
                this.resize(Direction::Down, w, cx);
            }))
            .on_action(cx.listener(|this, _: &EqualizePanes, w, cx| {
                this.with_layout(w, cx, |layout, _| layout.equalize());
            }))
            .on_action(cx.listener(|this, _: &ToggleZoom, w, cx| {
                this.with_layout(w, cx, |layout, _| layout.toggle_zoom());
            }))
            .on_action(cx.listener(Self::toggle_palette))
            // A key closes the application menu, as in a menu bar; Escape
            // does nothing else.
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                if this.app_menu {
                    this.app_menu = false;
                    cx.notify();
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                    }
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            // Panes paint their own translucent background; painting one here
            // too would stack the two and all but hide what is behind.
            .when(chrome.background.a >= 1., |root| root.bg(chrome.background))
            .children(tab_bar)
            .child(panes)
            .children(notice)
            .children(update_notice)
            .children(palette)
            .children(tab_drag)
            .children(resize_edges)
    }
}

/// Follows the mouse while a divider is dragged, even outside the panes.
fn follow_drag(view: WeakEntity<Workspace>, window: &mut Window) {
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
            if phase == DispatchPhase::Bubble {
                let _ = view.update(cx, |this, cx| this.on_divider_drag(event, window, cx));
            }
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            let _ = view.update(cx, |this, cx| {
                this.dragging = None;
                cx.notify();
            });
        }
    });
}

/// Follows a tab dragged by its icon, wherever the mouse goes, out of the
/// window too.
fn follow_tab_drag(view: WeakEntity<Workspace>, window: &mut Window) {
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseMoveEvent, phase, window, cx: &mut App| {
            if phase == DispatchPhase::Bubble {
                let _ = view.update(cx, |this, cx| this.on_tab_drag(event, window, cx));
            }
        }
    });
    window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            let _ = view.update(cx, |this, cx| this.end_tab_drag(window, cx));
        }
    });
}

/// How far below the window's top its content starts: the height of a
/// title bar the system draws, none when the tabs are the title bar.
fn content_top(window: &Window) -> Pixels {
    (window.bounds().size.height - window.viewport_size().height).max(px(0.))
}

/// `tree` with its panes renumbered as `ids` says; `None` if it has a pane
/// `ids` does not know.
fn renumber(tree: LayoutTree, ids: &HashMap<PaneId, PaneId>) -> Option<LayoutTree> {
    Some(match tree {
        LayoutTree::Pane(id) => LayoutTree::Pane(*ids.get(&id)?),
        LayoutTree::Split(axis, children) => LayoutTree::Split(
            axis,
            children
                .into_iter()
                .map(|(child, share)| Some((renumber(child, ids)?, share)))
                .collect::<Option<_>>()?,
        ),
    })
}

/// Positions `element` at `rect` within its parent.
fn place<E: Styled>(element: E, rect: Rect) -> E {
    element
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.width))
        .h(px(rect.height))
}

/// The tab bar's `+`.
/// Where a dragged tab would land in a tab bar.
fn drop_line(chrome: Chrome) -> gpui::Div {
    div()
        .absolute()
        .top(px(5.))
        .bottom(px(5.))
        .w(px(3.))
        .rounded(px(1.5))
        .bg(chrome.accent)
}

/// The little terminal that marks a tab, as iTerm draws it.
/// The field a tab's name is typed in, taking the title's place.
fn rename_field(field: &Entity<TextField>) -> impl IntoElement + use<> {
    div()
        .flex_1()
        .min_w_0()
        // The press is for the field, not to move the window or the tab.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(field.clone())
}

/// An icon in the muted text color, lit when the mouse is over `group`.
fn muted_icon(glyph: Icon, group: impl Into<SharedString>, chrome: Chrome) -> gpui::Svg {
    crate::icons::icon(glyph, px(12.), chrome.muted_text)
        .group_hover(group, move |icon| icon.text_color(chrome.text))
}

fn new_tab_button(chrome: Chrome, cx: &mut Context<Workspace>) -> impl IntoElement {
    div()
        .id("new-tab")
        .group("new-tab")
        .flex_none()
        .w(px(TAB_BAR_HEIGHT))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .text_color(chrome.muted_text)
        .hover(|button| button.bg(chrome.hover).text_color(chrome.text))
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            let profile = cx.global::<AppState>().default_profile();
            this.open_tab(&profile, window, cx);
        }))
        .child(muted_icon(Icon::Plus, "new-tab", chrome))
}

/// Makes `area` move the window when dragged, and zoom it on a double
/// click, as a title bar does.
fn title_drag_area(id: &'static str, area: gpui::Div) -> gpui::Stateful<gpui::Div> {
    crate::chrome::drag_area(id, area)
}

/// A tab's name: the one the user gave it, or else the `[tabs]` template
/// filled in from its focused pane; for a tmux window, its name.
fn tab_name(tab: &Tab, index: usize, cx: &App) -> String {
    if let Some(name) = &tab.name {
        return name.clone();
    }
    if let Some(info) = &tab.tmux {
        return info.name.clone();
    }
    tab_name_from_template(tab, index, cx)
}

/// What the `[tabs]` template names a tab, whatever name the user gave it.
fn tab_name_from_template(tab: &Tab, index: usize, cx: &App) -> String {
    let view = tab.focused_view().read(cx);
    let parts = crate::tab_info::TitleParts {
        title: view.title(),
        job: view.job().map(str::to_owned),
        shell: view.shell().map(str::to_owned),
        directory: view.directory(),
        profile: view.profile().to_owned(),
        number: index + 1,
    };
    crate::tab_info::tab_name(&view.settings().tabs.title, &parts)
}

/// A tab's title: its name, with how many panes it has when split.
fn tab_title(tab: &Tab, index: usize, cx: &App) -> String {
    let title = tab_name(tab, index, cx);
    if tab.layout.len() > 1 {
        format!("{title} ({})", tab.layout.len())
    } else {
        title
    }
}

/// How a pane's command reads in an error message.
fn describe(options: &hideterm_mux::SpawnOptions) -> String {
    match &options.command {
        Some(argv) => format!("{:?}", argv.join(" ")),
        None => "the shell".into(),
    }
}
