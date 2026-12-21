//! A window's connection to the session server (see [`server`](crate::server)).

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use interprocess::local_socket::prelude::*;
use interprocess::local_socket::{Name, Stream};

use crate::pane::lock;
use crate::protocol::{
    Kind, PROTOCOL_VERSION, RemoteLayout, RemotePane, Reply, Request, parse, read_frame,
    write_control, write_frame,
};
use crate::pty::{PtySize, SpawnOptions};

/// How long to wait for a server this window started to listen.
const START_TIMEOUT: Duration = Duration::from_secs(5);
/// How long to wait for the server to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);

/// What a remote pane hears from the server.
pub(crate) enum RemoteEvent {
    /// The pane started, with this id; before any output.
    Started(u64),
    Output(Vec<u8>),
    Exited,
}

pub(crate) type Sink = Box<dyn FnMut(RemoteEvent) + Send>;

/// The panes the server keeps and the layouts windows left there.
#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub panes: Vec<RemotePane>,
    pub layouts: Vec<RemoteLayout>,
}

/// A pane's screen when a window attached: its size and the bytes that
/// rebuild it.
pub(crate) struct Snapshot {
    pub cols: u16,
    pub rows: u16,
    pub dump: Vec<u8>,
}

enum Pending {
    Spawn(SyncSender<Result<u64, String>>, Sink),
    /// Waits for the snapshot that follows the answer.
    Attach(SyncSender<Result<Snapshot, String>>, Sink),
    List(SyncSender<Listing>),
}

/// A connection to the session server, shared by every pane of the app.
/// Cheap to clone.
#[derive(Clone)]
pub struct MuxClient(Arc<Inner>);

struct Inner {
    send: Mutex<Arc<Stream>>,
    next_request: AtomicU64,
    pending: Mutex<HashMap<u64, Pending>>,
    /// Attaches answered, waiting for their snapshot, by pane.
    attaching: Mutex<HashMap<u64, Pending>>,
    panes: Mutex<HashMap<u64, Sink>>,
    /// Each pane's process, as the server told.
    pids: Mutex<HashMap<u64, u32>>,
    connected: AtomicBool,
    /// Set when the app quits, so the panes it drops stay alive.
    leaving: AtomicBool,
}

impl MuxClient {
    /// Connects to the server at `name`, starting it with `server` (a
    /// command and its arguments) if none answers.
    pub fn connect_or_start(name: Name<'static>, server: &[&Path]) -> Result<Self> {
        let stream = match Stream::connect(name.borrow()) {
            Ok(stream) => stream,
            Err(_) => {
                start_server(server)?;
                let deadline = Instant::now() + START_TIMEOUT;
                loop {
                    match Stream::connect(name.borrow()) {
                        Ok(stream) => break stream,
                        Err(error) if Instant::now() >= deadline => {
                            return Err(error).context("the session server did not start");
                        }
                        Err(_) => thread::sleep(Duration::from_millis(50)),
                    }
                }
            }
        };
        Self::handshake(stream)
    }

    /// Connects to a server that is already running at `name`.
    pub fn connect(name: Name<'static>) -> Result<Self> {
        let stream = Stream::connect(name).context("no session server")?;
        Self::handshake(stream)
    }

    fn handshake(stream: Stream) -> Result<Self> {
        let stream = Arc::new(stream);
        let mut recv = &*stream;
        write_control(
            &mut &*stream,
            &Request::Hello {
                version: PROTOCOL_VERSION,
            },
        )?;
        let Some((Kind::Control, _, body)) = read_frame(&mut recv)? else {
            bail!("the session server did not answer");
        };
        let Reply::Hello { version } = parse(&body)? else {
            bail!("the session server answered out of turn");
        };
        if version != PROTOCOL_VERSION {
            bail!(
                "the session server speaks version {version} of the protocol, this hideTerm \
                 {PROTOCOL_VERSION}; quit every hideTerm window so it can restart"
            );
        }
        let inner = Arc::new(Inner {
            send: Mutex::new(stream.clone()),
            next_request: AtomicU64::new(1),
            pending: Mutex::default(),
            pids: Mutex::default(),
            attaching: Mutex::default(),
            panes: Mutex::default(),
            connected: AtomicBool::new(true),
            leaving: AtomicBool::new(false),
        });
        {
            let inner = inner.clone();
            thread::Builder::new()
                .name("mux-client".into())
                .spawn(move || {
                    if let Err(error) = inner.read(&mut &*stream) {
                        log::warn!("lost the session server: {error}");
                    }
                    inner.disconnected();
                })?;
        }
        Ok(Self(inner))
    }

    /// Whether the connection is still up.
    pub fn is_connected(&self) -> bool {
        self.0.connected.load(Ordering::Acquire)
    }

    /// The panes alive on the server and the layouts windows left.
    pub fn list(&self) -> Result<Listing> {
        let (tx, rx) = sync_channel(1);
        let request = self.0.request(Pending::List(tx));
        self.0.control(&Request::List { request })?;
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| anyhow!("the session server did not answer"))
    }

    pub(crate) fn spawn(&self, options: &SpawnOptions, size: PtySize, sink: Sink) -> Result<u64> {
        let (tx, rx) = sync_channel(1);
        let request = self.0.request(Pending::Spawn(tx, sink));
        self.0.control(&Request::Spawn {
            request,
            options: options.clone(),
            size,
        })?;
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| anyhow!("the session server did not answer"))?
            .map_err(|error| anyhow!(error))
    }

    pub(crate) fn attach(&self, pane: u64, sink: Sink) -> Result<Snapshot> {
        let (tx, rx) = sync_channel(1);
        let request = self.0.request(Pending::Attach(tx, sink));
        self.0.control(&Request::Attach { request, pane })?;
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| anyhow!("the session server did not answer"))?
            .map_err(|error| anyhow!(error))
    }

    /// The process of pane `pane`, if the server told it.
    pub(crate) fn pid(&self, pane: u64) -> Option<u32> {
        lock(&self.0.pids).get(&pane).copied()
    }

    /// Ends pane `pane`, which this app closed; nothing once the app
    /// [left](Self::leave).
    pub(crate) fn close(&self, pane: u64) {
        if self.0.leaving.load(Ordering::Acquire) {
            return;
        }
        lock(&self.0.panes).remove(&pane);
        let _ = self.0.control(&Request::Kill { pane });
    }

    /// Leaves every pane running on the server: from now on, dropping a
    /// pane does not end it. For quitting the app, and restarting it.
    pub fn leave(&self) {
        self.0.leaving.store(true, Ordering::Release);
    }

    pub(crate) fn resize(&self, pane: u64, size: PtySize) -> Result<()> {
        Ok(self.0.control(&Request::Resize { pane, size })?)
    }

    pub(crate) fn input(&self, pane: u64, bytes: &[u8]) -> io::Result<()> {
        write_frame(&mut &**lock(&self.0.send), Kind::Data, pane, bytes)
    }

    /// Keeps `layout` as window `window`'s, for the next start.
    pub fn set_layout(&self, window: &str, layout: String) {
        let _ = self.0.control(&Request::SetLayout {
            window: window.to_owned(),
            layout,
        });
    }

    pub fn remove_layout(&self, window: &str) {
        let _ = self.0.control(&Request::RemoveLayout {
            window: window.to_owned(),
        });
    }
}

impl Inner {
    fn request(&self, pending: Pending) -> u64 {
        let id = self.next_request.fetch_add(1, Ordering::Relaxed);
        lock(&self.pending).insert(id, pending);
        id
    }

    fn control(&self, request: &Request) -> io::Result<()> {
        write_control(&mut &**lock(&self.send), request)
    }

    fn read(&self, recv: &mut impl Read) -> io::Result<()> {
        while let Some((kind, pane, body)) = read_frame(recv)? {
            match kind {
                Kind::Data => {
                    if let Some(sink) = lock(&self.panes).get_mut(&pane) {
                        sink(RemoteEvent::Output(body));
                    }
                }
                Kind::Snapshot => {
                    let Some(Pending::Attach(reply, sink)) = lock(&self.attaching).remove(&pane)
                    else {
                        continue;
                    };
                    if body.len() < 4 {
                        let _ = reply.send(Err("a bad snapshot".into()));
                        continue;
                    }
                    lock(&self.panes).insert(pane, sink);
                    let _ = reply.send(Ok(Snapshot {
                        cols: u16::from_le_bytes([body[0], body[1]]),
                        rows: u16::from_le_bytes([body[2], body[3]]),
                        dump: body[4..].to_vec(),
                    }));
                }
                Kind::Control => self.reply(parse(&body)?),
            }
        }
        Ok(())
    }

    fn reply(&self, reply: Reply) {
        match reply {
            Reply::Hello { .. } => {}
            Reply::Spawned {
                request,
                result,
                pid,
            } => {
                if let Some(Pending::Spawn(reply, mut sink)) = lock(&self.pending).remove(&request)
                {
                    if let Ok(pane) = result {
                        if let Some(pid) = pid {
                            lock(&self.pids).insert(pane, pid);
                        }
                        sink(RemoteEvent::Started(pane));
                        lock(&self.panes).insert(pane, sink);
                    }
                    let _ = reply.send(result);
                }
            }
            Reply::Attached {
                request,
                result,
                pid,
            } => {
                let Some(pending) = lock(&self.pending).remove(&request) else {
                    return;
                };
                match (result, pending) {
                    (Ok(pane), pending) => {
                        if let Some(pid) = pid {
                            lock(&self.pids).insert(pane, pid);
                        }
                        lock(&self.attaching).insert(pane, pending);
                    }
                    (Err(error), Pending::Attach(reply, _)) => {
                        let _ = reply.send(Err(error));
                    }
                    (Err(_), _) => {}
                }
            }
            Reply::Exited { pane } => {
                lock(&self.pids).remove(&pane);
                if let Some(mut sink) = lock(&self.panes).remove(&pane) {
                    sink(RemoteEvent::Exited);
                }
            }
            Reply::Listed {
                request,
                panes,
                layouts,
            } => {
                if let Some(Pending::List(reply)) = lock(&self.pending).remove(&request) {
                    let _ = reply.send(Listing { panes, layouts });
                }
            }
        }
    }

    /// The server is gone, and every shell with it.
    fn disconnected(&self) {
        self.connected.store(false, Ordering::Release);
        let sinks: Vec<Sink> = lock(&self.panes).drain().map(|(_, sink)| sink).collect();
        for mut sink in sinks {
            sink(RemoteEvent::Exited);
        }
        lock(&self.pending).clear();
        lock(&self.attaching).clear();
    }
}

/// Starts the server in the background, in its own process group, so that
/// it outlives this process and is not stopped with it.
fn start_server(command: &[&Path]) -> Result<()> {
    let (program, args) = command
        .split_first()
        .context("no command to start the session server")?;
    let mut command = std::process::Command::new(program);
    command
        .args(args.iter().copied())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .context("failed to start the session server")?;
    // Reap it when it ends, if this process is still around then.
    thread::Builder::new()
        .name("mux-server-waiter".into())
        .spawn(move || child.wait())?;
    Ok(())
}

/// A writer for a remote pane's input, so the code that answers programs
/// and runs tmux can write to it as to a PTY.
pub(crate) struct RemoteInput {
    pub client: MuxClient,
    /// Set once the server says which pane it started.
    pub pane: Arc<std::sync::OnceLock<u64>>,
}

impl Write for RemoteInput {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(&pane) = self.pane.get() else {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "the pane is not started",
            ));
        };
        self.client.input(pane, buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
