//! The session server: a process that runs shells for hideTerm's windows
//! and keeps them alive when hideTerm quits, so the next window to open can
//! show them again where they were.
//!
//! Each shell runs in a PTY here, with a [`Terminal`] that follows its
//! output: when a window attaches, it gets a dump of that terminal, then the
//! output as it comes. Windows talk to it through a [`MuxClient`](crate::MuxClient)
//! over a local socket (see [`protocol`](crate::protocol)).

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hideterm_core::Terminal;
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{ListenerOptions, Name, Stream};

use crate::pane::lock;
use crate::protocol::{
    Kind, PROTOCOL_VERSION, RemoteLayout, RemotePane, Reply, Request, parse, read_frame,
    write_control, write_frame,
};
use crate::pty::{Pty, PtySize, PtyWriter, SpawnOptions};

/// How long the server waits, with no shell and no window, before it ends.
const IDLE_EXIT: Duration = Duration::from_secs(30);

/// Runs the server on `name` until it has had no shell and no window for a
/// while. Returns at once if another server already listens there.
pub fn serve(name: Name<'static>) -> Result<()> {
    run(name, true)
}

/// Like [`serve`], but never ends on its own: for tests, which run it on a
/// thread of their own process.
#[doc(hidden)]
pub fn serve_forever(name: Name<'static>) -> Result<()> {
    run(name, false)
}

fn run(name: Name<'static>, exit_when_idle: bool) -> Result<()> {
    if Stream::connect(name.borrow()).is_ok() {
        log::info!("a session server is already running");
        return Ok(());
    }
    let listener = ListenerOptions::new()
        .name(name)
        .try_overwrite(true)
        .create_sync()
        .context("failed to listen for windows")?;
    let server = Arc::new(Server::default());
    if exit_when_idle {
        let server = server.clone();
        thread::Builder::new()
            .name("idle".into())
            .spawn(move || server.exit_when_idle())?;
    }
    for stream in listener.incoming() {
        let stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                log::warn!("a window could not connect: {error}");
                continue;
            }
        };
        let server = server.clone();
        thread::Builder::new()
            .name("window".into())
            .spawn(move || server.serve_window(stream))?;
    }
    Ok(())
}

#[derive(Default)]
struct Server {
    state: Mutex<State>,
    next_window: AtomicU64,
}

#[derive(Default)]
struct State {
    panes: HashMap<u64, Arc<ServerPane>>,
    /// What each window last said its layout was, by its own key.
    layouts: BTreeMap<String, KeptLayout>,
    next_pane: u64,
    windows: usize,
    /// Since when there has been nothing to do, if there has not.
    idle_since: Option<Instant>,
}

impl State {
    fn update_idle(&mut self) {
        let idle = self.panes.is_empty() && self.windows == 0;
        if !idle {
            self.idle_since = None;
        } else if self.idle_since.is_none() {
            self.idle_since = Some(Instant::now());
        }
    }
}

/// A window's layout, and the connection that saved it while it is open.
struct KeptLayout {
    layout: String,
    owner: Option<u64>,
}

/// A shell the server runs.
struct ServerPane {
    pty: Mutex<Pty>,
    writer: PtyWriter,
    screen: Mutex<Screen>,
}

impl ServerPane {
    fn pid(&self) -> Option<u32> {
        lock(&self.pty).pid()
    }
}

/// A pane's screen and the windows shown it, under one lock so that a
/// window that attaches gets every byte after its dump, and none twice.
struct Screen {
    terminal: Terminal,
    windows: Vec<Arc<Window>>,
}

/// A connected window, as the server writes to it.
struct Window {
    id: u64,
    send: Mutex<Arc<Stream>>,
}

impl Window {
    fn send(&self, kind: Kind, pane: u64, body: &[u8]) -> io::Result<()> {
        write_frame(&mut &**lock(&self.send), kind, pane, body)
    }

    fn reply(&self, reply: &Reply) -> io::Result<()> {
        write_control(&mut &**lock(&self.send), reply)
    }
}

impl Server {
    fn serve_window(self: Arc<Self>, stream: Stream) {
        let stream = Arc::new(stream);
        let window = Arc::new(Window {
            id: self.next_window.fetch_add(1, Ordering::Relaxed),
            send: Mutex::new(stream.clone()),
        });
        {
            let mut state = lock(&self.state);
            state.windows += 1;
            state.update_idle();
        }
        if let Err(error) = self.read_window(&mut &*stream, &window) {
            log::debug!("window {} left: {error}", window.id);
        }
        // Whatever the window did not detach from runs on unseen.
        let mut state = lock(&self.state);
        for pane in state.panes.values() {
            lock(&pane.screen).windows.retain(|w| w.id != window.id);
        }
        for kept in state.layouts.values_mut() {
            if kept.owner == Some(window.id) {
                kept.owner = None;
            }
        }
        state.windows -= 1;
        state.update_idle();
    }

    fn read_window(self: &Arc<Self>, recv: &mut impl Read, window: &Arc<Window>) -> io::Result<()> {
        while let Some((kind, pane, body)) = read_frame(recv)? {
            match kind {
                Kind::Data => {
                    if let Some(pane) = self.pane(pane) {
                        let _ = pane.writer.write(&body);
                    }
                }
                Kind::Snapshot => {}
                Kind::Control => self.handle(parse(&body)?, window)?,
            }
        }
        Ok(())
    }

    fn pane(&self, id: u64) -> Option<Arc<ServerPane>> {
        lock(&self.state).panes.get(&id).cloned()
    }

    fn handle(self: &Arc<Self>, request: Request, window: &Arc<Window>) -> io::Result<()> {
        match request {
            Request::Hello { .. } => window.reply(&Reply::Hello {
                version: PROTOCOL_VERSION,
            }),
            Request::Spawn {
                request,
                options,
                size,
            } => {
                let result = self.spawn(&options, size, window);
                window.reply(&Reply::Spawned {
                    request,
                    result: result
                        .as_ref()
                        .map(|(id, _)| *id)
                        .map_err(|e| format!("{e:#}")),
                    pid: result.as_ref().ok().and_then(|(_, pane)| pane.pid()),
                })?;
                // Output only once the window knows the pane.
                if let Ok((id, pane)) = result {
                    self.start(id, &pane);
                }
                Ok(())
            }
            Request::Attach { request, pane: id } => {
                let Some(pane) = self.pane(id) else {
                    return window.reply(&Reply::Attached {
                        request,
                        result: Err("no such pane".into()),
                        pid: None,
                    });
                };
                let mut screen = lock(&pane.screen);
                window.reply(&Reply::Attached {
                    request,
                    result: Ok(id),
                    pid: pane.pid(),
                })?;
                let terminal = &screen.terminal;
                let mut body = Vec::new();
                body.extend_from_slice(&(terminal.cols() as u16).to_le_bytes());
                body.extend_from_slice(&(terminal.rows() as u16).to_le_bytes());
                body.extend_from_slice(&terminal.dump());
                window.send(Kind::Snapshot, id, &body)?;
                screen.windows.retain(|w| w.id != window.id);
                screen.windows.push(window.clone());
                Ok(())
            }
            Request::Detach { pane } => {
                if let Some(pane) = self.pane(pane) {
                    lock(&pane.screen).windows.retain(|w| w.id != window.id);
                }
                Ok(())
            }
            Request::Resize { pane, size } => {
                if let Some(pane) = self.pane(pane) {
                    let mut screen = lock(&pane.screen);
                    let (cols, rows) = (usize::from(size.cols), usize::from(size.rows));
                    if (screen.terminal.cols(), screen.terminal.rows()) != (cols, rows) {
                        screen.terminal.resize(cols, rows);
                    }
                    if size.cell_width > 0 && size.cell_height > 0 {
                        screen
                            .terminal
                            .set_cell_size(size.cell_width.into(), size.cell_height.into());
                    }
                    let _ = lock(&pane.pty).resize(size);
                }
                Ok(())
            }
            Request::Kill { pane } => {
                // Dropping the PTY ends its process; the waiter reports it.
                let removed = lock(&self.state).panes.remove(&pane);
                drop(removed);
                Ok(())
            }
            Request::List { request } => {
                let (panes, layouts) = {
                    let state = lock(&self.state);
                    let mut panes: Vec<RemotePane> = state
                        .panes
                        .iter()
                        .map(|(id, pane)| {
                            let screen = lock(&pane.screen);
                            RemotePane {
                                id: *id,
                                title: screen.terminal.title().to_owned(),
                                working_directory: screen
                                    .terminal
                                    .working_directory()
                                    .map(str::to_owned),
                            }
                        })
                        .collect();
                    panes.sort_by_key(|pane| pane.id);
                    let layouts = state
                        .layouts
                        .iter()
                        .map(|(key, kept)| RemoteLayout {
                            window: key.clone(),
                            layout: kept.layout.clone(),
                            in_use: kept.owner.is_some(),
                        })
                        .collect();
                    (panes, layouts)
                };
                window.reply(&Reply::Listed {
                    request,
                    panes,
                    layouts,
                })
            }
            Request::SetLayout {
                window: key,
                layout,
            } => {
                lock(&self.state).layouts.insert(
                    key,
                    KeptLayout {
                        layout,
                        owner: Some(window.id),
                    },
                );
                Ok(())
            }
            Request::RemoveLayout { window: key } => {
                lock(&self.state).layouts.remove(&key);
                Ok(())
            }
        }
    }

    fn spawn(
        &self,
        options: &SpawnOptions,
        size: PtySize,
        window: &Arc<Window>,
    ) -> Result<(u64, Arc<ServerPane>)> {
        let pty = Pty::spawn(options, size)?;
        let mut terminal = Terminal::new(size.cols.into(), size.rows.into());
        if size.cell_width > 0 && size.cell_height > 0 {
            terminal.set_cell_size(size.cell_width.into(), size.cell_height.into());
        }
        let pane = Arc::new(ServerPane {
            writer: pty.writer(),
            pty: Mutex::new(pty),
            screen: Mutex::new(Screen {
                terminal,
                windows: vec![window.clone()],
            }),
        });
        let mut state = lock(&self.state);
        let id = state.next_pane;
        state.next_pane += 1;
        state.panes.insert(id, pane.clone());
        state.update_idle();
        Ok((id, pane))
    }

    /// Starts reading pane `id`'s output and waiting for its process.
    fn start(self: &Arc<Self>, id: u64, pane: &Arc<ServerPane>) {
        let reader = {
            let pane = Arc::downgrade(pane);
            move |bytes: &[u8]| {
                let Some(pane) = pane.upgrade() else {
                    return;
                };
                let mut screen = lock(&pane.screen);
                // The window reads the same bytes after this one, and
                // deletes the temporary files they name.
                let shown = !screen.windows.is_empty();
                screen.terminal.keep_temporary_files(shown);
                screen.terminal.advance(bytes);
                let responses = screen.terminal.take_responses();
                let _ = screen.terminal.take_events();
                let _ = screen.terminal.take_tmux_output();
                if screen.windows.is_empty() {
                    // Nobody else will answer the program's questions.
                    if !responses.is_empty() {
                        let _ = pane.writer.write(&responses);
                    }
                    return;
                }
                // A window answers them itself, from its own terminal.
                screen
                    .windows
                    .retain(|window| window.send(Kind::Data, id, bytes).is_ok());
            }
        };
        let mut pty = lock(&pane.pty);
        if let Err(error) = pty.start_reading(reader) {
            log::error!("pane {id}: {error:#}");
        }
        let server = self.clone();
        let screen_of = Arc::downgrade(pane);
        let waited = pty.on_exit(move || {
            let windows = screen_of
                .upgrade()
                .map(|pane| std::mem::take(&mut lock(&pane.screen).windows))
                .unwrap_or_default();
            for window in windows {
                let _ = window.reply(&Reply::Exited { pane: id });
            }
            let mut state = lock(&server.state);
            let removed = state.panes.remove(&id);
            state.update_idle();
            drop(state);
            drop(removed);
        });
        if let Err(error) = waited {
            log::error!("pane {id}: {error:#}");
        }
    }
}

impl Server {
    fn exit_when_idle(&self) {
        loop {
            thread::sleep(Duration::from_secs(5));
            let state = lock(&self.state);
            if state
                .idle_since
                .is_some_and(|since| since.elapsed() >= IDLE_EXIT)
            {
                log::info!("no shells and no windows: the session server ends");
                std::process::exit(0);
            }
        }
    }
}
