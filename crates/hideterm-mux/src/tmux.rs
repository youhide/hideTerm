//! tmux integration: a tmux session in control mode (`tmux -CC`), whose
//! windows and panes the UI shows as its own tabs and splits, as iTerm2
//! does.
//!
//! tmux runs in an ordinary pane, the gateway. Once it starts control mode,
//! everything it writes there is protocol lines (see `tmux_protocol`): the
//! output of each of its panes, and news of windows and layouts. This
//! module reads them, feeds each tmux pane's output to the [`Pane`] showing
//! it, and sends tmux the user's keys and requests as commands.
//!
//! [`Pane`]: crate::Pane

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fmt;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use hideterm_core::Terminal;

use crate::layout::{Axis, Layout, LayoutTree, PaneId};
use crate::pane::{EventSink, PaneEvent, Reporter, advance, lock};
use crate::pty::PtyWriter;
use crate::replay::Recorder;
use crate::tmux_protocol::{Notification, TmuxLayoutKind, parse_line, send_keys};

pub use crate::tmux_protocol::TmuxLayout;

/// What happened in the tmux session, for the UI to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TmuxEvent {
    /// A window to show as a tab.
    WindowAdded {
        window: u32,
        name: String,
        layout: TmuxLayout,
    },
    /// A window's panes changed: added, removed or resized.
    LayoutChanged {
        window: u32,
        layout: TmuxLayout,
    },
    WindowRenamed {
        window: u32,
        name: String,
    },
    WindowClosed {
        window: u32,
    },
    /// The pane with focus in `window` changed.
    PaneFocused {
        window: u32,
        pane: u32,
    },
    /// The session's current window changed.
    WindowFocused {
        window: u32,
    },
    /// Control mode ended: the tabs and panes go.
    Ended,
}

/// Asks for each window's id, whether it is the session's current one, its
/// layout and its name.
const LIST_WINDOWS: &str =
    "list-windows -F \"#{window_id} #{window_active} #{window_layout} #{window_name}\"";

/// The longest output kept for a pane no view shows yet.
const MAX_EARLY_OUTPUT: usize = 1 << 20;
/// The most bytes of keys in one `send-keys` command.
const KEYS_PER_COMMAND: usize = 1024;

/// A tmux session in control mode. Cheap to clone: clones share it.
#[derive(Clone)]
pub struct Tmux(Arc<Shared>);

struct Shared {
    /// To the tmux client process: commands, one per line.
    writer: PtyWriter,
    /// The gateway pane's events, where tmux's news go.
    on_event: EventSink,
    state: Mutex<State>,
}

/// What a command's reply is for.
#[derive(Clone, Copy, Debug)]
enum Reply {
    Ignore,
    /// `list-windows`: each window's id, layout and name.
    ListWindows,
    /// `capture-pane`: what pane is showing, when we came.
    Capture(u32),
    /// The pane's cursor, after its capture.
    Cursor(u32),
}

struct AttachedPane {
    terminal: Arc<Mutex<Terminal>>,
    recorder: Arc<Mutex<Recorder>>,
    reporter: Reporter,
}

#[derive(Default)]
struct State {
    /// The start of a line not yet complete.
    partial: Vec<u8>,
    /// Commands sent whose replies have not come, oldest first.
    pending: VecDeque<Reply>,
    /// The reply being read, and its lines so far.
    reply: Option<(Reply, Vec<Vec<u8>>)>,
    /// Panes the UI shows.
    panes: HashMap<u32, AttachedPane>,
    /// Output for panes the UI does not show yet.
    early: HashMap<u32, Vec<u8>>,
    windows: BTreeMap<u32, TmuxLayout>,
    /// The size each pane's view has room for.
    views: HashMap<u32, (u16, u16)>,
    /// The client size last asked of tmux.
    client_size: Option<(u16, u16)>,
    /// Whether the first window list came: windows before it get their
    /// screens captured.
    listed: bool,
    ended: bool,
}

impl Tmux {
    /// Starts talking to tmux, which just entered control mode in a pane
    /// that writes with `writer` and reports with `on_event`.
    pub(crate) fn start(writer: PtyWriter, on_event: EventSink) -> Self {
        let tmux = Self(Arc::new(Shared {
            writer,
            on_event,
            state: Mutex::default(),
        }));
        tmux.command(LIST_WINDOWS, Reply::ListWindows);
        tmux
    }

    /// Sends a command whose reply is for `reply`.
    fn command(&self, command: &str, reply: Reply) {
        let mut state = lock(&self.0.state);
        self.command_locked(&mut state, command, reply);
    }

    /// Sends a command, with the state locked: replies come in the order
    /// commands went.
    fn command_locked(&self, state: &mut State, command: &str, reply: Reply) {
        if state.ended {
            return;
        }
        let mut line = command.to_owned();
        if !line.ends_with('\n') {
            line.push('\n');
        }
        if self.0.writer.write(line.as_bytes()).is_ok() {
            state.pending.push_back(reply);
        }
    }

    fn emit(&self, event: TmuxEvent) {
        (self.0.on_event)(PaneEvent::Tmux(event));
    }

    /// Reads what tmux wrote in control mode.
    pub(crate) fn feed(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut events = Vec::new();
        {
            let mut state = lock(&self.0.state);
            state.partial.extend_from_slice(bytes);
            let text = std::mem::take(&mut state.partial);
            let mut lines = text.split(|&b| b == b'\n').peekable();
            while let Some(line) = lines.next() {
                if lines.peek().is_none() {
                    // No newline after it yet.
                    state.partial = line.to_vec();
                    break;
                }
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                self.line(&mut state, line, &mut events);
            }
        }
        for event in events {
            self.emit(event);
        }
    }

    fn line(&self, state: &mut State, line: &[u8], events: &mut Vec<TmuxEvent>) {
        if let Some((_, lines)) = &mut state.reply {
            if line.starts_with(b"%end ") || line.starts_with(b"%error ") {
                let (reply, lines) = state.reply.take().expect("a reply is being read");
                let error = line.starts_with(b"%error ");
                if error {
                    log::warn!(
                        "tmux: {}",
                        lines
                            .iter()
                            .map(|l| String::from_utf8_lossy(l))
                            .collect::<Vec<_>>()
                            .join(" ")
                    );
                } else {
                    self.reply(state, reply, lines, events);
                }
            } else {
                lines.push(line.to_vec());
            }
            return;
        }
        match parse_line(line) {
            Notification::Begin { ours } => {
                let reply = if ours {
                    state.pending.pop_front().unwrap_or(Reply::Ignore)
                } else {
                    Reply::Ignore
                };
                state.reply = Some((reply, Vec::new()));
            }
            Notification::End { .. } => {}
            Notification::Output { pane, data } => deliver(state, pane, &data),
            Notification::WindowAdd { .. } => {
                // Its layout and name come with the list.
                self.command_locked(state, LIST_WINDOWS, Reply::ListWindows);
            }
            Notification::WindowClose { window } => {
                if let Some(layout) = state.windows.remove(&window) {
                    for pane in layout.panes() {
                        state.early.remove(&pane);
                        state.views.remove(&pane);
                    }
                    events.push(TmuxEvent::WindowClosed { window });
                }
            }
            Notification::WindowRenamed { window, name } => {
                if state.windows.contains_key(&window) {
                    events.push(TmuxEvent::WindowRenamed { window, name });
                }
            }
            Notification::LayoutChange { window, layout } => {
                let Some(layout) = TmuxLayout::parse(&layout) else {
                    log::warn!("tmux: a layout hideTerm cannot read: {layout}");
                    return;
                };
                if let Some(known) = state.windows.get_mut(&window) {
                    for pane in known.panes() {
                        if !layout.panes().contains(&pane) {
                            state.views.remove(&pane);
                        }
                    }
                    *known = layout.clone();
                    fit_panes(state, &layout);
                    events.push(TmuxEvent::LayoutChanged { window, layout });
                }
            }
            Notification::WindowPaneChanged { window, pane } => {
                events.push(TmuxEvent::PaneFocused { window, pane });
            }
            Notification::SessionWindowChanged { window } => {
                events.push(TmuxEvent::WindowFocused { window });
            }
            Notification::SessionChanged => {}
            Notification::Exit { reason } => {
                if let Some(reason) = reason {
                    log::info!("tmux: control mode ended: {reason}");
                }
                if !state.ended {
                    state.ended = true;
                    events.push(TmuxEvent::Ended);
                }
            }
            Notification::Other(_) => {}
        }
    }

    fn reply(
        &self,
        state: &mut State,
        reply: Reply,
        lines: Vec<Vec<u8>>,
        events: &mut Vec<TmuxEvent>,
    ) {
        match reply {
            Reply::Ignore => {}
            Reply::ListWindows => {
                let first = !state.listed;
                state.listed = true;
                let mut focused = None;
                for line in lines {
                    let line = String::from_utf8_lossy(&line);
                    let mut words = line.splitn(4, ' ');
                    let (Some(id), Some(active), Some(layout)) =
                        (words.next(), words.next(), words.next())
                    else {
                        continue;
                    };
                    let name = words.next().unwrap_or_default().to_owned();
                    let Some(window) = id.strip_prefix('@').and_then(|id| id.parse().ok()) else {
                        continue;
                    };
                    let Some(layout) = TmuxLayout::parse(layout) else {
                        continue;
                    };
                    if state.windows.contains_key(&window) {
                        continue;
                    }
                    if first {
                        // Panes that were there before us: show what they
                        // show now.
                        for pane in layout.panes() {
                            self.command_locked(
                                state,
                                &format!("capture-pane -p -e -t %{pane}"),
                                Reply::Capture(pane),
                            );
                            self.command_locked(
                                state,
                                &format!(
                                    "display-message -p -t %{pane} \"#{{cursor_x}} #{{cursor_y}}\""
                                ),
                                Reply::Cursor(pane),
                            );
                        }
                    }
                    state.windows.insert(window, layout.clone());
                    events.push(TmuxEvent::WindowAdded {
                        window,
                        name,
                        layout,
                    });
                    if first && active == "1" {
                        focused = Some(window);
                    }
                }
                if let Some(window) = focused {
                    events.push(TmuxEvent::WindowFocused { window });
                }
            }
            Reply::Capture(pane) => {
                // Draw it over whatever came before: it is all in there.
                let mut screen = b"\x1b[H\x1b[2J\x1b[0m".to_vec();
                for (i, line) in lines.iter().enumerate() {
                    if i > 0 {
                        screen.extend_from_slice(b"\r\n");
                    }
                    screen.extend_from_slice(line);
                }
                deliver(state, pane, &screen);
            }
            Reply::Cursor(pane) => {
                let line = lines
                    .first()
                    .map(|l| String::from_utf8_lossy(l).into_owned());
                let position = line.and_then(|line| {
                    let (x, y) = line.split_once(' ')?;
                    Some((x.parse::<u32>().ok()?, y.trim().parse::<u32>().ok()?))
                });
                if let Some((x, y)) = position {
                    deliver(state, pane, format!("\x1b[{};{}H", y + 1, x + 1).as_bytes());
                }
            }
        }
    }

    /// Starts feeding pane `pane`'s output to `terminal`, beginning with
    /// what came before.
    pub(crate) fn attach(
        &self,
        pane: u32,
        terminal: Arc<Mutex<Terminal>>,
        recorder: Arc<Mutex<Recorder>>,
        reporter: Reporter,
    ) {
        let mut state = lock(&self.0.state);
        state.panes.insert(
            pane,
            AttachedPane {
                terminal,
                recorder,
                reporter,
            },
        );
        if let Some(early) = state.early.remove(&pane) {
            deliver(&mut state, pane, &early);
        }
    }

    /// No view shows pane `pane` any more.
    pub(crate) fn detach(&self, pane: u32) {
        let mut state = lock(&self.0.state);
        state.panes.remove(&pane);
        state.views.remove(&pane);
    }

    /// Control mode ended, or the tmux client exited.
    pub(crate) fn ended(&self) {
        let newly = {
            let mut state = lock(&self.0.state);
            !std::mem::replace(&mut state.ended, true)
        };
        if newly {
            self.emit(TmuxEvent::Ended);
        }
    }

    pub fn has_ended(&self) -> bool {
        lock(&self.0.state).ended
    }

    /// Types `bytes` into pane `pane`.
    pub(crate) fn send_keys(&self, pane: u32, bytes: &[u8]) -> Result<()> {
        let mut state = lock(&self.0.state);
        for chunk in bytes.chunks(KEYS_PER_COMMAND) {
            self.command_locked(&mut state, &send_keys(pane, chunk), Reply::Ignore);
        }
        Ok(())
    }

    /// Pane `pane`'s view has room for `cols` by `rows`: asks tmux for a
    /// client size that gives the panes of its window that room.
    pub(crate) fn pane_view_resized(&self, pane: u32, cols: u16, rows: u16) {
        let mut state = lock(&self.0.state);
        if state.views.get(&pane) == Some(&(cols, rows)) {
            return;
        }
        state.views.insert(pane, (cols, rows));
        let Some(layout) = state.windows.values().find(|l| l.panes().contains(&pane)) else {
            return;
        };
        let Some(size) = needed_size(layout, &state.views) else {
            return;
        };
        if state.client_size != Some(size) {
            state.client_size = Some(size);
            self.command_locked(
                &mut state,
                &format!("refresh-client -C {},{}", size.0, size.1),
                Reply::Ignore,
            );
        }
    }

    /// Splits pane `pane`: side by side for [`Axis::Horizontal`].
    pub fn split(&self, pane: u32, axis: Axis) {
        let flag = match axis {
            Axis::Horizontal => "-h",
            Axis::Vertical => "-v",
        };
        self.command(&format!("split-window {flag} -t %{pane}"), Reply::Ignore);
    }

    pub fn kill_pane(&self, pane: u32) {
        self.command(&format!("kill-pane -t %{pane}"), Reply::Ignore);
    }

    pub fn new_window(&self) {
        self.command("new-window", Reply::Ignore);
    }

    pub fn kill_window(&self, window: u32) {
        self.command(&format!("kill-window -t @{window}"), Reply::Ignore);
    }

    pub fn select_pane(&self, pane: u32) {
        self.command(&format!("select-pane -t %{pane}"), Reply::Ignore);
    }

    pub fn select_window(&self, window: u32) {
        self.command(&format!("select-window -t @{window}"), Reply::Ignore);
    }

    /// Leaves control mode; the session goes on without us.
    pub fn detach_client(&self) {
        self.command("detach-client", Reply::Ignore);
    }
}

/// Sends `bytes` to the terminal of pane `pane`, or keeps them until one
/// shows it.
fn deliver(state: &mut State, pane: u32, bytes: &[u8]) {
    let Some(attached) = state.panes.get_mut(&pane) else {
        let early = state.early.entry(pane).or_default();
        if early.len() + bytes.len() <= MAX_EARLY_OUTPUT {
            early.extend_from_slice(bytes);
        }
        return;
    };
    let advanced = advance(&attached.terminal, &attached.recorder, bytes);
    // tmux answers its programs' queries itself.
    attached
        .reporter
        .report(advanced.events, &advanced.title, advanced.syncing);
}

/// Gives each shown pane of `layout` the size tmux gave it.
fn fit_panes(state: &mut State, layout: &TmuxLayout) {
    for (pane, cols, rows) in layout.pane_sizes() {
        let Some(attached) = state.panes.get(&pane) else {
            continue;
        };
        let mut terminal = lock(&attached.terminal);
        if (terminal.cols(), terminal.rows()) != (cols.into(), rows.into()) {
            terminal.resize(cols.into(), rows.into());
            lock(&attached.recorder).resized(&terminal);
        }
    }
}

/// The window size that gives each pane of `layout` the room its view has,
/// once every view has said: panes side by side add up, with a column
/// between each.
fn needed_size(layout: &TmuxLayout, views: &HashMap<u32, (u16, u16)>) -> Option<(u16, u16)> {
    match &layout.kind {
        TmuxLayoutKind::Pane(pane) => views.get(pane).copied(),
        TmuxLayoutKind::Split(axis, children) => {
            let sizes: Option<Vec<(u16, u16)>> = children
                .iter()
                .map(|child| needed_size(child, views))
                .collect();
            let sizes = sizes?;
            let gaps = sizes.len().saturating_sub(1) as u16;
            Some(match axis {
                Axis::Horizontal => (
                    sizes.iter().map(|s| s.0).sum::<u16>() + gaps,
                    sizes.iter().map(|s| s.1).max()?,
                ),
                Axis::Vertical => (
                    sizes.iter().map(|s| s.0).max()?,
                    sizes.iter().map(|s| s.1).sum::<u16>() + gaps,
                ),
            })
        }
    }
}

impl TmuxLayout {
    /// The same splits as a [`Layout`], with `id` naming each pane and
    /// `focused` having focus (the first pane, if it is not there).
    pub fn to_layout(&self, id: &impl Fn(u32) -> PaneId, focused: Option<u32>) -> Layout {
        let panes = self.panes();
        let focused = focused
            .filter(|pane| panes.contains(pane))
            .unwrap_or(panes[0]);
        Layout::from_tree(self.tree(id), id(focused))
    }

    fn tree(&self, id: &impl Fn(u32) -> PaneId) -> LayoutTree {
        match &self.kind {
            TmuxLayoutKind::Pane(pane) => LayoutTree::Pane(id(*pane)),
            TmuxLayoutKind::Split(axis, children) => {
                let length = |child: &TmuxLayout| match axis {
                    Axis::Horizontal => f32::from(child.width),
                    Axis::Vertical => f32::from(child.height),
                };
                let total: f32 = children.iter().map(length).sum::<f32>().max(1.);
                LayoutTree::Split(
                    *axis,
                    children
                        .iter()
                        .map(|child| (child.tree(id), length(child) / total))
                        .collect(),
                )
            }
        }
    }
}

impl fmt::Debug for Tmux {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tmux")
    }
}

impl PartialEq for Tmux {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Tmux {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_room_for_every_pane() {
        let layout = TmuxLayout::parse(
            "fd36,100x30,0,0{50x30,0,0,0,49x30,51,0[49x15,51,0,1,49x14,51,16,2]}",
        )
        .unwrap();
        let mut views = HashMap::from([(0, (60, 40)), (1, (50, 20))]);
        assert_eq!(needed_size(&layout, &views), None, "pane 2 has not said");
        views.insert(2, (50, 19));
        assert_eq!(needed_size(&layout, &views), Some((111, 40)));
    }

    #[test]
    fn layouts_become_splits() {
        let layout = TmuxLayout::parse("6b8b,100x30,0,0{50x30,0,0,4,49x30,51,0,7}").unwrap();
        let ours = layout.to_layout(&|pane| PaneId(u64::from(pane) + 100), Some(7));
        assert_eq!(ours.panes(), [PaneId(104), PaneId(107)]);
        assert_eq!(ours.focused(), PaneId(107));
    }
}
