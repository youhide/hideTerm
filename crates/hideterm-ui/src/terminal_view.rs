use std::borrow::Cow;
use std::cell::{Cell as StdCell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::{
    App, BorderStyle, Bounds, ClickEvent, ClipboardItem, ContentMask, Context, Corners,
    DispatchPhase, ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle,
    FontStyle, FontWeight, Hsla, IntoElement, KeyDownEvent, KeyUpEvent, Modifiers,
    ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PromptLevel, Render, RenderImage, Rgba, ScrollDelta, ScrollEvent, StrikethroughStyle,
    Subscription, Task, TextAlign, TextRun, UTF16Selection, UnderlineStyle, WeakEntity, Window,
    anchored, canvas, deferred, div, fill, outline, point, prelude::*, px, relative, size,
};
use hideterm_config::TriggerAction;
use hideterm_core::{
    Candidate, CandidateKind, Cell, Color, CommandBlock, CommandState, CursorShape, Flags,
    KeyboardFlags, Link, LinkKind, Mark, Modes, MouseAction, MouseMode, MouseReport, Palette, Rgb,
    Row, SearchMatch, SelectionKind, Side, Style, Terminal, Triggered, Width,
};
use hideterm_mux::{Pane, PaneEvent, PtySize, Replay, Tmux, TmuxEvent};

use crate::app_state::ViewSettings;
use crate::background;
use crate::icons::Icon;
use crate::images::ImageCache;
use crate::input::{KeyOptions, key_to_bytes};
use crate::keys::{
    ClearScrollback, Copy, Find, FindNext, FindPrevious, InstantReplay, NewTab, NextPrompt,
    OpenSettings, Paste, PreviousPrompt, QuickSelect, SelectAll, SelectLastOutput, SplitDown,
    SplitRight,
};
use crate::kitty_keys::{KeyEventKind, kitty_key_bytes};
use crate::notification;
use crate::open_file;
use crate::text_field::{FieldColors, TextField, TextFieldEvent};
use crate::triggers;

/// How much of the text color dim (faint) text keeps.
const DIM_OPACITY: f32 = 0.6;
/// How much of the background covers a pane without focus, when a tab has
/// several, so the focused one stands out.
const UNFOCUSED_DIMMING: f32 = 0.3;
/// How long the cursor stays on, then off, when it blinks.
const BLINK_INTERVAL: Duration = Duration::from_millis(530);

/// How often a search runs again while the program keeps writing.
/// How strongly the visual bell tints the pane with the text color.
const VISUAL_BELL_OPACITY: f32 = 0.18;
/// The share of the wheel's remaining scrolling done each frame: the
/// glide slows as it arrives.
const GLIDE_SHARE: f32 = 0.3;
/// How quickly a gliding cursor closes in: the time it takes to cover
/// about two thirds of the way.
const CURSOR_GLIDE: Duration = Duration::from_millis(28);
/// Moves farther than this many lines jump: output, not editing.
const CURSOR_GLIDE_LINES: f32 = 6.;
/// How long the visual bell flashes.
const VISUAL_BELL: Duration = Duration::from_millis(120);
const SEARCH_REFRESH: Duration = Duration::from_millis(200);

/// The key context terminal shortcuts are bound in.
pub const KEY_CONTEXT: &str = "Terminal";

/// The menu the right button opens: where, and what was under it.
struct ContextMenu {
    position: gpui::Point<Pixels>,
    link: Option<Link>,
    has_selection: bool,
}

enum MenuItem {
    Action {
        label: &'static str,
        command: &'static str,
        action: Box<dyn gpui::Action>,
        enabled: bool,
    },
    OpenLink(&'static str),
    CopyLink(&'static str),
    Separator,
}

/// How far Shift-arrows move through instant replay.
const REPLAY_JUMP: Duration = Duration::from_secs(5);

/// Opens `path` with the app the system picks. One that would run is asked
/// about first: what is in the terminal may come from anywhere.
fn open_document(path: std::path::PathBuf, window: &mut Window, cx: &mut App) {
    if !open_file::runs_when_opened(&path) {
        cx.open_with_system(&path);
        return;
    }
    let answer = window.prompt(
        PromptLevel::Warning,
        "This file can run as a program. Open it?",
        Some(&shortened(&path.to_string_lossy())),
        &["Show in Folder", "Open", "Cancel"],
        cx,
    );
    cx.spawn(async move |cx| match answer.await {
        Ok(0) => cx.update(|cx| cx.reveal_path(&path)),
        Ok(1) => cx.update(|cx| cx.open_with_system(&path)),
        _ => {}
    })
    .detach();
}

/// `text` cut to what a dialog has room for.
fn shortened(text: &str) -> String {
    const MOST: usize = 300;
    match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Instant replay in progress: the frozen recording, the moment shown, and
/// the screen at that moment.
struct ReplayState {
    replay: Replay,
    frame: usize,
    screen: Rc<Terminal>,
}

/// What a clicked link opens.
enum LinkTarget {
    Url(String),
    /// A URL for an app other than the browser.
    App(String),
    /// A file, with the app the system picks.
    Document(std::path::PathBuf),
    File {
        path: std::path::PathBuf,
        line: u32,
        column: u32,
    },
}

/// What a terminal view tells the tab it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    /// The program set a new title.
    TitleChanged,
    /// Something the tab shows changed: what runs, or where.
    TabChanged,
    /// New output.
    Output,
    /// The bell rang.
    Bell,
    /// The view got focus.
    Focused,
    /// The process exited; the view should go.
    Exited,
    /// Open a tab running this command, in this pane's directory: a
    /// terminal editor opening a clicked file.
    OpenTab(Vec<String>),
    /// tmux started control mode in this pane.
    TmuxStarted(Tmux),
    /// News from the tmux session running in this pane.
    Tmux(TmuxEvent),
}

/// Tells a shell session from the others for as long as hideTerm runs, in
/// whichever window it is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionId(pub u64);

/// A shell session: its pane, the events the pane sends, and the profile it
/// was opened with. It outlives the view showing it, so a window can close
/// and its sessions go on in another (the hotkey window does that).
#[derive(Clone)]
pub struct Session {
    id: SessionId,
    pane: Rc<Pane>,
    /// Taken by the view showing the session, and put back when that view
    /// goes away, so events wait for the next view instead of being lost.
    events: Rc<RefCell<Option<UnboundedReceiver<PaneEvent>>>>,
    profile: String,
}

impl Session {
    pub fn new(pane: Pane, events: UnboundedReceiver<PaneEvent>, profile: String) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static OPENED: AtomicU64 = AtomicU64::new(0);
        Self {
            id: SessionId(OPENED.fetch_add(1, Ordering::Relaxed)),
            pane: Rc::new(pane),
            events: Rc::new(RefCell::new(Some(events))),
            profile,
        }
    }

    pub fn id(&self) -> SessionId {
        self.id
    }

    pub fn profile(&self) -> &str {
        &self.profile
    }

    pub fn has_exited(&self) -> bool {
        self.pane.has_exited()
    }

    /// The session server's id for the shell, if it runs there.
    pub fn remote_id(&self) -> Option<u64> {
        self.pane.remote_id()
    }
}

/// A session's events, borrowed by a view's event loop and given back when
/// the loop ends or is dropped.
struct LeasedEvents {
    events: Option<UnboundedReceiver<PaneEvent>>,
    home: Rc<RefCell<Option<UnboundedReceiver<PaneEvent>>>>,
}

impl LeasedEvents {
    fn take(home: &Rc<RefCell<Option<UnboundedReceiver<PaneEvent>>>>) -> Option<Self> {
        let events = home.borrow_mut().take()?;
        Some(Self {
            events: Some(events),
            home: home.clone(),
        })
    }

    fn receiver(&mut self) -> &mut UnboundedReceiver<PaneEvent> {
        self.events.as_mut().expect("events are held until dropped")
    }
}

impl Drop for LeasedEvents {
    fn drop(&mut self) {
        *self.home.borrow_mut() = self.events.take();
    }
}

/// A terminal pane in a window: draws the screen, sends keys to the process,
/// and keeps the PTY's size in step with the window.
pub struct TerminalView {
    session: Session,
    /// The notifications sent lately about the pane.
    burst: notification::Burst,
    /// The background picture, once decoded, and the decoding.
    background: Option<Arc<RenderImage>>,
    _background_load: Option<Task<()>>,
    pane: Rc<Pane>,
    /// The profile the pane was opened with.
    profile: String,
    settings: ViewSettings,
    focus_handle: FocusHandle,
    /// Whether to dim the pane while it has no focus.
    dim_unfocused: bool,
    /// What runs in the pane, as last looked up.
    running: hideterm_mux::Running,
    /// Whether a blinking cursor is in its visible phase.
    blink_on: bool,
    /// The visual bell is showing.
    flashing: bool,
    /// When the user last typed, so the cursor stays solid while they do.
    last_input: Instant,
    /// When a key was sent that the program has not answered yet.
    awaiting_echo: Option<Instant>,
    /// When a key was sent whose answer is on the screen but not yet drawn.
    /// The next frame logs the latency (`RUST_LOG=hideterm::latency=debug`).
    echoed: Rc<StdCell<Option<Instant>>>,
    /// Where the grid was last drawn, to turn mouse positions into cells.
    layout: Rc<StdCell<Option<GridLayout>>>,
    /// Where the hovered block's toolbar was last drawn. It hangs over the
    /// line below its block: while the mouse is on it, its block stays.
    block_toolbar_bounds: Rc<StdCell<Option<Bounds<Pixels>>>>,
    /// The images the pane draws, ready for the GPU.
    images: Rc<RefCell<ImageCache>>,
    /// Scroll distance not yet turned into whole lines.
    pending_scroll: Pixels,
    /// With smooth scrolling, how far the view is moved down past whole
    /// lines, showing part of the line above: from 0 to a line's height.
    smooth_offset: Rc<StdCell<f32>>,
    /// Where the gliding cursor is drawn, in cells, and when it was.
    cursor_glide: Rc<StdCell<Option<(f32, f32, Instant)>>>,
    /// Wheel scrolling still to glide through, in pixels.
    glide: f32,
    /// The left button is down and dragging out a selection.
    selecting: bool,
    /// The button held down while the program receives mouse events.
    reported_button: Option<hideterm_core::MouseButton>,
    /// Text an input method is still composing, shown at the cursor.
    marked_text: Option<String>,
    /// The find bar, while it is open.
    search: Option<Search>,
    /// Instant replay, while the user looks back in time.
    replay: Option<ReplayState>,
    /// Quick select's labels, while they are up.
    quick_select: Option<QuickSelectState>,
    /// Where the replay timeline was drawn, to turn clicks into moments.
    replay_track: Rc<StdCell<Option<Bounds<Pixels>>>>,
    replay_dragging: bool,
    /// The menu the right button opened, if open.
    context_menu: Option<ContextMenu>,
    /// The link under the mouse while the link modifier is held.
    hovered_link: Option<Link>,
    /// The command block under the mouse, with shell integration.
    hovered_block: Option<CommandBlock>,
    /// Where the mouse last was, and the modifiers held then.
    mouse: Option<(gpui::Point<Pixels>, Modifiers)>,
    _search_refresh: Option<Task<()>>,
    _events: Task<()>,
    _blink: Task<()>,
    _focus: Subscription,
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

/// The find bar and what it found.
struct Search {
    field: Entity<TextField>,
    case_sensitive: bool,
    matches: Vec<SearchMatch>,
    /// The match in view: an index into `matches`.
    current: Option<usize>,
    searched_at: Instant,
    _subscription: Subscription,
}

/// The letters quick select labels with, the easiest to reach first.
const HINT_ALPHABET: &str = "asdfqwerzxcvjklmiuopghtybn";

/// Quick select's labels and what has been typed of one.
struct QuickSelectState {
    hints: Vec<Hint>,
    typed: String,
}

/// Something on screen to pick, and the letters that pick it.
#[derive(Clone)]
struct Hint {
    candidate: Candidate,
    label: String,
}

/// Labels for `count` things: one letter each while the alphabet lasts,
/// two each past that, so no label starts another.
fn hint_labels(count: usize) -> Vec<String> {
    let letters: Vec<char> = HINT_ALPHABET.chars().collect();
    let n = letters.len();
    if count <= n {
        letters[..count].iter().map(char::to_string).collect()
    } else {
        (0..count.min(n * n))
            .map(|i| [letters[i / n], letters[i % n]].iter().collect())
            .collect()
    }
}

/// Where the grid is in the window.
#[derive(Clone, Copy)]
struct GridLayout {
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    cols: usize,
    rows: usize,
}

/// A position over the grid: a cell, and which half of it.
#[derive(Clone, Copy)]
struct GridPosition {
    col: usize,
    row: usize,
    side: Side,
    /// Lines above (negative) or below (positive) the grid, when the mouse
    /// has left it.
    outside: isize,
}

impl GridLayout {
    /// Whether `mouse` is over the grid itself.
    fn contains(&self, mouse: gpui::Point<Pixels>) -> bool {
        let x = (mouse.x - self.origin.x) / self.cell.width;
        let y = (mouse.y - self.origin.y) / self.cell.height;
        (0. ..self.cols as f32).contains(&x) && (0. ..self.rows as f32).contains(&y)
    }

    fn position(&self, mouse: gpui::Point<Pixels>) -> GridPosition {
        let x = (mouse.x - self.origin.x) / self.cell.width;
        let y = (mouse.y - self.origin.y) / self.cell.height;
        let (col, side) = if x < 0. {
            (0, Side::Left)
        } else if x >= self.cols as f32 {
            (self.cols - 1, Side::Right)
        } else {
            let side = if x.fract() < 0.5 {
                Side::Left
            } else {
                Side::Right
            };
            (x as usize, side)
        };
        let outside = if y < 0. {
            y.floor() as isize
        } else if y >= self.rows as f32 {
            (y - self.rows as f32).floor() as isize + 1
        } else {
            0
        };
        let row = (y.max(0.) as usize).min(self.rows - 1);
        GridPosition {
            col,
            row,
            side,
            outside,
        }
    }
}

impl TerminalView {
    /// Shows `pane`, redrawing whenever `events` reports a change.
    pub fn new(
        session: Session,
        settings: ViewSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let home = session.events.clone();
        let events_task = cx.spawn_in(window, async move |this, cx| {
            // A session moving to another window is still held by its old
            // view until that one is dropped, a moment later.
            let mut lease = None;
            for _ in 0..200 {
                lease = LeasedEvents::take(&home);
                if lease.is_some() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(10))
                    .await;
            }
            let Some(mut lease) = lease else {
                log::warn!("a terminal session is shown twice");
                return;
            };
            let events = lease.receiver();
            while let Some(first) = events.next().await {
                // Handle everything pending at once, with a single redraw.
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let exited = batch.contains(&PaneEvent::Exited);
                let updated = this.update_in(cx, |this, window, cx| {
                    if let Some(sent) = this.awaiting_echo.take() {
                        this.echoed.set(Some(sent));
                    }
                    if this.search.is_some() {
                        this.search_again_soon(cx);
                    }
                    // The text under the mouse may have moved.
                    if this.hovered_link.is_some() {
                        this.update_hovered_link(cx);
                    }
                    for event in batch {
                        match event {
                            PaneEvent::TitleChanged(_) => cx.emit(TerminalViewEvent::TitleChanged),
                            PaneEvent::ClipboardStore(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                            PaneEvent::Bell => {
                                this.ring(window, cx);
                                cx.emit(TerminalViewEvent::Bell);
                            }
                            PaneEvent::Notification { title, body } => {
                                if this.settings.notifications.from_programs {
                                    let title =
                                        title.unwrap_or_else(|| this.name_for_notifications());
                                    this.tell(title, body, window, cx);
                                }
                            }
                            PaneEvent::CommandFinished {
                                command,
                                status,
                                duration,
                            } => {
                                let after = this.settings.notifications.command_finished_after;
                                if after > 0 && duration >= Duration::from_secs(after.into()) {
                                    let (title, body) = notification::command_finished(
                                        command.as_deref(),
                                        status,
                                        duration,
                                        &this.name_for_notifications(),
                                    );
                                    this.tell(title, body, window, cx);
                                }
                            }
                            PaneEvent::Triggered(found) => this.on_trigger(found, window, cx),
                            PaneEvent::TmuxStarted(tmux) => {
                                cx.emit(TerminalViewEvent::TmuxStarted(tmux));
                            }
                            PaneEvent::Tmux(event) => cx.emit(TerminalViewEvent::Tmux(event)),
                            PaneEvent::Changed => {
                                cx.emit(TerminalViewEvent::Output);
                                // New output at the bottom: no partial line.
                                if this.pane.terminal().display_offset() == 0 {
                                    this.smooth_offset.set(0.);
                                    this.glide = 0.;
                                }
                            }
                            PaneEvent::Exited => {}
                        }
                    }
                    if exited {
                        cx.emit(TerminalViewEvent::Exited);
                    } else {
                        cx.notify();
                    }
                });
                if exited || updated.is_err() {
                    break;
                }
            }
        });

        let blink_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_INTERVAL).await;
                let alive = this.update_in(cx, |this, window, cx| this.blink(window, cx));
                if alive.is_err() {
                    break;
                }
            }
        });

        let focus_handle = cx.focus_handle();
        let focus = cx.on_focus(&focus_handle, window, |this, _, cx| {
            this.blink_on = true;
            cx.emit(TerminalViewEvent::Focused);
        });
        let mut view = Self {
            pane: session.pane.clone(),
            profile: session.profile.clone(),
            session,
            settings: settings.clone(),
            focus_handle,
            dim_unfocused: false,
            running: Default::default(),
            blink_on: true,
            flashing: false,
            last_input: Instant::now(),
            awaiting_echo: None,
            burst: notification::Burst::default(),
            echoed: Rc::default(),
            layout: Rc::default(),
            block_toolbar_bounds: Rc::default(),
            images: Rc::default(),
            pending_scroll: px(0.),
            smooth_offset: Rc::default(),
            cursor_glide: Rc::default(),
            glide: 0.,
            selecting: false,
            reported_button: None,
            marked_text: None,
            search: None,
            replay: None,
            quick_select: None,
            replay_track: Rc::default(),
            replay_dragging: false,
            context_menu: None,
            hovered_link: None,
            hovered_block: None,
            mouse: None,
            _search_refresh: None,
            _events: events_task,
            _blink: blink_task,
            _focus: focus,
            background: None,
            _background_load: None,
        };
        view.apply_settings(&settings);
        view.load_background(cx);
        view
    }

    pub fn settings(&self) -> &ViewSettings {
        &self.settings
    }

    /// The directory the pane's shell is in, if known.
    pub fn working_directory(&self) -> Option<std::path::PathBuf> {
        self.pane.working_directory()
    }

    pub fn profile(&self) -> &str {
        &self.profile
    }

    /// The tmux session running in control mode in this pane, if any.
    pub fn tmux_session(&self) -> Option<Tmux> {
        self.pane.tmux_session()
    }

    /// The session shown, to show it elsewhere once this view is gone.
    pub fn session(&self) -> Session {
        self.session.clone()
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// The program's title for the pane, if it set one.
    pub fn title(&self) -> String {
        self.pane.terminal().title().to_owned()
    }

    /// What notifications call the pane: its title, or else its directory.
    fn name_for_notifications(&self) -> String {
        let title = self.title();
        if !title.trim().is_empty() {
            return title;
        }
        self.pane
            .working_directory()
            .map_or_else(|| "hideTerm".to_owned(), |dir| dir.display().to_string())
    }

    /// Whether the user can see the pane and is typing into it: its window
    /// is in front and it has the focus. Notifications only come otherwise.
    fn looked_at(&self, window: &Window, cx: &App) -> bool {
        window.is_window_active() && self.focus_handle.contains_focused(window, cx)
    }

    /// Notifies the user about the pane, unless they are looking at it. A
    /// click on the notification comes back to the pane.
    fn tell(&mut self, title: String, body: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.looked_at(window, cx) {
            return;
        }
        let (now, wait) = self.burst.add(title, body);
        if let Some((title, body)) = now {
            notification::show(&title, &body, Some(self.session.id()), cx);
        }
        let Some(mut wait) = wait else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(wait).await;
                let next = this.update_in(cx, |this, window, cx| {
                    let (held, wait) = this.burst.ended(&this.name_for_notifications());
                    if let Some((title, body)) = held
                        && !this.looked_at(window, cx)
                    {
                        notification::show(&title, &body, Some(this.session.id()), cx);
                    }
                    wait
                });
                match next {
                    Ok(Some(next)) => wait = next,
                    _ => break,
                }
            }
        })
        .detach();
    }

    /// The program rang the bell: sound it, flash the pane and notify, as
    /// set. Shells ring it for a key that does nothing, such as Backspace
    /// with nothing left to delete.
    fn ring(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.settings.notifications;
        if settings.audible_bell {
            window.play_system_bell();
        }
        let (notifies, flashes) = (settings.bell, settings.visual_bell);
        if notifies {
            self.tell("Bell".into(), self.name_for_notifications(), window, cx);
        }
        if flashes && !self.flashing {
            self.flashing = true;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(VISUAL_BELL).await;
                let _ = this.update(cx, |this, cx| {
                    this.flashing = false;
                    cx.notify();
                });
            })
            .detach();
        }
    }

    /// Does what the trigger that matched asks.
    fn on_trigger(&mut self, found: Triggered, window: &mut Window, cx: &mut Context<Self>) {
        let Some(trigger) = self.settings.triggers.get(found.index) else {
            return;
        };
        match trigger.action {
            TriggerAction::Highlight => {}
            TriggerAction::Bell => self.ring(window, cx),
            TriggerAction::Notify => {
                let body = match &trigger.message {
                    Some(message) => triggers::substitute(message, &found.captures),
                    None => found.line.clone(),
                };
                self.tell(self.name_for_notifications(), body, window, cx);
            }
            TriggerAction::Run => {
                let Some(template) = &trigger.command else {
                    return;
                };
                let mut command = triggers::command(template, &found.captures);
                if let Some(directory) = self.pane.working_directory() {
                    command.current_dir(directory);
                }
                command
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null());
                match command.spawn() {
                    Ok(mut child) => {
                        std::thread::spawn(move || child.wait());
                    }
                    Err(error) => log::warn!("could not run the trigger's command: {error}"),
                }
            }
        }
    }

    /// Switches to new settings, keeping the screen.
    pub fn set_settings(&mut self, settings: ViewSettings, cx: &mut Context<Self>) {
        if settings != self.settings {
            self.apply_settings(&settings);
            let picture_changed = settings.background_image != self.settings.background_image;
            self.settings = settings;
            if picture_changed {
                self.load_background(cx);
            }
            cx.notify();
        }
    }

    fn apply_settings(&mut self, settings: &ViewSettings) {
        // The recorder is locked after the terminal, so first.
        self.pane.set_replay_memory(settings.replay_memory);
        let mut terminal = self.pane.terminal();
        terminal.set_palette(settings.palette.clone());
        terminal.set_default_cursor(settings.cursor_shape, settings.cursor_blink);
        terminal.set_scrollback_limit(settings.scrollback);
        // The config was checked when loaded, so none fail here.
        terminal.set_triggers(
            settings
                .triggers
                .iter()
                .filter_map(|trigger| trigger.compile().ok())
                .collect(),
        );
    }

    /// Shows the background picture the settings name, decoding it off the
    /// main thread the first time.
    fn load_background(&mut self, cx: &mut Context<Self>) {
        self._background_load = None;
        let Some(path) = self.settings.background_image.clone() else {
            self.background = None;
            return;
        };
        if let Some(image) = background::cached(&path) {
            self.background = Some(image);
            return;
        }
        self._background_load = Some(cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_spawn(async move { background::load(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.background = match loaded {
                    Ok(image) => Some(image),
                    Err(error) => {
                        log::warn!("no background picture: {error:#}");
                        None
                    }
                };
                cx.notify();
            });
        }));
    }

    /// Dims the pane while another pane of its tab has focus.
    /// The pane's process, to look up what runs in it.
    pub fn process_id(&self) -> Option<u32> {
        self.pane.process_id()
    }

    /// What runs in the pane now. At a prompt shell integration marked,
    /// nothing runs, whatever the shell keeps in the background.
    pub fn set_running(&mut self, mut running: hideterm_mux::Running, cx: &mut Context<Self>) {
        let state = self.pane.terminal().last_command_state();
        if state.is_some_and(|state| state != hideterm_core::CommandState::Running) {
            running.program = None;
        }
        if running != self.running {
            log::debug!(
                "runs {:?} in {:?} (shell {:?})",
                running.program,
                running.directory,
                running.shell
            );
            self.running = running;
            cx.emit(TerminalViewEvent::TabChanged);
        }
    }

    /// Whether what runs in the pane has to be looked up: not at a prompt
    /// shell integration marked, once the shell is known, as nothing runs
    /// there (and the shell reports its directory).
    pub fn needs_lookup(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.settings.tabs.follow_programs {
            if self.running != hideterm_mux::Running::default() {
                self.running = Default::default();
                cx.emit(TerminalViewEvent::TabChanged);
            }
            return false;
        }
        let state = self.pane.terminal().last_command_state();
        let at_prompt = state.is_some_and(|state| state != hideterm_core::CommandState::Running);
        if !at_prompt || self.running.shell.is_none() {
            return true;
        }
        if self.running.program.take().is_some() {
            cx.emit(TerminalViewEvent::TabChanged);
        }
        false
    }

    /// What runs in the pane; `None` at the prompt.
    pub fn job(&self) -> Option<&str> {
        self.running.program.as_deref()
    }

    /// The pane's shell, by name.
    pub fn shell(&self) -> Option<&str> {
        self.running.shell.as_deref()
    }

    /// Where the pane is: what the shell said, or else where its program
    /// runs.
    pub fn directory(&self) -> Option<std::path::PathBuf> {
        self.working_directory()
            .or_else(|| self.running.directory.clone())
    }

    pub fn set_dim_unfocused(&mut self, dim: bool, cx: &mut Context<Self>) {
        if self.dim_unfocused != dim {
            self.dim_unfocused = dim;
            cx.notify();
        }
    }

    /// Turns a blinking cursor on or off. The cursor stays on while the user
    /// types and in panes without focus.
    fn blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        let blinks = self.focus_handle.is_focused(window)
            && window.is_window_active()
            && self.pane.terminal().cursor_blinks()
            && self.last_input.elapsed() >= BLINK_INTERVAL;
        let on = !blinks || !self.blink_on;
        if on != self.blink_on {
            self.blink_on = on;
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // While an input method composes, keys are its own; while the find
        // bar has focus, they are its.
        if self.marked_text.is_some() || !self.focus_handle.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        if self.context_menu.is_some() {
            self.context_menu = None;
            cx.notify();
            if keystroke.key == "escape" {
                cx.stop_propagation();
                return;
            }
        }
        if self.replay.is_some() && self.replay_key(keystroke, cx) {
            cx.stop_propagation();
            return;
        }
        if self.quick_select.is_some() {
            self.quick_select_key(keystroke, window, cx);
            cx.stop_propagation();
            return;
        }
        // Running tmux in control mode, this pane talks to tmux: keys would
        // be commands. Esc detaches.
        if let Some(tmux) = self.live_tmux() {
            if keystroke.key == "escape" && keystroke.modifiers.number_of_modifiers() == 0 {
                tmux.detach_client();
                cx.stop_propagation();
            }
            return;
        }
        let (options, flags) = self.key_options();
        let bytes = if flags.is_empty() {
            key_to_bytes(
                &keystroke.key,
                keystroke.key_char.as_deref(),
                keystroke.modifiers,
                options,
            )
        } else {
            let kind = if event.is_held {
                KeyEventKind::Repeat
            } else {
                KeyEventKind::Press
            };
            kitty_key_bytes(
                &keystroke.key,
                keystroke.key_char.as_deref(),
                keystroke.modifiers,
                kind,
                flags,
                options,
            )
        };
        let Some(bytes) = bytes else {
            // Plain text arrives through `replace_text_in_range`.
            return;
        };
        cx.stop_propagation();
        self.send_input(&bytes, cx);
    }

    /// How keys are encoded now: the terminal's modes, the user's choices
    /// and the program's kitty keyboard flags.
    fn key_options(&self) -> (KeyOptions, KeyboardFlags) {
        let terminal = self.pane.terminal();
        let options = KeyOptions {
            app_cursor: terminal.modes().contains(Modes::APP_CURSOR),
            option_as_meta: self.settings.option_as_meta,
        };
        (options, terminal.keyboard_flags())
    }

    /// Releases, for programs that asked for them with the kitty keyboard
    /// protocol.
    fn on_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_text.is_some()
            || !self.focus_handle.is_focused(window)
            || self.quick_select.is_some()
            || self.replay.is_some()
            || self.live_tmux().is_some()
        {
            return;
        }
        let (options, flags) = self.key_options();
        if !flags.contains(KeyboardFlags::EVENT_TYPES) {
            return;
        }
        let keystroke = &event.keystroke;
        if let Some(bytes) = kitty_key_bytes(
            &keystroke.key,
            keystroke.key_char.as_deref(),
            keystroke.modifiers,
            KeyEventKind::Release,
            flags,
            options,
        ) && !bytes.is_empty()
        {
            cx.stop_propagation();
            self.write(&bytes);
        }
    }

    /// Sends what the user typed, bringing the view back to the live screen.
    fn send_input(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        // Typing goes back to the present, as in iTerm2.
        self.replay = None;
        self.last_input = Instant::now();
        self.awaiting_echo.get_or_insert(self.last_input);
        self.blink_on = true;
        {
            let mut terminal = self.pane.terminal();
            terminal.scroll_to_bottom();
            terminal.clear_selection();
        }
        self.write(bytes);
        cx.notify();
    }

    /// Where the cursor is drawn, for the input method's candidate window.
    fn cursor_bounds(&self) -> Option<Bounds<Pixels>> {
        let layout = self.layout.get()?;
        let cursor = self.pane.terminal().cursor();
        let origin = layout.origin
            + point(
                layout.cell.width * cursor.x as f32,
                layout.cell.height * cursor.y as f32,
            );
        Some(Bounds::new(origin, layout.cell))
    }

    // ----- Search -----

    // ----- Quick select -----

    fn quick_select(&mut self, _: &QuickSelect, _: &mut Window, cx: &mut Context<Self>) {
        if self.quick_select.take().is_some() {
            cx.notify();
            return;
        }
        let candidates = self.pane.terminal().quick_select_candidates();
        if candidates.is_empty() {
            return;
        }
        // The nearest the bottom, where the latest output is, get the
        // first labels.
        let mut order: Vec<usize> = (0..candidates.len()).collect();
        order.sort_by_key(|&i| {
            std::cmp::Reverse((candidates[i].start.line, candidates[i].start.col))
        });
        let labels = hint_labels(candidates.len());
        let mut hints: Vec<Hint> = order
            .into_iter()
            .zip(labels)
            .map(|(i, label)| Hint {
                candidate: candidates[i].clone(),
                label,
            })
            .collect();
        hints.sort_by_key(|hint| (hint.candidate.start.line, hint.candidate.start.col));
        self.quick_select = Some(QuickSelectState {
            hints,
            typed: String::new(),
        });
        self.context_menu = None;
        cx.notify();
    }

    /// A key while the labels are up: letters pick, Backspace takes one
    /// back, anything else puts the labels away.
    fn quick_select_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(state) = &mut self.quick_select else {
            return;
        };
        cx.notify();
        let modifiers = keystroke.modifiers;
        let letter = keystroke
            .key
            .chars()
            .next()
            .filter(|c| keystroke.key.len() == 1 && HINT_ALPHABET.contains(*c));
        match (keystroke.key.as_str(), letter) {
            ("backspace", _) => {
                if state.typed.pop().is_none() {
                    self.quick_select = None;
                }
            }
            // Pressing a modifier on its own is still picking.
            ("shift" | "control" | "alt" | "platform" | "function", _) => {}
            (_, Some(letter)) if !modifiers.control && !modifiers.alt && !modifiers.platform => {
                let typed = format!("{}{letter}", state.typed);
                if let Some(hint) = state.hints.iter().find(|hint| hint.label == typed) {
                    let candidate = hint.candidate.clone();
                    self.quick_select = None;
                    self.pick(&candidate, modifiers.shift, window, cx);
                } else if state
                    .hints
                    .iter()
                    .any(|hint| hint.label.starts_with(&typed))
                {
                    state.typed = typed;
                }
            }
            _ => self.quick_select = None,
        }
    }

    /// Copies what was picked; with Shift, opens a URL or a file, or types
    /// anything else at the prompt.
    fn pick(
        &mut self,
        candidate: &Candidate,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !shift {
            cx.write_to_clipboard(ClipboardItem::new_string(candidate.text.clone()));
            return;
        }
        let link = matches!(candidate.kind, CandidateKind::Url | CandidateKind::Path)
            .then(|| {
                let terminal = self.pane.terminal();
                let top = terminal.line_of_view_row(0);
                let y = candidate.start.line.checked_sub(top)?;
                terminal.link_at(candidate.start.col, y)
            })
            .flatten();
        if let Some(link) = link
            && self.open_link(&link, window, cx)
        {
            return;
        }
        self.paste_text(&candidate.text, cx);
    }

    // ----- Instant replay -----

    fn instant_replay(&mut self, _: &InstantReplay, _: &mut Window, cx: &mut Context<Self>) {
        if self.replay.take().is_some() {
            cx.notify();
            return;
        }
        let Some(replay) = self.pane.replay() else {
            return;
        };
        // Starts a step before the present, which is on the screen already.
        let frame = replay.len().saturating_sub(2);
        let screen = Rc::new(replay.screen(frame));
        self.replay = Some(ReplayState {
            replay,
            frame,
            screen,
        });
        cx.notify();
    }

    /// Shows moment `frame` of the replay.
    fn show_replay_frame(&mut self, frame: usize, cx: &mut Context<Self>) {
        let Some(state) = &mut self.replay else {
            return;
        };
        let frame = frame.min(state.replay.len() - 1);
        if frame != state.frame {
            state.frame = frame;
            state.screen = Rc::new(state.replay.screen(frame));
            cx.notify();
        }
    }

    /// Keys during replay: arrows step through it, Shift-arrows by
    /// seconds, Home and End go to its ends, Esc leaves. False for keys it
    /// leaves alone, which go back to the present and to the program.
    fn replay_key(&mut self, keystroke: &gpui::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(state) = &self.replay else {
            return false;
        };
        let (frame, last) = (state.frame, state.replay.len() - 1);
        let seconds = |forward: bool| {
            let age = state.replay.age(frame);
            let age = if forward {
                age.saturating_sub(REPLAY_JUMP)
            } else {
                age + REPLAY_JUMP
            };
            let target = state.replay.frame_at_age(age);
            // Always move at least one step.
            if forward {
                target.max(frame + 1)
            } else {
                target.min(frame.saturating_sub(1))
            }
        };
        let shift = keystroke.modifiers.shift;
        let target = match keystroke.key.as_str() {
            "escape" => {
                self.replay = None;
                cx.notify();
                return true;
            }
            "left" if shift => seconds(false),
            "right" if shift => seconds(true),
            "left" => frame.saturating_sub(1),
            "right" => frame + 1,
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        self.show_replay_frame(target, cx);
        true
    }

    /// The bar along the bottom during replay: when the moment shown was,
    /// a timeline to click or drag along, and the keys.
    /// Over a pane running tmux in control mode: what is going on, and how
    /// to leave.
    fn render_tmux_banner(&self) -> Option<impl IntoElement + use<>> {
        self.live_tmux()?;
        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let under = bg.mix(fg, 0.08);
        let surface = to_hsla(under);
        let border = to_hsla(bg.mix(fg, 0.22));
        let muted = to_hsla(bg.mix(fg, 0.6).readable_on(under, 3.));
        let key = to_hsla(bg.mix(fg, 0.16));
        let accent = to_hsla(palette.colors[2].readable_on(under, 3.));
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(to_hsla(bg).opacity(0.75))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_6()
                        .py_4()
                        .rounded_lg()
                        .border_1()
                        .border_color(border)
                        .bg(surface)
                        .shadow_lg()
                        .text_color(to_hsla(fg))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(8.)).rounded_full().bg(accent))
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("tmux session attached"),
                                ),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("Its windows are open as tabs, and its panes as splits."),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_sm()
                                .text_color(muted)
                                .child(
                                    div()
                                        .px_1p5()
                                        .rounded_sm()
                                        .bg(key)
                                        .text_color(to_hsla(fg))
                                        .child("Esc"),
                                )
                                .child("detaches; the session keeps running"),
                        ),
                ),
        )
    }

    fn render_replay_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = self.replay.as_ref()?;
        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let under = bg.mix(fg, 0.08);
        let surface = to_hsla(under);
        let border = to_hsla(bg.mix(fg, 0.22));
        let track = to_hsla(bg.mix(fg, 0.2));
        let muted = to_hsla(bg.mix(fg, 0.6).readable_on(under, 3.));
        let text = to_hsla(fg);
        let accent = to_hsla(palette.colors[5].readable_on(under, 3.));
        let last = state.replay.len() - 1;
        let progress = if last == 0 {
            1.
        } else {
            state.frame as f32 / last as f32
        };
        let age = state.replay.age(state.frame);
        let when = if age < Duration::from_millis(100) {
            "now".to_owned()
        } else {
            format!("{} ago", notification::human_duration(age))
        };
        let scrub = |this: &mut Self, x: Pixels, bounds: Bounds<Pixels>, cx: &mut Context<Self>| {
            let Some(state) = &this.replay else { return };
            let share = ((x - bounds.left()) / bounds.size.width).clamp(0., 1.);
            let frame = (share * (state.replay.len() - 1) as f32).round() as usize;
            this.show_replay_frame(frame, cx);
        };
        let timeline = div()
            .id("replay-timeline")
            .flex_1()
            .h(px(20.))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(
                div()
                    .w_full()
                    .h(px(4.))
                    .rounded_full()
                    .bg(track)
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .h_full()
                            .w(relative(progress))
                            .rounded_full()
                            .bg(accent),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-4.))
                            .left(relative(progress))
                            .ml(px(-6.))
                            .size(px(12.))
                            .rounded_full()
                            .bg(text),
                    ),
            );
        let timeline = {
            let bounds = self.replay_track.clone();
            let bounds_for_move = self.replay_track.clone();
            timeline
                .child(
                    canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener({
                        let bounds = self.replay_track.clone();
                        move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.replay_dragging = true;
                            if let Some(b) = bounds.get() {
                                scrub(this, event.position.x, b, cx);
                            }
                        }
                    }),
                )
                .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                    if this.replay_dragging
                        && event.dragging()
                        && let Some(b) = bounds_for_move.get()
                    {
                        scrub(this, event.position.x, b, cx);
                    }
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseUpEvent, _, _| this.replay_dragging = false),
                )
        };
        Some(
            div()
                .absolute()
                .bottom(px(10.))
                .left(px(16.))
                .right(px(16.))
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .py_2()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .bg(surface)
                .shadow_lg()
                .font_family(".SystemUIFont")
                .text_xs()
                .cursor_default()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_color(accent)
                        .child(crate::icons::icon(
                            crate::icons::Icon::Rewind,
                            px(14.),
                            accent,
                        ))
                        .child(div().text_color(text).child("Instant Replay")),
                )
                .child(div().min_w(px(84.)).text_color(muted).child(when))
                .child(timeline)
                .child(div().text_color(muted).child(if cfg!(target_os = "macos") {
                    "← → step · ⇧ by 5 s · Esc to leave"
                } else {
                    "← → step · Shift by 5 s · Esc to leave"
                })),
        )
    }

    // ----- Context menu -----

    fn render_context_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let menu = self.context_menu.as_ref()?;
        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let surface = to_hsla(bg.mix(fg, 0.07));
        let hover = to_hsla(palette.colors[5]).opacity(0.28);
        let border = to_hsla(bg.mix(fg, 0.2));
        let muted = to_hsla(bg.mix(fg, 0.55));
        let faint = to_hsla(bg.mix(fg, 0.35));
        let text = to_hsla(fg);
        let shortcuts = crate::keys::shortcuts(cx);

        let mut items: Vec<MenuItem> = Vec::new();
        if let Some(link) = &menu.link {
            let (open, copy) = match link.kind {
                LinkKind::Url => ("Open Link", "Copy Link"),
                LinkKind::File { .. } => ("Open File", "Copy Path"),
            };
            items.push(MenuItem::OpenLink(open));
            items.push(MenuItem::CopyLink(copy));
            items.push(MenuItem::Separator);
        }
        let action = |label, command, action: Box<dyn gpui::Action>, enabled| MenuItem::Action {
            label,
            command,
            action,
            enabled,
        };
        items.extend([
            action("Copy", "copy", Box::new(Copy), menu.has_selection),
            action("Paste", "paste", Box::new(Paste), true),
            action("Select All", "select_all", Box::new(SelectAll), true),
            MenuItem::Separator,
            action("Find…", "find", Box::new(Find), true),
            action(
                "Instant Replay",
                "instant_replay",
                Box::new(InstantReplay),
                true,
            ),
            action("Quick Select", "quick_select", Box::new(QuickSelect), true),
            MenuItem::Separator,
            action("Split Right", "split_right", Box::new(SplitRight), true),
            action("Split Down", "split_down", Box::new(SplitDown), true),
            action("New Tab", "new_tab", Box::new(NewTab), true),
            MenuItem::Separator,
            action(
                "Clear Scrollback",
                "clear_scrollback",
                Box::new(ClearScrollback),
                true,
            ),
            action("Settings…", "open_settings", Box::new(OpenSettings), true),
        ]);

        let link = menu.link.clone();
        let rows = items.into_iter().enumerate().map(|(index, item)| {
            let row = |label: &'static str, shortcut: Option<String>, enabled: bool| {
                div()
                    .id(("menu-item", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_6()
                    .px_2()
                    .py(px(3.))
                    .rounded(px(4.))
                    .text_color(if enabled { text } else { faint })
                    .when(enabled, |row| {
                        row.cursor_pointer().hover(|row| row.bg(hover))
                    })
                    .child(label)
                    .children(shortcut.map(|keys| div().text_color(muted).child(keys)))
            };
            match item {
                MenuItem::Separator => div().my_1().mx_1().h(px(1.)).bg(border).into_any_element(),
                MenuItem::Action {
                    label,
                    command,
                    action,
                    enabled,
                } => row(label, shortcuts.get(command).cloned(), enabled)
                    .when(enabled, |row| {
                        row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.context_menu = None;
                            window.dispatch_action(action.boxed_clone(), cx);
                            cx.notify();
                        }))
                    })
                    .into_any_element(),
                MenuItem::OpenLink(label) => {
                    let link = link.clone();
                    row(label, None, true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            this.context_menu = None;
                            if let Some(link) = &link {
                                this.open_link(link, window, cx);
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                }
                MenuItem::CopyLink(label) => {
                    let link = link.clone();
                    row(label, None, true)
                        .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                            this.context_menu = None;
                            if let Some(link) = &link {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    link.target.clone(),
                                ));
                            }
                            cx.notify();
                        }))
                        .into_any_element()
                }
            }
        });

        Some(
            deferred(
                anchored()
                    .position(menu.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .id("context-menu")
                            .occlude()
                            .min_w(px(220.))
                            .p_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .bg(surface)
                            .shadow_lg()
                            .font_family(".SystemUIFont")
                            .text_sm()
                            .cursor_default()
                            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                                this.context_menu = None;
                                cx.notify();
                            }))
                            .children(rows),
                    ),
            )
            .with_priority(1),
        )
    }

    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            search.field.update(cx, |field, cx| field.focus(window, cx));
            return;
        }
        // Starts with the selected text, when it is a single line.
        let query = self
            .pane
            .terminal()
            .selection_text()
            .filter(|text| !text.contains('\n'))
            .unwrap_or_default();
        let colors = self.field_colors();
        let field = cx.new(|cx| TextField::new(&query, "Find", colors, window, cx));
        let subscription =
            cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
                TextFieldEvent::Edited => this.run_search(true, cx),
                TextFieldEvent::Cancelled => this.close_search(window, cx),
                TextFieldEvent::Confirmed => {}
            });
        field.update(cx, |field, cx| field.focus(window, cx));
        self.search = Some(Search {
            field,
            case_sensitive: false,
            matches: Vec::new(),
            current: None,
            searched_at: Instant::now(),
            _subscription: subscription,
        });
        self.run_search(true, cx);
    }

    fn find_next(&mut self, _: &FindNext, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            self.find(&Find, window, cx);
        } else {
            self.step_search(true, cx);
        }
    }

    fn find_previous(&mut self, _: &FindPrevious, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            self.find(&Find, window, cx);
        } else {
            self.step_search(false, cx);
        }
    }

    /// Searches again. With `jump`, shows the newest match; otherwise stays
    /// on the same one, as the output changes.
    fn run_search(&mut self, jump: bool, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let query = search.field.read(cx).text().to_owned();
        let shown = search.current.map(|i| search.matches[i]);
        let mut terminal = self.pane.terminal();
        search.matches = terminal.search(&query, search.case_sensitive);
        search.searched_at = Instant::now();
        let newest = search.matches.len().checked_sub(1);
        search.current = if jump {
            newest
        } else {
            shown
                .and_then(|shown| search.matches.iter().position(|m| *m == shown))
                .or(newest)
        };
        if jump && let Some(i) = search.current {
            terminal.scroll_to_line(search.matches[i].start.line);
        }
        cx.notify();
    }

    /// Searches again once the program has been quiet for a moment, or at
    /// most every [`SEARCH_REFRESH`].
    fn search_again_soon(&mut self, cx: &mut Context<Self>) {
        if self._search_refresh.is_some() {
            return;
        }
        let Some(search) = &self.search else {
            return;
        };
        let wait = SEARCH_REFRESH.saturating_sub(search.searched_at.elapsed());
        self._search_refresh = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |this, cx| {
                this._search_refresh = None;
                this.run_search(false, cx);
            });
        }));
    }

    /// Goes to the next older match, or newer, wrapping around.
    fn step_search(&mut self, older: bool, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let count = search.matches.len();
        if count == 0 {
            return;
        }
        let next = match search.current {
            Some(i) if older => (i + count - 1) % count,
            Some(i) => (i + 1) % count,
            None => count - 1,
        };
        search.current = Some(next);
        let line = search.matches[next].start.line;
        self.pane.terminal().scroll_to_line(line);
        cx.notify();
    }

    fn toggle_case(&mut self, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            search.case_sensitive = !search.case_sensitive;
            self.run_search(true, cx);
        }
    }

    fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self._search_refresh = None;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn field_colors(&self) -> FieldColors {
        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        FieldColors {
            text: to_hsla(fg),
            placeholder: to_hsla(bg.mix(fg, 0.45)),
            background: to_hsla(bg),
            border: to_hsla(bg.mix(fg, 0.2)),
            focus: to_hsla(palette.colors[4]),
        }
    }

    /// The matches on the lines in view, and the one being shown.
    fn visible_matches(&self) -> (Vec<SearchMatch>, Option<SearchMatch>) {
        let Some(search) = &self.search else {
            return (Vec::new(), None);
        };
        let terminal = self.pane.terminal();
        let first = terminal.line_of_view_row(0);
        let last = terminal.line_of_view_row(terminal.rows() - 1);
        let visible = search
            .matches
            .iter()
            .filter(|m| m.end.line >= first && m.start.line <= last)
            .copied()
            .collect();
        (visible, search.current.map(|i| search.matches[i]))
    }

    fn render_search_bar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let search = self.search.as_ref()?;
        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let under = bg.mix(fg, 0.08);
        let surface = to_hsla(under);
        let hover = to_hsla(bg.mix(fg, 0.18));
        let border = to_hsla(bg.mix(fg, 0.22));
        let muted = to_hsla(bg.mix(fg, 0.6).readable_on(under, 3.));
        let text = to_hsla(fg);
        let accent = to_hsla(palette.colors[4]);
        let empty_query = search.field.read(cx).text().is_empty();
        let count = match (search.current, search.matches.len()) {
            _ if empty_query => String::new(),
            (_, 0) => "No results".to_owned(),
            (Some(i), n) if n >= hideterm_core::MAX_MATCHES => format!("{} of {n}+", i + 1),
            (Some(i), n) => format!("{} of {n}", i + 1),
            (None, n) => n.to_string(),
        };
        let none = search.matches.is_empty() && !empty_query;
        // Muted, and lit under the mouse with its button.
        let find_glyph = |glyph: Icon, group: &'static str| {
            crate::icons::icon(glyph, px(14.), muted)
                .group_hover(group, |icon| icon.text_color(text))
                .into_any_element()
        };
        let icon = |id: &'static str, label: gpui::AnyElement| {
            div()
                .id(id)
                .group(id)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .text_sm()
                .text_color(muted)
                .hover(|icon| icon.bg(hover).text_color(text))
                .child(label)
        };
        Some(
            div()
                .absolute()
                .top(px(8.))
                .right(px(12.))
                .flex()
                .items_center()
                .gap_1()
                .p_1()
                .rounded_lg()
                .border_1()
                .border_color(border)
                .bg(surface)
                .shadow_lg()
                .font_family(".SystemUIFont")
                .cursor_default()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "enter" {
                        cx.stop_propagation();
                        this.step_search(!event.keystroke.modifiers.shift, cx);
                    }
                }))
                .child(div().w(px(220.)).child(search.field.clone()))
                .child(
                    div()
                        .min_w(px(72.))
                        .px_1()
                        .text_xs()
                        .text_color(if none {
                            to_hsla(palette.colors[1])
                        } else {
                            muted
                        })
                        .child(count),
                )
                .child(
                    icon("find-older", find_glyph(Icon::ArrowUp, "find-older")).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.step_search(true, cx)),
                    ),
                )
                .child(
                    icon("find-newer", find_glyph(Icon::ArrowDown, "find-newer")).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.step_search(false, cx)),
                    ),
                )
                .child(
                    icon("find-case", "Aa".into_any_element())
                        .when(search.case_sensitive, |icon| {
                            icon.bg(accent).text_color(to_hsla(bg))
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_case(cx))),
                )
                .child(
                    icon("find-close", find_glyph(Icon::Close, "find-close")).on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.close_search(window, cx)
                        }),
                    ),
                ),
        )
    }

    // ----- Clipboard -----

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.pane.terminal().selection_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        match &self.search {
            Some(search) if search.field.read(cx).is_focused(window) => {
                search.field.update(cx, |field, cx| field.insert(&text, cx));
            }
            _ => self.paste_text(&text, cx),
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.pane.terminal().select_all();
        self.copy_selection_on_select(cx);
        cx.notify();
    }

    fn previous_prompt(&mut self, _: &PreviousPrompt, _: &mut Window, cx: &mut Context<Self>) {
        if self.pane.terminal().jump_to_prompt(true) {
            cx.notify();
        }
    }

    fn next_prompt(&mut self, _: &NextPrompt, _: &mut Window, cx: &mut Context<Self>) {
        if self.pane.terminal().jump_to_prompt(false) {
            cx.notify();
        }
    }

    fn select_last_output(&mut self, _: &SelectLastOutput, _: &mut Window, cx: &mut Context<Self>) {
        let text = self.pane.terminal().select_last_output();
        if let Some(text) = text {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.copy_selection_on_select(cx);
            cx.notify();
        }
    }

    fn clear_scrollback(&mut self, _: &ClearScrollback, _: &mut Window, cx: &mut Context<Self>) {
        self.pane.terminal().clear_scrollback();
        cx.notify();
    }

    fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = self.pane.terminal().paste_bytes(text);
        self.send_input(&bytes, cx);
    }

    /// Pastes the primary selection on Linux, the clipboard elsewhere.
    fn paste_primary(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let item = cx.read_from_primary();
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let item = cx.read_from_clipboard();
        if let Some(text) = item.and_then(|item| item.text()) {
            self.paste_text(&text, cx);
        }
    }

    /// Puts what was just selected on the primary selection (Linux) and,
    /// with copy on select, on the clipboard.
    fn copy_selection_on_select(&self, cx: &mut Context<Self>) {
        let Some(text) = self.pane.terminal().selection_text() else {
            return;
        };
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        cx.write_to_primary(ClipboardItem::new_string(text.clone()));
        if self.settings.copy_on_select {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    // ----- Mouse -----

    /// Whether mouse events go to the program rather than selecting text.
    /// Holding Shift selects anyway, as in other terminals.
    fn reports_mouse(&self, modifiers: Modifiers) -> bool {
        !modifiers.shift && self.pane.terminal().mouse_mode() != MouseMode::None
    }

    fn report_mouse(
        &self,
        button: hideterm_core::MouseButton,
        action: MouseAction,
        position: GridPosition,
        modifiers: Modifiers,
    ) {
        let report = MouseReport {
            button,
            action,
            col: position.col,
            row: position.row,
            shift: modifiers.shift,
            alt: modifiers.alt,
            ctrl: modifiers.control,
        };
        let bytes = self.pane.terminal().mouse_report(&report);
        if let Some(bytes) = bytes {
            self.write(&bytes);
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_handle.focus(window, cx);
        // The replayed screen is only to look at.
        if self.replay.is_some() {
            return;
        }
        let Some(layout) = self.layout.get() else {
            return;
        };
        let position = layout.position(event.position);

        if event.button == MouseButton::Left
            && is_link_modifier(event.modifiers)
            && layout.contains(event.position)
        {
            let link = self.pane.terminal().link_at(position.col, position.row);
            if let Some(link) = link
                && self.open_link(&link, window, cx)
            {
                return;
            }
        }

        if self.reports_mouse(event.modifiers) {
            let Some(button) = core_button(event.button) else {
                return;
            };
            self.reported_button = Some(button);
            self.report_mouse(button, MouseAction::Press, position, event.modifiers);
            return;
        }
        match event.button {
            MouseButton::Left => {
                let kind = match event.click_count {
                    0 | 1 => SelectionKind::Simple,
                    2 => SelectionKind::Word,
                    _ => SelectionKind::Line,
                };
                self.pane.terminal().start_selection(
                    kind,
                    position.col,
                    position.row,
                    position.side,
                );
                self.selecting = true;
                if kind != SelectionKind::Simple {
                    self.copy_selection_on_select(cx);
                }
                cx.notify();
            }
            MouseButton::Middle => self.paste_primary(cx),
            MouseButton::Right => {
                let link = layout
                    .contains(event.position)
                    .then(|| self.pane.terminal().link_at(position.col, position.row))
                    .flatten()
                    .filter(|link| self.link_target(link).is_some());
                let has_selection = self.pane.terminal().selection_text().is_some();
                self.context_menu = Some(ContextMenu {
                    position: event.position,
                    link,
                    has_selection,
                });
                cx.notify();
            }
            _ => {}
        }
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(layout) = self.layout.get() else {
            return;
        };
        let position = layout.position(event.position);
        self.mouse = Some((event.position, event.modifiers));
        if event.pressed_button.is_none() {
            self.update_hovered_link(cx);
            self.update_hovered_block(cx);
        }

        if self.selecting {
            let mut terminal = self.pane.terminal();
            // Dragging past the top or bottom scrolls.
            if position.outside != 0 {
                terminal.scroll_display(-position.outside.signum());
            }
            terminal.update_selection(position.col, position.row, position.side);
            drop(terminal);
            cx.notify();
            return;
        }
        if let Some(button) = self.reported_button {
            self.report_mouse(button, MouseAction::Move, position, event.modifiers);
        } else if position.outside == 0
            && event.pressed_button.is_none()
            && self.reports_mouse(event.modifiers)
        {
            let none = hideterm_core::MouseButton::None;
            self.report_mouse(none, MouseAction::Move, position, event.modifiers);
        }
    }

    fn on_modifiers_changed(
        &mut self,
        event: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, modifiers)) = &mut self.mouse {
            *modifiers = event.modifiers;
            self.update_hovered_link(cx);
        }
    }

    /// Where `link` goes: its URL, or the file it names if that is there.
    fn link_target(&self, link: &Link) -> Option<LinkTarget> {
        match link.kind {
            LinkKind::Url => Some(match open_file::address(&link.target)? {
                open_file::Address::Web => LinkTarget::Url(link.target.clone()),
                open_file::Address::App => LinkTarget::App(link.target.clone()),
                open_file::Address::File(path) => LinkTarget::Document(path),
            }),
            LinkKind::File { line, column } => {
                let directory = self.pane.working_directory();
                let path = open_file::resolve(&link.target, directory.as_deref())?;
                Some(LinkTarget::File {
                    path,
                    line: line.unwrap_or(1),
                    column: column.unwrap_or(1),
                })
            }
        }
    }

    /// Opens `link`: a URL in the browser, a file in the editor. False if
    /// there is nothing to open.
    fn open_link(&mut self, link: &Link, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.link_target(link) else {
            return false;
        };
        match target {
            LinkTarget::Url(url) => cx.open_url(&url),
            LinkTarget::App(url) => {
                let answer = window.prompt(
                    PromptLevel::Warning,
                    "Open this link in another app?",
                    Some(&shortened(&url)),
                    &["Open", "Cancel"],
                    cx,
                );
                cx.spawn(async move |_, cx| {
                    if answer.await == Ok(0) {
                        cx.update(|cx| cx.open_url(&url));
                    }
                })
                .detach();
            }
            LinkTarget::Document(path) => open_document(path, window, cx),
            LinkTarget::File { path, line, column } => {
                match open_file::opener(self.settings.editor.as_deref(), &path, line, column) {
                    open_file::Opener::System => open_document(path, window, cx),
                    open_file::Opener::Tab(command) => {
                        cx.emit(TerminalViewEvent::OpenTab(command));
                    }
                    open_file::Opener::Program(argv) => {
                        let mut command = std::process::Command::new(&argv[0]);
                        command.args(&argv[1..]);
                        if let Some(directory) = self.pane.working_directory() {
                            command.current_dir(directory);
                        }
                        // Reap it in the background, so it leaves no zombie.
                        match command.spawn() {
                            Ok(mut child) => {
                                std::thread::spawn(move || child.wait());
                            }
                            Err(error) => {
                                log::warn!("could not run {:?}: {error}", argv[0]);
                                open_document(path, window, cx);
                            }
                        }
                    }
                }
            }
        }
        true
    }

    /// Whether the mouse is on the block toolbar.
    fn over_block_toolbar(&self, mouse: gpui::Point<Pixels>) -> bool {
        self.hovered_block.is_some()
            && self
                .block_toolbar_bounds
                .get()
                .is_some_and(|bounds| bounds.contains(&mouse))
    }

    /// Finds the command block under the mouse.
    fn update_hovered_block(&mut self, cx: &mut Context<Self>) {
        if self
            .mouse
            .is_some_and(|(mouse, _)| self.over_block_toolbar(mouse))
        {
            return;
        }
        let block = match (self.mouse, self.layout.get()) {
            (Some((mouse, _)), Some(layout))
                if self.settings.command_blocks
                    && !self.selecting
                    && self.replay.is_none()
                    && self.quick_select.is_none() =>
            {
                let position = layout.position(mouse);
                let terminal = self.pane.terminal();
                (position.outside == 0)
                    .then(|| terminal.command_block_at(terminal.line_of_view_row(position.row)))
                    .flatten()
            }
            _ => None,
        };
        if block != self.hovered_block {
            self.hovered_block = block;
            cx.notify();
        }
    }

    /// The toolbar over the block under the mouse: how its command went,
    /// how long it took, and what can be done with it.
    fn render_block_toolbar(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        // Drawing it sets its bounds again.
        self.block_toolbar_bounds.set(None);
        // A prompt nothing ran at yet has nothing to show.
        let block = self
            .hovered_block
            .clone()
            .filter(|block| block.command.is_some())?;
        let layout = self.layout.get()?;
        let terminal = self.pane.terminal();
        let top = terminal.line_of_view_row(0);
        let bottom = terminal.line_of_view_row(terminal.rows() - 1);
        if block.end < top || block.prompt > bottom {
            return None;
        }
        let output = terminal.block_output(&block);
        let command = block.command.as_ref().and_then(|info| info.text.clone());
        // Rerunning types the command at the prompt: only while the shell
        // waits at one.
        let live = terminal.grid().line_of_row(terminal.cursor().y);
        let idle = terminal
            .command_block_at(live)
            .is_some_and(|latest| latest.state == CommandState::Waiting);
        drop(terminal);

        let palette = &self.settings.palette;
        let (bg, fg) = (palette.background, palette.foreground);
        let under = bg.mix(fg, 0.09);
        let surface = to_hsla(under);
        let border = to_hsla(bg.mix(fg, 0.2));
        let hover = to_hsla(bg.mix(fg, 0.18));
        let text = to_hsla(bg.mix(fg, 0.85));
        // The status keeps its theme color, made to read on the toolbar.
        let status_color = |color: Rgb| to_hsla(color.readable_on(under, 3.));
        let duration = block
            .command
            .as_ref()
            .map(|info| info.duration.unwrap_or_else(|| info.started.elapsed()));
        let (mark, label, color) = match block.state {
            CommandState::Succeeded => (Some(Icon::Check), None, status_color(palette.colors[2])),
            CommandState::Failed(status) => (
                Some(Icon::Close),
                Some(status.to_string()),
                status_color(palette.colors[1]),
            ),
            CommandState::Running => (Some(Icon::Dot), None, status_color(palette.colors[3])),
            CommandState::Waiting => (None, None, text),
        };
        let status = mark.map(|mark| {
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_1p5()
                .text_color(color)
                .child(crate::icons::icon(mark, px(12.), color))
                .children(label)
                .children(duration.map(|duration| div().ml_1().child(format_duration(duration))))
        });

        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(label)
        };
        let row = layout.origin
            + point(
                layout.cell.width * layout.cols as f32,
                layout.cell.height * block.prompt.saturating_sub(top) as f32,
            );
        let prompt = block.prompt;
        let end = block.end;
        let bounds = self.block_toolbar_bounds.clone();
        let mut bar = div()
            .relative()
            .flex()
            .items_center()
            .gap_0p5()
            .px_1()
            .py_0p5()
            .rounded_md()
            .border_1()
            .border_color(border)
            .bg(surface)
            .shadow_sm()
            .font_family(".SystemUIFont")
            .text_xs()
            .text_color(text)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .child(
                canvas(move |b, _, _| bounds.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .children(status);
        if let Some(output) = output {
            bar = bar.child(
                button("block-copy-output", "Copy Output").on_click(cx.listener(
                    move |_, _: &ClickEvent, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(output.clone()));
                    },
                )),
            );
        }
        if let Some(command) = command.clone() {
            bar = bar.child(
                button("block-copy-command", "Copy Command").on_click(cx.listener(
                    move |_, _: &ClickEvent, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                    },
                )),
            );
        }
        if let Some(command) = command.filter(|_| idle) {
            bar = bar.child(button("block-rerun", "Rerun").on_click(cx.listener(
                move |this, _: &ClickEvent, _, cx| {
                    // End of line, then erase it: whatever was typed goes.
                    let mut bytes = b"\x05\x15".to_vec();
                    bytes.extend(command.as_bytes());
                    bytes.push(b'\r');
                    this.hovered_block = None;
                    this.send_input(&bytes, cx);
                },
            )));
        }
        bar = bar.child(button("block-select", "Select").on_click(cx.listener(
            move |this, _: &ClickEvent, _, cx| {
                this.pane.terminal().select_lines(prompt, end);
                this.copy_selection_on_select(cx);
                cx.notify();
            },
        )));
        Some(
            deferred(
                anchored()
                    .position(row + point(px(-4.), px(2.)))
                    .anchor(gpui::Anchor::TopRight)
                    .snap_to_window_with_margin(px(4.))
                    .child(bar),
            )
            .with_priority(1),
        )
    }

    /// Finds the link under the mouse, while the link modifier is held.
    fn update_hovered_link(&mut self, cx: &mut Context<Self>) {
        let link = match (self.mouse, self.layout.get()) {
            (Some((mouse, modifiers)), Some(layout))
                if is_link_modifier(modifiers) && layout.contains(mouse) && !self.selecting =>
            {
                let position = layout.position(mouse);
                let link = self.pane.terminal().link_at(position.col, position.row);
                link.filter(|link| self.link_target(link).is_some())
            }
            _ => None,
        };
        if link != self.hovered_link {
            self.hovered_link = link;
            cx.notify();
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.selecting && event.button == MouseButton::Left {
            self.selecting = false;
            self.copy_selection_on_select(cx);
            return;
        }
        let Some(button) = self.reported_button else {
            return;
        };
        if core_button(event.button) != Some(button) {
            return;
        }
        self.reported_button = None;
        if let Some(layout) = self.layout.get() {
            let position = layout.position(event.position);
            self.report_mouse(button, MouseAction::Release, position, event.modifiers);
        }
    }

    fn on_scroll(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let line_height = TextStyle::new(&self.settings).cell_size(window).height;
        if self.scrolls_smoothly(event.modifiers) {
            let delta = f32::from(event.delta.pixel_delta(line_height).y);
            match event.delta {
                // A trackpad: follow the fingers.
                ScrollDelta::Pixels(_) => {
                    self.glide = 0.;
                    self.scroll_pixels(delta, f32::from(line_height));
                }
                // A wheel: glide there over a few frames.
                ScrollDelta::Lines(_) => self.glide += delta,
            }
            cx.notify();
            return;
        }
        self.pending_scroll += event.delta.pixel_delta(line_height).y;
        let lines = (self.pending_scroll / line_height) as isize;
        if lines == 0 {
            return;
        }
        self.pending_scroll -= line_height * lines as f32;

        // During replay, the wheel moves through time: up is older.
        if let Some(state) = &self.replay {
            let frame = state.frame.saturating_add_signed(-lines);
            self.show_replay_frame(frame, cx);
            return;
        }

        if self.reports_mouse(event.modifiers) {
            if let Some(layout) = self.layout.get() {
                let position = layout.position(event.position);
                let button = if lines > 0 {
                    hideterm_core::MouseButton::WheelUp
                } else {
                    hideterm_core::MouseButton::WheelDown
                };
                for _ in 0..lines.unsigned_abs() {
                    self.report_mouse(button, MouseAction::Press, position, event.modifiers);
                }
            }
            return;
        }

        let mut terminal = self.pane.terminal();
        let modes = terminal.modes();
        let alternate = terminal.is_alternate_screen();
        if alternate
            && terminal.mouse_mode() == MouseMode::None
            && modes.contains(Modes::ALTERNATE_SCROLL)
        {
            // Full-screen programs without mouse support (less, man) get
            // arrow keys instead.
            let key: &[u8] = match (lines > 0, modes.contains(Modes::APP_CURSOR)) {
                (true, false) => b"\x1b[A",
                (true, true) => b"\x1bOA",
                (false, false) => b"\x1b[B",
                (false, true) => b"\x1bOB",
            };
            drop(terminal);
            self.write(&key.repeat(lines.unsigned_abs()));
        } else {
            terminal.scroll_display(lines);
            drop(terminal);
            cx.notify();
        }
    }

    /// Whether the wheel scrolls the scrollback smoothly here: not in
    /// replay, nor for a program that takes the wheel itself.
    fn scrolls_smoothly(&self, modifiers: Modifiers) -> bool {
        self.settings.smooth_scroll
            && self.replay.is_none()
            && !self.reports_mouse(modifiers)
            && !self.pane.terminal().is_alternate_screen()
    }

    /// Moves the view `delta` pixels back into the scrollback (forward if
    /// negative), whole lines in the terminal and the rest as an offset.
    /// Returns whether it hit either end.
    fn scroll_pixels(&mut self, delta: f32, line_height: f32) -> bool {
        if line_height <= 0. {
            return true;
        }
        let mut terminal = self.pane.terminal();
        let max = terminal.grid().scrollback_len() as f32 * line_height;
        let current = terminal.display_offset() as f32 * line_height + self.smooth_offset.get();
        let wanted = current + delta;
        let total = wanted.clamp(0., max);
        let lines = (total / line_height).floor();
        let now = terminal.display_offset() as isize;
        terminal.scroll_display(lines as isize - now);
        self.smooth_offset.set(total - lines * line_height);
        total != wanted
    }

    /// Glides one frame's worth through the wheel's scrolling.
    fn glide_step(&mut self, line_height: f32) {
        if self.glide == 0. {
            return;
        }
        let step = if self.glide.abs() <= 1. {
            self.glide
        } else {
            self.glide * GLIDE_SHARE
        };
        self.glide -= step;
        if self.scroll_pixels(step, line_height) {
            self.glide = 0.;
        }
    }

    /// The tmux session running in control mode in this pane, while it runs.
    fn live_tmux(&self) -> Option<Tmux> {
        self.pane.tmux_session().filter(|tmux| !tmux.has_ended())
    }

    fn write(&self, bytes: &[u8]) {
        if self.live_tmux().is_some() {
            return;
        }
        // Typing goes back to the live screen, whole lines included.
        self.smooth_offset.set(0.);
        if let Err(error) = self.pane.write(bytes) {
            log::warn!("failed to send input to the terminal: {error:#}");
        }
    }
}

/// Text from the keyboard: plain typing, dead keys and input methods. The
/// terminal has no editable text of its own, so only the text being composed
/// (the marked text) is tracked.
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let marked = self.marked_text.as_deref()?;
        let utf16: Vec<u16> = marked.encode_utf16().collect();
        let range = range.start.min(utf16.len())..range.end.min(utf16.len());
        *adjusted_range = Some(range.clone());
        Some(String::from_utf16_lossy(&utf16[range]))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self
            .marked_text
            .as_deref()
            .map_or(0, |text| text.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let marked = self.marked_text.as_deref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        if self.quick_select.is_some() {
            return;
        }
        if !text.is_empty() {
            self.send_input(text.as_bytes(), cx);
        }
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        new_text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = (!new_text.is_empty()).then(|| new_text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.cursor_bounds()
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.glide != 0. {
            let line_height = f32::from(TextStyle::new(&self.settings).cell_size(window).height);
            self.glide_step(line_height);
            if self.glide != 0. {
                window.request_animation_frame();
            }
        }
        let focused = self.focus_handle.is_focused(window);
        let pane = self.pane.clone();
        let opacity = self.settings.opacity;
        let background = to_hsla(effective_palette(&pane.terminal()).background).opacity(opacity);
        let style = TextStyle::new(&self.settings);
        let cursor_on = self.blink_on;
        // The find bar having focus counts as the pane having it.
        let focus_within = self.focus_handle.contains_focused(window, cx);
        let shade =
            (self.dim_unfocused && !focus_within).then(|| background.opacity(UNFOCUSED_DIMMING));
        let flash = self.flashing.then(|| {
            to_hsla(effective_palette(&pane.terminal()).foreground).opacity(VISUAL_BELL_OPACITY)
        });
        let entity = cx.entity();
        let view = entity.downgrade();
        let layout = self.layout.clone();
        let images = self.images.clone();
        let focus_handle = self.focus_handle.clone();
        let marked_text = self.marked_text.clone();
        let echoed = self.echoed.clone();
        let (matches, current) = self.visible_matches();
        // Output may have grown the block, or its command ended.
        if let Some(block) = &self.hovered_block {
            self.hovered_block = self.pane.terminal().command_block_at(block.prompt);
        }
        let blocks_on = self.settings.command_blocks;
        let hovered_block = self.hovered_block.clone();
        let block_toolbar = self.render_block_toolbar(cx);
        let hints = self
            .quick_select
            .as_ref()
            .map(|state| (state.hints.clone(), state.typed.clone()));
        let hovered_link = self.hovered_link.clone();
        let padding = self.settings.padding;
        let link = hovered_link.clone();
        let search_bar = self.render_search_bar(cx);
        let replay_bar = self.render_replay_bar(cx);
        let tmux_banner = self.render_tmux_banner();
        let context_menu = self.render_context_menu(cx);
        let replay_screen = self.replay.as_ref().map(|state| state.screen.clone());
        let smooth_offset = self.smooth_offset.clone();
        let cursor_glide = self.cursor_glide.clone();
        let cursor_smooth = self.settings.cursor_smooth;
        let picture = self.background.clone().map(|image| {
            let strength = self.settings.background_image_opacity;
            let fit = self.settings.background_image_fit;
            let veil = background.opacity(1. - strength);
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    let scale = window.scale_factor();
                    let pixels = image.size(0);
                    let place = background::place(
                        fit,
                        i32::from(pixels.width) as f32 / scale,
                        i32::from(pixels.height) as f32 / scale,
                        bounds,
                    );
                    if let Err(error) = window.paint_image(
                        bounds,
                        place,
                        Corners::default(),
                        image.clone(),
                        0,
                        false,
                    ) {
                        log::warn!("cannot draw the background picture: {error:#}");
                    }
                    window.paint_quad(fill(bounds, veil));
                },
            )
            .absolute()
            .inset_0()
        });

        div()
            .id("terminal")
            .track_focus(&self.focus_handle)
            .key_context(KEY_CONTEXT)
            .on_hover(cx.listener(|this, hovered: &bool, window, cx| {
                if !hovered
                    && !this.over_block_toolbar(window.mouse_position())
                    && this.hovered_block.take().is_some()
                {
                    cx.notify();
                }
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::clear_scrollback))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::find_next))
            .on_action(cx.listener(Self::find_previous))
            .on_action(cx.listener(Self::previous_prompt))
            .on_action(cx.listener(Self::next_prompt))
            .on_action(cx.listener(Self::select_last_output))
            .on_action(cx.listener(Self::instant_replay))
            .on_action(cx.listener(Self::quick_select))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_key_up(cx.listener(Self::on_key_up))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_modifiers_changed(cx.listener(Self::on_modifiers_changed))
            .when(hovered_link.is_some(), |view| view.cursor_pointer())
            .when(hovered_link.is_none(), |view| view.cursor_text())
            .relative()
            .size_full()
            .p(self.settings.padding)
            .bg(background)
            .children(picture)
            .child(
                canvas(
                    {
                        let pane = pane.clone();
                        let style = style.clone();
                        move |bounds, window, _| {
                            let cell = style.cell_size(window);
                            fit_pane_to(&pane, bounds, cell);
                            cell
                        }
                    },
                    move |bounds, cell, window, cx| {
                        listen_to_mouse(view, window);
                        window.handle_input(
                            &focus_handle,
                            ElementInputHandler::new(bounds, entity),
                            cx,
                        );
                        let live;
                        let terminal: &Terminal = match &replay_screen {
                            Some(screen) => screen,
                            None => {
                                live = pane.terminal();
                                &live
                            }
                        };
                        // Part of the line above shows while smooth
                        // scrolling stops between lines.
                        let above = (replay_screen.is_none()
                            && terminal.display_offset() < terminal.grid().scrollback_len())
                        .then(|| terminal.grid().scrollback_row(terminal.display_offset()));
                        let shift = match above {
                            Some(_) => px(smooth_offset.get()).min(cell.height),
                            None => px(0.),
                        };
                        let origin = bounds.origin + point(px(0.), shift);
                        layout.set(Some(GridLayout {
                            origin,
                            cell,
                            cols: terminal.cols(),
                            rows: terminal.rows(),
                        }));
                        let palette = effective_palette(terminal);
                        let gliding = if cursor_smooth && marked_text.is_none() {
                            glide_cursor(&cursor_glide, terminal.cursor(), window)
                        } else {
                            cursor_glide.set(None);
                            None
                        };
                        let painter = Painter {
                            terminal,
                            palette: &palette,
                            style: &style,
                            origin,
                            cell,
                            matches: &matches,
                            current,
                            link: link.as_ref(),
                            gutter: padding,
                            images: &images,
                            cursor_at: gliding,
                            hints: hints
                                .as_ref()
                                .map(|(hints, typed)| (&hints[..], &typed[..])),
                            blocks: blocks_on.then_some(hovered_block.as_ref()),
                        };
                        let paint = |window: &mut Window, cx: &mut App| {
                            if let Some(row) = above.filter(|_| shift > px(0.)) {
                                let painter = Painter {
                                    origin: origin - point(px(0.), cell.height),
                                    ..painter
                                };
                                painter.paint_backgrounds(row, 0, window);
                                painter.paint_text(row.cells(), 0, 0, window, cx);
                            }
                            painter.paint(focused, cursor_on, marked_text.as_deref(), window, cx);
                        };
                        if shift > px(0.) {
                            // Keep the lines moved off the grid out of the
                            // padding.
                            let grid = Bounds::new(
                                bounds.origin,
                                size(bounds.size.width, cell.height * terminal.rows() as f32),
                            );
                            window
                                .with_content_mask(Some(ContentMask { bounds: grid }), |window| {
                                    paint(window, cx)
                                });
                        } else {
                            paint(window, cx);
                        }
                        images.borrow_mut().prune(window);
                        if let Some(sent) = echoed.take() {
                            log::debug!(
                                target: "hideterm::latency",
                                "key to frame: {:.1} ms",
                                sent.elapsed().as_secs_f64() * 1000.
                            );
                        }
                    },
                )
                .size_full(),
            )
            .when_some(shade, |view, shade| {
                view.child(div().absolute().inset_0().bg(shade))
            })
            .when_some(flash, |view, flash| {
                view.child(div().absolute().inset_0().bg(flash))
            })
            .children(search_bar)
            .children(replay_bar)
            .children(tmux_banner)
            .children(block_toolbar)
            .children(context_menu)
    }
}

/// A command's run time, briefly: 340ms, 2.3s, 4m 05s, 1h 02m.
fn format_duration(duration: Duration) -> String {
    let ms = duration.as_millis();
    let s = duration.as_secs();
    if ms < 1000 {
        format!("{ms}ms")
    } else if s < 60 {
        format!("{:.1}s", duration.as_secs_f32())
    } else if s < 3600 {
        format!("{}m {:02}s", s / 60, s % 60)
    } else {
        format!("{}h {:02}m", s / 3600, s / 60 % 60)
    }
}

/// Moves the drawn cursor toward `cursor`'s cell, time-based so it glides
/// alike at any frame rate. Returns where to draw it, or None once there.
fn glide_cursor(
    glide: &StdCell<Option<(f32, f32, Instant)>>,
    cursor: hideterm_core::Cursor,
    window: &mut Window,
) -> Option<(f32, f32)> {
    let target = (cursor.x as f32, cursor.y as f32);
    let now = Instant::now();
    let Some((x, y, then)) = glide.get() else {
        glide.set(Some((target.0, target.1, now)));
        return None;
    };
    if (y - target.1).abs() > CURSOR_GLIDE_LINES {
        glide.set(Some((target.0, target.1, now)));
        return None;
    }
    let elapsed = now.duration_since(then).as_secs_f32();
    let keep = (-elapsed / CURSOR_GLIDE.as_secs_f32()).exp();
    let (x, y) = (
        target.0 + (x - target.0) * keep,
        target.1 + (y - target.1) * keep,
    );
    if (x - target.0).abs() < 0.02 && (y - target.1).abs() < 0.02 {
        glide.set(Some((target.0, target.1, now)));
        return None;
    }
    glide.set(Some((x, y, now)));
    window.request_animation_frame();
    Some((x, y))
}

/// Follows the mouse while a button is held, even outside the window, so
/// drags keep selecting and programs get their release.
fn listen_to_mouse(view: WeakEntity<TerminalView>, window: &mut Window) {
    window.on_mouse_event({
        let view = view.clone();
        move |event: &MouseMoveEvent, phase, _, cx: &mut App| {
            if phase == DispatchPhase::Bubble {
                let _ = view.update(cx, |view, cx| view.on_mouse_move(event, cx));
            }
        }
    });
    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx: &mut App| {
        if phase == DispatchPhase::Bubble {
            let _ = view.update(cx, |view, cx| view.on_mouse_up(event, cx));
        }
    });
}

/// The modifier that makes links clickable: Cmd on macOS, Ctrl elsewhere.
fn is_link_modifier(modifiers: Modifiers) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

fn core_button(button: MouseButton) -> Option<hideterm_core::MouseButton> {
    match button {
        MouseButton::Left => Some(hideterm_core::MouseButton::Left),
        MouseButton::Middle => Some(hideterm_core::MouseButton::Middle),
        MouseButton::Right => Some(hideterm_core::MouseButton::Right),
        _ => None,
    }
}

/// The font and metrics for drawing the grid.
#[derive(Clone)]
struct TextStyle {
    font: gpui::Font,
    font_size: Pixels,
    line_height: Pixels,
}

impl TextStyle {
    fn new(settings: &ViewSettings) -> Self {
        Self {
            font: settings.font.clone(),
            font_size: settings.font_size,
            line_height: (settings.font_size * settings.line_height).round(),
        }
    }

    /// The size of one grid cell: the font's advance width by the line height.
    fn cell_size(&self, window: &Window) -> gpui::Size<Pixels> {
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&self.font);
        let width = text_system
            .advance(font_id, self.font_size, 'm')
            .map(|advance| advance.width)
            .unwrap_or(self.font_size * 0.6);
        size(width, self.line_height)
    }
}

/// Resizes the pane to as many cells as fit in `bounds`.
fn fit_pane_to(pane: &Pane, bounds: Bounds<Pixels>, cell: gpui::Size<Pixels>) {
    let cols = (bounds.size.width / cell.width).floor().max(1.) as u16;
    let rows = (bounds.size.height / cell.height).floor().max(1.) as u16;
    // Whole pixels: what the PTY reports, and what images are sized by.
    let size = PtySize {
        cols,
        rows,
        cell_width: f32::from(cell.width).round() as u16,
        cell_height: f32::from(cell.height).round() as u16,
    };
    if let Err(error) = pane.resize(size) {
        log::warn!("failed to resize the terminal: {error:#}");
    }
}

pub fn to_hsla(rgb: Rgb) -> Hsla {
    Rgba {
        r: f32::from(rgb.r) / 255.,
        g: f32::from(rgb.g) / 255.,
        b: f32::from(rgb.b) / 255.,
        a: 1.,
    }
    .into()
}

/// The terminal's palette, with the default colors swapped when the program
/// turned the screen to reverse video.
fn effective_palette(terminal: &Terminal) -> Cow<'_, Palette> {
    let palette = terminal.palette();
    if terminal.reverse_video() {
        let mut swapped = palette.clone();
        std::mem::swap(&mut swapped.foreground, &mut swapped.background);
        Cow::Owned(swapped)
    } else {
        Cow::Borrowed(palette)
    }
}

/// The colors a cell is actually drawn with, after inverse, hidden and dim.
struct CellColors {
    fg: Hsla,
    bg: Option<Hsla>,
    underline: Hsla,
}

fn cell_colors(style: &Style, palette: &Palette) -> CellColors {
    let mut fg = palette.resolve(style.fg, palette.foreground);
    let mut bg = palette.resolve(style.bg, palette.background);
    let mut has_bg = style.bg != Color::Default;
    if style.flags.contains(Flags::INVERSE) {
        std::mem::swap(&mut fg, &mut bg);
        has_bg = true;
    }
    if style.flags.contains(Flags::HIDDEN) {
        fg = bg;
    }
    let mut fg = to_hsla(fg);
    if style.flags.contains(Flags::DIM) {
        fg = fg.opacity(DIM_OPACITY);
    }
    let underline = match style.underline_color {
        Color::Default => fg,
        color => to_hsla(palette.resolve(color, palette.foreground)),
    };
    CellColors {
        fg,
        bg: has_bg.then(|| to_hsla(bg)),
        underline,
    }
}

/// Draws one frame of a terminal.
struct Painter<'a> {
    terminal: &'a Terminal,
    /// The colors to draw with (see [`effective_palette`]).
    palette: &'a Palette,
    style: &'a TextStyle,
    origin: gpui::Point<Pixels>,
    cell: gpui::Size<Pixels>,
    /// Search matches in view, and the one being shown.
    matches: &'a [SearchMatch],
    current: Option<SearchMatch>,
    /// The link under the mouse, underlined.
    link: Option<&'a Link>,
    /// The width of the margin left of the grid, where prompt marks go.
    gutter: Pixels,
    images: &'a RefCell<ImageCache>,
    /// Where the cursor is drawn while it glides, in cells; None when it is
    /// in its cell.
    cursor_at: Option<(f32, f32)>,
    /// Quick select's labels and what has been typed, while they are up.
    hints: Option<(&'a [Hint], &'a str)>,
    /// Command blocks: a line between them, and the one under the mouse
    /// lit. None when they are off.
    blocks: Option<Option<&'a CommandBlock>>,
}

impl Painter<'_> {
    fn paint(
        &self,
        focused: bool,
        cursor_on: bool,
        marked: Option<&str>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let selection = to_hsla(self.palette.selection);
        for y in 0..self.terminal.rows() {
            let row = self.terminal.visible_row(y);
            if let Some(Mark::Prompt(state)) = row.mark() {
                self.paint_prompt_mark(state, y, window);
            }
            self.paint_backgrounds(row, y, window);
            if let Some(hovered) = self.blocks {
                self.paint_block_line(row, hovered, y, window);
            }
            self.paint_images(row, y, window);
            self.paint_matches(y, window);
            let selected = self.terminal.selected_columns(y);
            if let Some(columns) = &selected {
                let width = self.cell.width * columns.len() as f32;
                let origin = self.cell_origin(columns.start, y);
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, self.cell.height)),
                    selection,
                ));
            }
            match (selected, self.palette.selection_text) {
                // Selected text in the theme's own color, if it has one.
                (Some(columns), Some(text)) => {
                    let cells = row.cells();
                    let end = columns.end.min(cells.len());
                    let start = columns.start.min(end);
                    let recolored: Vec<Cell> = cells[start..end]
                        .iter()
                        .map(|cell| {
                            let mut cell = cell.clone();
                            cell.style.fg = Color::Rgb(text.r, text.g, text.b);
                            cell.style.flags.remove(Flags::INVERSE | Flags::DIM);
                            cell
                        })
                        .collect();
                    self.paint_text(&cells[..start], 0, y, window, cx);
                    self.paint_text(&recolored, start, y, window, cx);
                    self.paint_text(&cells[end..], end, y, window, cx);
                }
                _ => self.paint_text(row.cells(), 0, y, window, cx),
            }
        }
        if let Some(link) = self.link {
            self.paint_link(link, window);
        }
        if let Some((hints, typed)) = self.hints {
            self.paint_hints(hints, typed, window, cx);
            return;
        }
        if let Some(marked) = marked {
            self.paint_marked_text(marked, window, cx);
        } else if self.terminal.cursor_visible() && (cursor_on || !focused) {
            self.paint_cursor(focused, window, cx);
        }
    }

    /// Quick select: the screen dimmed, what can be picked lit, and each
    /// one's label over its start, less what has been typed of it.
    fn paint_hints(&self, hints: &[Hint], typed: &str, window: &mut Window, cx: &mut gpui::App) {
        let palette = self.palette;
        let cols = self.terminal.cols();
        let rows = self.terminal.rows();
        let top = self.terminal.line_of_view_row(0);
        window.paint_quad(fill(
            Bounds::new(
                self.cell_origin(0, 0),
                size(
                    self.cell.width * cols as f32,
                    self.cell.height * rows as f32,
                ),
            ),
            to_hsla(palette.background).opacity(0.6),
        ));
        let lit = to_hsla(palette.colors[2]);
        let badge = to_hsla(palette.colors[3]);
        let live: Vec<&Hint> = hints
            .iter()
            .filter(|hint| hint.label.starts_with(typed))
            .collect();
        for hint in &live {
            for y in 0..rows {
                let Some(columns) = hint.candidate.columns(top + y, cols) else {
                    continue;
                };
                let row = self.terminal.visible_row(y);
                let cells = row.cells();
                let end = columns.end.min(cells.len());
                let start = columns.start.min(end);
                let bounds = Bounds::new(
                    self.cell_origin(start, y),
                    size(self.cell.width * (end - start) as f32, self.cell.height),
                );
                window.paint_quad(fill(bounds, to_hsla(palette.background)));
                window.paint_quad(fill(bounds, lit.opacity(0.18)));
                let recolored: Vec<Cell> = cells[start..end]
                    .iter()
                    .map(|cell| {
                        let mut cell = cell.clone();
                        cell.style.fg = Color::Rgb(
                            palette.foreground.r,
                            palette.foreground.g,
                            palette.foreground.b,
                        );
                        cell.style.bg = Color::Default;
                        cell.style.flags.remove(Flags::INVERSE | Flags::DIM);
                        cell
                    })
                    .collect();
                self.paint_text(&recolored, start, y, window, cx);
            }
        }
        for hint in live {
            let start = hint.candidate.start;
            let Some(y) = start.line.checked_sub(top).filter(|&y| y < rows) else {
                continue;
            };
            let label = &hint.label[typed.len()..];
            let mut font = self.style.font.clone();
            font.weight = FontWeight::BOLD;
            let run = TextRun {
                len: label.len(),
                font,
                color: to_hsla(palette.background),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window.text_system().shape_line(
                label.to_owned().into(),
                self.style.font_size,
                &[run],
                Some(self.cell.width),
            );
            let origin = self.cell_origin(start.col, y);
            let width = self.cell.width * label.chars().count() as f32;
            window.paint_quad(
                fill(Bounds::new(origin, size(width, self.cell.height)), badge)
                    .corner_radii(px(3.)),
            );
            if let Err(error) =
                line.paint(origin, self.cell.height, TextAlign::Left, None, window, cx)
            {
                log::warn!("failed to draw a quick select label: {error:#}");
            }
        }
    }

    /// Draws text an input method is composing over the cursor, underlined,
    /// as text editors do.
    fn paint_marked_text(&self, marked: &str, window: &mut Window, cx: &mut gpui::App) {
        let palette = self.palette;
        let cursor = self.terminal.cursor();
        let run = TextRun {
            len: marked.len(),
            font: self.style.font.clone(),
            color: to_hsla(palette.foreground),
            background_color: None,
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                color: Some(to_hsla(palette.cursor)),
                wavy: false,
            }),
            strikethrough: None,
        };
        let line = window.text_system().shape_line(
            marked.to_owned().into(),
            self.style.font_size,
            &[run],
            None,
        );
        let origin = self.cell_origin(cursor.x, cursor.y);
        window.paint_quad(fill(
            Bounds::new(origin, size(line.width, self.cell.height)),
            to_hsla(palette.background),
        ));
        if let Err(error) = line.paint(origin, self.cell.height, TextAlign::Left, None, window, cx)
        {
            log::warn!("failed to draw composed text: {error:#}");
        }
    }

    /// Command blocks on line `y`: a hairline above each prompt, and the
    /// block under the mouse tinted, with a bar in the margin in the color
    /// of how its command went.
    fn paint_block_line(
        &self,
        row: &Row,
        hovered: Option<&CommandBlock>,
        y: usize,
        window: &mut Window,
    ) {
        let width = self.cell.width * self.terminal.cols() as f32 + self.gutter * 2.;
        let left = self.cell_origin(0, y) - point(self.gutter, px(0.));
        let fg = to_hsla(self.palette.foreground);
        if y > 0 && matches!(row.mark(), Some(Mark::Prompt(_))) {
            window.paint_quad(fill(
                Bounds::new(left, size(width, px(1.))),
                fg.opacity(0.12),
            ));
        }
        let line = self.terminal.line_of_view_row(y);
        let Some(block) = hovered.filter(|block| (block.prompt..=block.end).contains(&line)) else {
            return;
        };
        window.paint_quad(fill(
            Bounds::new(left, size(width, self.cell.height)),
            fg.opacity(0.045),
        ));
        let color = match block.state {
            CommandState::Succeeded => to_hsla(self.palette.colors[2]),
            CommandState::Failed(_) => to_hsla(self.palette.colors[1]),
            CommandState::Running => to_hsla(self.palette.colors[3]),
            CommandState::Waiting => fg.opacity(0.3),
        };
        let bar = px(2.).min(self.gutter / 3.);
        if bar > px(0.) {
            let x = left.x + self.gutter / 2. - bar / 2.;
            window.paint_quad(fill(
                Bounds::new(point(x, left.y), size(bar, self.cell.height)),
                color.opacity(0.7),
            ));
        }
    }

    /// A dot in the margin beside a prompt, colored by how its command went,
    /// when shell integration reports prompts. Needs a margin to go in.
    fn paint_prompt_mark(&self, state: CommandState, y: usize, window: &mut Window) {
        let diameter = px(6.).min(self.gutter * 0.6).min(self.cell.height * 0.4);
        if diameter < px(2.) {
            return;
        }
        let color = match state {
            CommandState::Succeeded => to_hsla(self.palette.colors[2]),
            CommandState::Failed(_) => to_hsla(self.palette.colors[1]),
            CommandState::Waiting | CommandState::Running => {
                to_hsla(self.palette.foreground).opacity(0.3)
            }
        };
        let center = self.cell_origin(0, y) + point(-self.gutter / 2., self.cell.height / 2.);
        let bounds = Bounds::new(
            center - point(diameter / 2., diameter / 2.),
            size(diameter, diameter),
        );
        window.paint_quad(fill(bounds, color).corner_radii(diameter / 2.));
    }

    /// Underlines the link under the mouse.
    fn paint_link(&self, link: &Link, window: &mut Window) {
        let cols = self.terminal.cols();
        let color = to_hsla(self.palette.colors[4]);
        let thickness = px(1.).max(self.cell.height / 16.);
        for y in 0..self.terminal.rows() {
            let line = self.terminal.line_of_view_row(y);
            if let Some(columns) = link.columns(line, cols) {
                let origin = self.cell_origin(columns.start, y)
                    + point(px(0.), self.cell.height - thickness * 2.);
                let width = self.cell.width * columns.len() as f32;
                window.paint_quad(fill(Bounds::new(origin, size(width, thickness)), color));
            }
        }
    }

    /// Highlights search matches on line `y` of the view: all of them
    /// softly, the one being shown strongly.
    fn paint_matches(&self, y: usize, window: &mut Window) {
        if self.matches.is_empty() {
            return;
        }
        let line = self.terminal.line_of_view_row(y);
        let cols = self.terminal.cols();
        let color = to_hsla(self.palette.colors[3]);
        for found in self.matches {
            let Some(columns) = found.columns(line, cols) else {
                continue;
            };
            let bounds = Bounds::new(
                self.cell_origin(columns.start, y),
                size(self.cell.width * columns.len() as f32, self.cell.height),
            );
            if Some(*found) == self.current {
                window.paint_quad(fill(bounds, color.opacity(0.55)));
                window.paint_quad(outline(bounds, color, BorderStyle::Solid));
            } else {
                window.paint_quad(fill(bounds, color.opacity(0.28)));
            }
        }
    }

    fn cell_origin(&self, x: usize, y: usize) -> gpui::Point<Pixels> {
        self.origin + point(self.cell.width * x as f32, self.cell.height * y as f32)
    }

    /// Draws the parts of images on line `y`: each image is laid out whole,
    /// from the line its top is on, and clipped to this line.
    fn paint_images(&self, row: &Row, y: usize, window: &mut Window) {
        if row.images().is_empty() {
            return;
        }
        let line = Bounds::new(
            self.cell_origin(0, y),
            size(
                self.cell.width * self.terminal.cols() as f32,
                self.cell.height,
            ),
        );
        let mut cache = self.images.borrow_mut();
        for slice in row.images() {
            let top_left =
                self.cell_origin(slice.col, y) - point(px(0.), self.cell.height * slice.row as f32);
            let image = Bounds::new(
                top_left,
                size(
                    self.cell.width * slice.width,
                    self.cell.height * slice.height,
                ),
            );
            let render = cache.get(&slice.image);
            if let Err(error) =
                window.paint_image(line, image, Default::default(), render, 0, false)
            {
                log::warn!("could not draw an image: {error:#}");
            }
        }
    }

    /// Fills each run of cells that share a non-default background.
    fn paint_backgrounds(&self, row: &Row, y: usize, window: &mut Window) {
        let palette = self.palette;
        let cells = row.cells();
        let mut x = 0;
        while x < cells.len() {
            let Some(bg) = cell_colors(&cells[x].style, palette).bg else {
                x += 1;
                continue;
            };
            let start = x;
            while x < cells.len() && cell_colors(&cells[x].style, palette).bg == Some(bg) {
                x += 1;
            }
            let width = self.cell.width * (x - start) as f32;
            let bounds = Bounds::new(self.cell_origin(start, y), size(width, self.cell.height));
            window.paint_quad(fill(bounds, bg));
        }
    }

    /// Draws the row's text. Single-width cells are shaped together, with one
    /// run per style; each wide character is drawn on its own, so it can take
    /// two cells.
    fn paint_text(
        &self,
        cells: &[Cell],
        first_col: usize,
        y: usize,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let mut x = 0;
        while x < cells.len() {
            if cells[x].width == Width::Wide {
                let force = Some(self.cell.width * 2.);
                self.paint_cells(&cells[x..=x], first_col + x, y, force, window, cx);
                x += 1;
                continue;
            }
            if cells[x].width == Width::Spacer {
                x += 1;
                continue;
            }
            let start = x;
            while x < cells.len() && cells[x].width == Width::Single {
                x += 1;
            }
            if cells[start..x]
                .iter()
                .any(|cell| cell.c != ' ' || !cell.style.flags.is_empty())
            {
                self.paint_cells(
                    &cells[start..x],
                    first_col + start,
                    y,
                    Some(self.cell.width),
                    window,
                    cx,
                );
            }
        }
    }

    fn paint_cells(
        &self,
        cells: &[Cell],
        x: usize,
        y: usize,
        force_width: Option<Pixels>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        let palette = self.palette;
        let mut text = String::new();
        let mut runs: Vec<TextRun> = Vec::new();
        for cell in cells {
            let start = text.len();
            cell.push_text(&mut text);
            let run = self.text_run(&cell.style, palette, text.len() - start);
            match runs.last_mut() {
                Some(last) if same_look(last, &run) => last.len += run.len,
                _ => runs.push(run),
            }
        }
        let line =
            window
                .text_system()
                .shape_line(text.into(), self.style.font_size, &runs, force_width);
        if let Err(error) = line.paint(
            self.cell_origin(x, y),
            self.cell.height,
            TextAlign::Left,
            None,
            window,
            cx,
        ) {
            log::warn!("failed to draw a line: {error:#}");
        }
    }

    // TODO(M2): draw double, dotted and dashed underlines as such.
    fn text_run(&self, style: &Style, palette: &Palette, len: usize) -> TextRun {
        let colors = cell_colors(style, palette);
        let flags = style.flags;
        let mut font = self.style.font.clone();
        if flags.contains(Flags::BOLD) {
            font.weight = FontWeight::BOLD;
        }
        if flags.contains(Flags::ITALIC) {
            font.style = FontStyle::Italic;
        }
        TextRun {
            len,
            font,
            color: colors.fg,
            background_color: None,
            underline: flags
                .intersects(Flags::ALL_UNDERLINES)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(colors.underline),
                    wavy: flags.contains(Flags::CURLY_UNDERLINE),
                }),
            strikethrough: flags
                .contains(Flags::STRIKETHROUGH)
                .then(|| StrikethroughStyle {
                    thickness: px(1.),
                    color: Some(colors.fg),
                }),
        }
    }

    fn paint_cursor(&self, focused: bool, window: &mut Window, cx: &mut gpui::App) {
        let cursor = self.terminal.cursor();
        let row = self.terminal.grid().row(cursor.y);
        let cell = &row[cursor.x];
        let width = if cell.width == Width::Wide {
            self.cell.width * 2.
        } else {
            self.cell.width
        };
        let origin = match self.cursor_at {
            Some((x, y)) => self.origin + point(self.cell.width * x, self.cell.height * y),
            None => self.cell_origin(cursor.x, cursor.y),
        };
        let palette = self.palette;
        let color = to_hsla(palette.cursor);

        if !focused {
            let bounds = Bounds::new(origin, size(width, self.cell.height));
            window.paint_quad(outline(bounds, color, BorderStyle::Solid));
            return;
        }
        match self.terminal.cursor_shape() {
            CursorShape::Block => {
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, self.cell.height)),
                    color,
                ));
                // Redraw the character on top in the background color, so it
                // stays readable; not while gliding between cells.
                if cell.c != ' ' && self.cursor_at.is_none() {
                    let mut style = cell.style;
                    let text = palette.cursor_text.unwrap_or(palette.background);
                    style.fg = Color::Rgb(text.r, text.g, text.b);
                    style
                        .flags
                        .remove(Flags::INVERSE | Flags::HIDDEN | Flags::DIM);
                    let cursor_cell = Cell::new(cell.c, style, cell.width);
                    let force = Some(width);
                    self.paint_cells(
                        std::slice::from_ref(&cursor_cell),
                        cursor.x,
                        cursor.y,
                        force,
                        window,
                        cx,
                    );
                }
            }
            CursorShape::Underline => {
                let bar = Bounds::new(
                    origin + point(px(0.), self.cell.height - px(2.)),
                    size(width, px(2.)),
                );
                window.paint_quad(fill(bar, color));
            }
            CursorShape::Bar => {
                window.paint_quad(fill(
                    Bounds::new(origin, size(px(2.), self.cell.height)),
                    color,
                ));
            }
        }
    }
}

/// Whether two runs can be merged into one: everything but the length matches.
fn same_look(a: &TextRun, b: &TextRun) -> bool {
    a.font == b.font
        && a.color == b.color
        && a.underline == b.underline
        && a.strikethrough == b.strikethrough
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_labels_never_start_one_another() {
        assert_eq!(hint_labels(3), ["a", "s", "d"]);
        for count in [1, 26, 27, 400] {
            let labels = hint_labels(count);
            assert_eq!(labels.len(), count);
            for a in &labels {
                assert_eq!(
                    labels.iter().filter(|b| b.starts_with(a.as_str())).count(),
                    1
                );
            }
        }
        assert_eq!(hint_labels(27)[..2], ["aa", "as"]);
        assert_eq!(hint_labels(10_000).len(), 26 * 26);
    }
}
