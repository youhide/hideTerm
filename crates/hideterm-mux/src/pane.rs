use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::Result;
use hideterm_core::{Modes, Terminal, TerminalEvent, Triggered};

use crate::pty::{Pty, PtySize, PtyWriter, SpawnOptions};
use crate::replay::{Recorder, Replay};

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
    /// The process exited; the pane will not change any more.
    Exited,
}

/// The memory instant replay may use until the UI says otherwise.
pub const DEFAULT_REPLAY_MEMORY: usize = 8 << 20;

/// How long a program may hold off redraws with synchronized output before
/// the screen is shown anyway, so a program that forgets to end its frame
/// cannot freeze the display.
const SYNC_OUTPUT_TIMEOUT: Duration = Duration::from_millis(150);

/// A terminal session: a process in a PTY and the screen it draws.
///
/// A reader thread feeds the process output into the [`Terminal`], answers the
/// queries it contains, and reports [`PaneEvent`]s. The UI sends input with
/// [`Pane::write`] and reads the screen with [`Pane::terminal`].
pub struct Pane {
    terminal: Arc<Mutex<Terminal>>,
    /// What the program wrote, for instant replay. Locked after `terminal`
    /// when both are.
    recorder: Arc<Mutex<Recorder>>,
    pty: Pty,
    writer: PtyWriter,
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

        let on_event = Arc::new(on_event);
        pty.start_reading({
            let terminal = terminal.clone();
            let recorder = recorder.clone();
            let writer = writer.clone();
            let on_event = on_event.clone();
            let mut sync_started: Option<Instant> = None;
            // The command the shell is running, and since when.
            let mut running: Option<(Instant, Option<String>)> = None;
            move |bytes| {
                let (responses, events, syncing, title) = {
                    let mut terminal = lock(&terminal);
                    lock(&recorder).record(&terminal, bytes);
                    terminal.advance(bytes);
                    (
                        terminal.take_responses(),
                        terminal.take_events(),
                        terminal.modes().contains(Modes::SYNC_OUTPUT),
                        terminal.title().to_owned(),
                    )
                };
                if !responses.is_empty() {
                    let _ = writer.write(&responses);
                }
                for event in events {
                    on_event(match event {
                        TerminalEvent::Notification { title, body } => {
                            PaneEvent::Notification { title, body }
                        }
                        TerminalEvent::CommandStarted { command } => {
                            running = Some((Instant::now(), command));
                            continue;
                        }
                        TerminalEvent::CommandFinished { status } => {
                            let Some((started, command)) = running.take() else {
                                continue;
                            };
                            PaneEvent::CommandFinished {
                                command,
                                status,
                                duration: started.elapsed(),
                            }
                        }
                        TerminalEvent::TitleChanged => PaneEvent::TitleChanged(title.clone()),
                        TerminalEvent::ClipboardStore(text) => PaneEvent::ClipboardStore(text),
                        TerminalEvent::Bell => PaneEvent::Bell,
                        TerminalEvent::Triggered(found) => PaneEvent::Triggered(found),
                        TerminalEvent::PaletteChanged => PaneEvent::Changed,
                        // Read when needed, with `Pane::working_directory`.
                        TerminalEvent::WorkingDirectoryChanged => continue,
                    });
                }
                // While the program draws a synchronized frame, wait for its
                // end before redrawing, unless it takes too long.
                if syncing {
                    let started = *sync_started.get_or_insert_with(Instant::now);
                    if started.elapsed() < SYNC_OUTPUT_TIMEOUT {
                        return;
                    }
                }
                sync_started = None;
                on_event(PaneEvent::Changed);
            }
        })?;
        pty.on_exit(move || on_event(PaneEvent::Exited))?;

        Ok(Self {
            terminal,
            recorder,
            pty,
            writer,
        })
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
        self.pty.exited()
    }

    /// Sends input (keys, pasted text) to the process.
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        self.writer.write(bytes)
    }

    /// Resizes the screen and tells the process. Does nothing if the size is
    /// unchanged.
    pub fn resize(&self, size: PtySize) -> Result<()> {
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
        self.pty.resize(size)
    }

    /// The directory the shell is in: what it last reported (OSC 7), or on
    /// Linux, the process's own. `None` if neither is known.
    pub fn working_directory(&self) -> Option<PathBuf> {
        let reported = self.terminal().working_directory().map(PathBuf::from);
        reported
            .filter(|dir| dir.is_dir())
            .or_else(|| process_directory(self.pty.pid()?))
    }

    /// Locks the screen, to read it or to scroll the view. Hold the lock
    /// briefly: the reader thread waits for it.
    pub fn terminal(&self) -> MutexGuard<'_, Terminal> {
        lock(&self.terminal)
    }
}

/// Locks `mutex`, ignoring poisoning: a panic elsewhere leaves the terminal
/// state usable, if possibly incomplete.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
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
