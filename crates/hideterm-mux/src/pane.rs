use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use hideterm_core::{Modes, Terminal, TerminalEvent, Triggered};

use crate::client::{MuxClient, RemoteEvent, RemoteInput};
use crate::pty::{Pty, PtySize, PtyWriter, SpawnOptions};
use crate::replay::{Recorder, Replay};
use crate::tmux::{Tmux, TmuxEvent};

/// What a [`Pane`] reports to whoever displays it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneEvent {
    /// The screen changed and should be redrawn.
    Changed,
    /// The program set a new title.
    TitleChanged(String),
    /// The program wants this text on the clipboard.
    ClipboardStore(String),
    /// The program rang the bell.
    Bell,
    /// The program asked for a desktop notification.
    Notification { title: Option<String>, body: String },
    /// A command the shell ran ended (known with shell integration).
    CommandFinished {
        /// The command line, if the shell reported it.
        command: Option<String>,
        status: i32,
        /// How long it ran.
        duration: Duration,
    },
    /// A line matched a trigger that reports.
    Triggered(Triggered),
    /// tmux started control mode in this pane (`tmux -CC`): its windows
    /// and panes are to be shown with [`Pane::tmux`].
    TmuxStarted(Tmux),
    /// News from the tmux session this pane runs in control mode.
    Tmux(TmuxEvent),
    /// The process exited; the pane will not change any more.
    Exited,
}

/// The memory instant replay may use until the UI says otherwise.
pub const DEFAULT_REPLAY_MEMORY: usize = 8 << 20;

/// How long a program may hold off redraws with synchronized output before
/// the screen is shown anyway, so a program that forgets to end its frame
/// cannot freeze the display.
const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_millis(150);

pub(crate) type EventSink = Arc<dyn Fn(PaneEvent) + Send + Sync>;

/// A terminal session: a process in a PTY, or a pane of a tmux session in
/// control mode, and the screen it draws.
///
/// For a PTY, a reader thread feeds the process output into the
/// [`Terminal`], answers the queries it contains, and reports
/// [`PaneEvent`]s. The UI sends input with [`Pane::write`] and reads the
/// screen with [`Pane::terminal`].
pub struct Pane {
    terminal: Arc<Mutex<Terminal>>,
    /// What the program wrote, for instant replay. Locked after `terminal`
    /// when both are.
    recorder: Arc<Mutex<Recorder>>,
    backend: Backend,
}

enum Backend {
    Pty {
        pty: Pty,
        writer: PtyWriter,
        /// The tmux session in control mode here, if any.
        tmux: Arc<Mutex<Option<Tmux>>>,
    },
    Tmux {
        tmux: Tmux,
        pane: u32,
    },
    /// A shell the session server runs, which outlives this app.
    Remote {
        client: MuxClient,
        id: Arc<OnceLock<u64>>,
        writer: PtyWriter,
        tmux: Arc<Mutex<Option<Tmux>>>,
        exited: Arc<AtomicBool>,
        working_directory: Option<PathBuf>,
    },
}

/// What feeds a pane's output to its screen, from a PTY reader or from the
/// session server: it answers queries, runs tmux control mode and reports.
fn output_handler(
    terminal: Arc<Mutex<Terminal>>,
    recorder: Arc<Mutex<Recorder>>,
    writer: PtyWriter,
    tmux: Arc<Mutex<Option<Tmux>>>,
    on_event: EventSink,
) -> impl FnMut(&[u8]) + Send + 'static {
    let mut reporter = Reporter::new(on_event.clone());
    move |bytes| {
        let advanced = advance(&terminal, &recorder, bytes);
        if !advanced.responses.is_empty() {
            let _ = writer.write(&advanced.responses);
        }
        for event in &advanced.events {
            if *event == TerminalEvent::TmuxStarted {
                let session = Tmux::start(writer.clone(), on_event.clone());
                *lock(&tmux) = Some(session.clone());
                on_event(PaneEvent::TmuxStarted(session));
            }
        }
        let session = lock(&tmux).clone();
        if let Some(session) = &session {
            session.feed(&advanced.tmux_output);
        }
        let ended = advanced
            .events
            .contains(&TerminalEvent::TmuxEnded)
            .then(|| lock(&tmux).take())
            .flatten();
        if let Some(session) = ended {
            session.ended();
        }
        reporter.report(advanced.events, &advanced.title, advanced.syncing);
    }
}

/// What to do once a pane's process is gone.
fn exit_handler(tmux: Arc<Mutex<Option<Tmux>>>, on_event: EventSink) -> impl FnOnce() + Send {
    move || {
        if let Some(session) = lock(&tmux).take() {
            session.ended();
        }
        on_event(PaneEvent::Exited);
    }
}

/// Turns what the terminal reports into [`PaneEvent`]s, keeping what it
/// needs between reads.
pub(crate) struct Reporter {
    on_event: EventSink,
    sync_started: Option<Instant>,
    /// The command the shell is running, and since when.
    running: Option<(Instant, Option<String>)>,
}

impl Reporter {
    pub(crate) fn new(on_event: EventSink) -> Self {
        Self {
            on_event,
            sync_started: None,
            running: None,
        }
    }

    /// Reports `events`, then the change, unless the program is in the
    /// middle of a synchronized frame. tmux's events are the caller's.
    pub(crate) fn report(&mut self, events: Vec<TerminalEvent>, title: &str, syncing: bool) {
        for event in events {
            let event = match event {
                TerminalEvent::Notification { title, body } => {
                    PaneEvent::Notification { title, body }
                }
                TerminalEvent::CommandStarted { command } => {
                    self.running = Some((Instant::now(), command));
                    continue;
                }
                TerminalEvent::CommandFinished { status } => {
                    let Some((started, command)) = self.running.take() else {
                        continue;
                    };
                    PaneEvent::CommandFinished {
                        command,
                        status,
                        duration: started.elapsed(),
                    }
                }
                TerminalEvent::TitleChanged => PaneEvent::TitleChanged(title.to_owned()),
                TerminalEvent::ClipboardStore(text) => PaneEvent::ClipboardStore(text),
                TerminalEvent::Bell => PaneEvent::Bell,
                TerminalEvent::Triggered(found) => PaneEvent::Triggered(found),
                TerminalEvent::PaletteChanged => PaneEvent::Changed,
                // Read when needed, with `Pane::working_directory`.
                TerminalEvent::WorkingDirectoryChanged
                | TerminalEvent::TmuxStarted
                | TerminalEvent::TmuxEnded => continue,
            };
            (self.on_event)(event);
        }
        // While the program draws a synchronized frame, wait for its end
        // before redrawing, unless it takes too long.
        if syncing {
            let started = *self.sync_started.get_or_insert_with(Instant::now);
            if started.elapsed() < SYNC_OUTPUT_TIMEOUT {
                return;
            }
        }
        self.sync_started = None;
        (self.on_event)(PaneEvent::Changed);
    }
}

/// What a read did to the terminal, taken under its lock.
pub(crate) struct Advanced {
    pub responses: Vec<u8>,
    pub events: Vec<TerminalEvent>,
    pub syncing: bool,
    pub title: String,
    pub tmux_output: Vec<u8>,
}

/// Records and feeds `bytes` to `terminal`, and takes what came of it.
pub(crate) fn advance(
    terminal: &Mutex<Terminal>,
    recorder: &Mutex<Recorder>,
    bytes: &[u8],
) -> Advanced {
    let mut terminal = lock(terminal);
    lock(recorder).record(&terminal, bytes);
    terminal.advance(bytes);
    Advanced {
        responses: terminal.take_responses(),
        events: terminal.take_events(),
        syncing: terminal.modes().contains(Modes::SYNC_OUTPUT),
        title: terminal.title().to_owned(),
        tmux_output: terminal.take_tmux_output(),
    }
}

impl Pane {
    /// Starts what `options` describes in a pane of `size`.
    ///
    /// `on_event` runs on the reader thread: keep it short, e.g. send the
    /// event over a channel.
    pub fn spawn<F>(options: &SpawnOptions, size: PtySize, on_event: F) -> Result<Self>
    where
        F: Fn(PaneEvent) + Send + Sync + 'static,
    {
        let terminal = Arc::new(Mutex::new(Terminal::new(
            size.cols.into(),
            size.rows.into(),
        )));
        let recorder = Arc::new(Mutex::new(Recorder::new(DEFAULT_REPLAY_MEMORY)));
        let mut pty = Pty::spawn(options, size)?;
        let writer = pty.writer();
        let tmux: Arc<Mutex<Option<Tmux>>> = Arc::default();

        let on_event: EventSink = Arc::new(on_event);
        pty.start_reading(output_handler(
            terminal.clone(),
            recorder.clone(),
            writer.clone(),
            tmux.clone(),
            on_event.clone(),
        ))?;
        pty.on_exit(exit_handler(tmux.clone(), on_event))?;

        Ok(Self {
            terminal,
            recorder,
            backend: Backend::Pty { pty, writer, tmux },
        })
    }

    /// Starts what `options` describes on the session server, so that it
    /// keeps running when this app quits. Dropping the pane ends it, unless
    /// the client [left](MuxClient::leave) first.
    pub fn spawn_remote<F>(
        client: &MuxClient,
        options: &SpawnOptions,
        size: PtySize,
        on_event: F,
    ) -> Result<Self>
    where
        F: Fn(PaneEvent) + Send + Sync + 'static,
    {
        let terminal = Terminal::new(size.cols.into(), size.rows.into());
        let parts = RemoteParts::new(client, terminal, Arc::new(on_event));
        let id = client.spawn(options, size, parts.sink())?;
        let _ = parts.id.set(id);
        Ok(parts.into_pane(client, options.working_directory.clone()))
    }

    /// Shows pane `id` of the session server, which a window left running:
    /// its screen as it is, then what follows.
    pub fn attach<F>(client: &MuxClient, id: u64, on_event: F) -> Result<Self>
    where
        F: Fn(PaneEvent) + Send + Sync + 'static,
    {
        // The screen is rebuilt before any output is fed to it: the sink
        // waits for it.
        let rebuilt: Arc<OnceLock<()>> = Arc::default();
        let parts = RemoteParts::new(client, Terminal::new(1, 1), Arc::new(on_event));
        let _ = parts.id.set(id);
        let snapshot = client.attach(id, parts.sink_after(rebuilt.clone()))?;
        {
            let mut terminal = lock(&parts.terminal);
            let mut fresh = Terminal::new(snapshot.cols.into(), snapshot.rows.into());
            fresh.advance(&snapshot.dump);
            // Whatever the dump made the screen ask or report is old news.
            fresh.take_responses();
            fresh.take_events();
            fresh.take_tmux_output();
            *terminal = fresh;
        }
        let _ = rebuilt.set(());
        Ok(parts.into_pane(client, None))
    }

    /// Shows pane `pane` of the tmux session `tmux`, `cols` by `rows` as
    /// tmux lays it out. Its output arrives through the pane that runs
    /// tmux; `on_event` is called on that pane's reader thread.
    pub fn tmux<F>(tmux: &Tmux, pane: u32, cols: u16, rows: u16, on_event: F) -> Self
    where
        F: Fn(PaneEvent) + Send + Sync + 'static,
    {
        let terminal = Arc::new(Mutex::new(Terminal::new(cols.into(), rows.into())));
        let recorder = Arc::new(Mutex::new(Recorder::new(DEFAULT_REPLAY_MEMORY)));
        tmux.attach(
            pane,
            terminal.clone(),
            recorder.clone(),
            Reporter::new(Arc::new(on_event)),
        );
        Self {
            terminal,
            recorder,
            backend: Backend::Tmux {
                tmux: tmux.clone(),
                pane,
            },
        }
    }

    /// The tmux session and pane this shows, if it is a tmux pane.
    pub fn tmux_pane(&self) -> Option<(&Tmux, u32)> {
        match &self.backend {
            Backend::Tmux { tmux, pane } => Some((tmux, *pane)),
            Backend::Pty { .. } | Backend::Remote { .. } => None,
        }
    }

    /// The session server's id for this pane, if it runs there.
    pub fn remote_id(&self) -> Option<u64> {
        match &self.backend {
            Backend::Remote { id, .. } => id.get().copied(),
            Backend::Pty { .. } | Backend::Tmux { .. } => None,
        }
    }

    /// The tmux session running in control mode in this pane, if any.
    pub fn tmux_session(&self) -> Option<Tmux> {
        match &self.backend {
            Backend::Pty { tmux, .. } | Backend::Remote { tmux, .. } => lock(tmux).clone(),
            Backend::Tmux { .. } => None,
        }
    }

    /// The output recorded so far, frozen, to show the screen as it was at
    /// any moment in it. None if nothing was recorded.
    pub fn replay(&self) -> Option<Replay> {
        lock(&self.recorder).freeze()
    }

    /// How much memory instant replay may use for this pane, in bytes; 0
    /// turns it off.
    pub fn set_replay_memory(&self, bytes: usize) {
        lock(&self.recorder).set_limit(bytes);
    }

    /// Whether the process has exited.
    pub fn has_exited(&self) -> bool {
        match &self.backend {
            Backend::Pty { pty, .. } => pty.exited(),
            Backend::Tmux { tmux, .. } => tmux.has_ended(),
            Backend::Remote { exited, .. } => exited.load(Ordering::Acquire),
        }
    }

    /// Sends input (keys, pasted text) to the process.
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        match &self.backend {
            Backend::Pty { writer, .. } | Backend::Remote { writer, .. } => writer.write(bytes),
            Backend::Tmux { tmux, pane } => tmux.send_keys(*pane, bytes),
        }
    }

    /// Resizes the screen and tells the process. Does nothing if the size is
    /// unchanged. A tmux pane's size is tmux's: this asks tmux for room.
    pub fn resize(&self, size: PtySize) -> Result<()> {
        if let Backend::Tmux { tmux, pane } = &self.backend {
            if size.cell_width > 0 && size.cell_height > 0 {
                let cell = (f32::from(size.cell_width), f32::from(size.cell_height));
                let mut terminal = lock(&self.terminal);
                if terminal.cell_size() != cell {
                    terminal.set_cell_size(cell.0, cell.1);
                }
            }
            tmux.pane_view_resized(*pane, size.cols, size.rows);
            return Ok(());
        }
        {
            let mut terminal = lock(&self.terminal);
            let cell = (f32::from(size.cell_width), f32::from(size.cell_height));
            let same_cell = size.cell_width == 0 || terminal.cell_size() == cell;
            let grid = terminal.grid();
            if (grid.cols(), grid.rows()) == (size.cols.into(), size.rows.into()) && same_cell {
                return Ok(());
            }
            if size.cell_width > 0 && size.cell_height > 0 {
                terminal.set_cell_size(cell.0, cell.1);
            }
            terminal.resize(size.cols.into(), size.rows.into());
            lock(&self.recorder).resized(&terminal);
        }
        match &self.backend {
            Backend::Pty { pty, .. } => pty.resize(size),
            Backend::Remote { client, id, .. } => match id.get() {
                Some(&id) => client.resize(id, size),
                None => Ok(()),
            },
            Backend::Tmux { .. } => Ok(()),
        }
    }

    /// The directory the shell is in: what it last reported (OSC 7), or on
    /// Linux, the process's own. `None` if neither is known.
    pub fn working_directory(&self) -> Option<PathBuf> {
        let reported = self.terminal().working_directory().map(PathBuf::from);
        let (pid, started_in) = match &self.backend {
            Backend::Pty { pty, .. } => (pty.pid(), None),
            Backend::Remote {
                working_directory, ..
            } => (None, working_directory.clone()),
            Backend::Tmux { .. } => (None, None),
        };
        reported
            .filter(|dir| dir.is_dir())
            .or_else(|| process_directory(pid?))
            .or(started_in)
    }

    /// The pane's process on this machine, the shell or what started it:
    /// `None` for a tmux pane, or a session server that does not tell.
    pub fn process_id(&self) -> Option<u32> {
        match &self.backend {
            Backend::Pty { pty, .. } => pty.pid(),
            Backend::Remote { client, id, .. } => client.pid(*id.get()?),
            Backend::Tmux { .. } => None,
        }
    }

    /// Locks the screen, to read it or to scroll the view. Hold the lock
    /// briefly: the reader thread waits for it.
    pub fn terminal(&self) -> MutexGuard<'_, Terminal> {
        lock(&self.terminal)
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        match &self.backend {
            Backend::Tmux { tmux, pane } => tmux.detach(*pane),
            // Closing a pane ends its shell; quitting the app leaves it.
            Backend::Remote { client, id, .. } => {
                if let Some(&id) = id.get() {
                    client.close(id);
                }
            }
            Backend::Pty { .. } => {}
        }
    }
}

/// What a remote pane is made of, before the server has it.
struct RemoteParts {
    terminal: Arc<Mutex<Terminal>>,
    recorder: Arc<Mutex<Recorder>>,
    id: Arc<OnceLock<u64>>,
    writer: PtyWriter,
    tmux: Arc<Mutex<Option<Tmux>>>,
    exited: Arc<AtomicBool>,
    on_event: EventSink,
}

impl RemoteParts {
    fn new(client: &MuxClient, terminal: Terminal, on_event: EventSink) -> Self {
        let id: Arc<OnceLock<u64>> = Arc::default();
        Self {
            terminal: Arc::new(Mutex::new(terminal)),
            recorder: Arc::new(Mutex::new(Recorder::new(DEFAULT_REPLAY_MEMORY))),
            writer: PtyWriter::new(RemoteInput {
                client: client.clone(),
                pane: id.clone(),
            }),
            id,
            tmux: Arc::default(),
            exited: Arc::default(),
            on_event,
        }
    }

    /// What the client calls with the pane's news.
    fn sink(&self) -> crate::client::Sink {
        self.sink_after(Arc::new(OnceLock::from(())))
    }

    /// Like [`sink`](Self::sink), but output waits until `ready` is set.
    fn sink_after(&self, ready: Arc<OnceLock<()>>) -> crate::client::Sink {
        let id = self.id.clone();
        let exited = self.exited.clone();
        let mut output = output_handler(
            self.terminal.clone(),
            self.recorder.clone(),
            self.writer.clone(),
            self.tmux.clone(),
            self.on_event.clone(),
        );
        let mut on_exit = Some(exit_handler(self.tmux.clone(), self.on_event.clone()));
        Box::new(move |event| match event {
            RemoteEvent::Started(pane) => {
                let _ = id.set(pane);
            }
            RemoteEvent::Output(bytes) => {
                ready.wait();
                output(&bytes);
            }
            RemoteEvent::Exited => {
                exited.store(true, Ordering::Release);
                if let Some(on_exit) = on_exit.take() {
                    on_exit();
                }
            }
        })
    }

    fn into_pane(self, client: &MuxClient, working_directory: Option<PathBuf>) -> Pane {
        Pane {
            terminal: self.terminal,
            recorder: self.recorder,
            backend: Backend::Remote {
                client: client.clone(),
                id: self.id,
                writer: self.writer,
                tmux: self.tmux,
                exited: self.exited,
                working_directory,
            },
        }
    }
}

/// Locks `mutex`, ignoring poisoning: a panic elsewhere leaves the terminal
/// state usable, if possibly incomplete.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The working directory of process `pid`, where the system tells.
fn process_directory(pid: u32) -> Option<PathBuf> {
    if cfg!(target_os = "linux") {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
    } else {
        None
    }
}
