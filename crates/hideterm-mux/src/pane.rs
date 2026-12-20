use std::sync::{Arc, Mutex, MutexGuard};

use anyhow::Result;
use hideterm_core::Terminal;

use crate::pty::{Pty, PtySize, PtyWriter};

/// What a [`Pane`] reports to whoever displays it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneEvent {
    /// The screen changed and should be redrawn.
    Changed,
    /// The process exited; the pane will not change any more.
    Exited,
}

/// A terminal session: a process in a PTY and the screen it draws.
///
/// A reader thread feeds the process output into the [`Terminal`], answers the
/// queries it contains, and reports [`PaneEvent`]s. The UI sends input with
/// [`Pane::write`] and reads the screen with [`Pane::terminal`].
pub struct Pane {
    terminal: Arc<Mutex<Terminal>>,
    pty: Pty,
    writer: PtyWriter,
}

impl Pane {
    /// Starts `argv` (or the default shell, if `None`) in a pane of `size`.
    ///
    /// `on_event` runs on the reader thread: keep it short, e.g. send the
    /// event over a channel.
    pub fn spawn<F>(argv: Option<&[&str]>, size: PtySize, on_event: F) -> Result<Self>
    where
        F: Fn(PaneEvent) + Send + Sync + 'static,
    {
        let terminal = Arc::new(Mutex::new(Terminal::new(
            size.cols.into(),
            size.rows.into(),
        )));
        let mut pty = Pty::spawn(argv, size)?;
        let writer = pty.writer();

        let on_event = Arc::new(on_event);
        pty.start_reading({
            let terminal = terminal.clone();
            let writer = writer.clone();
            let on_event = on_event.clone();
            move |bytes| {
                let responses = {
                    let mut terminal = lock(&terminal);
                    terminal.advance(bytes);
                    terminal.take_responses()
                };
                if !responses.is_empty() {
                    let _ = writer.write(&responses);
                }
                on_event(PaneEvent::Changed);
            }
        })?;
        pty.on_exit(move || on_event(PaneEvent::Exited))?;

        Ok(Self {
            terminal,
            pty,
            writer,
        })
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
            let grid = terminal.grid();
            if (grid.cols(), grid.rows()) == (size.cols.into(), size.rows.into()) {
                return Ok(());
            }
            terminal.resize(size.cols.into(), size.rows.into());
        }
        self.pty.resize(size)
    }

    /// Locks the screen for reading. Hold the lock briefly: the reader thread
    /// waits for it.
    pub fn terminal(&self) -> MutexGuard<'_, Terminal> {
        lock(&self.terminal)
    }
}

/// Locks `mutex`, ignoring poisoning: a panic elsewhere leaves the terminal
/// state usable, if possibly incomplete.
fn lock(mutex: &Mutex<Terminal>) -> MutexGuard<'_, Terminal> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
