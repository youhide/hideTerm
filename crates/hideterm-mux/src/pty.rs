use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use anyhow::{Context, Result};
use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, native_pty_system};

/// The size of a terminal in character cells, and of a cell in pixels (0
/// when not known), which programs that draw images ask for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl From<PtySize> for portable_pty::PtySize {
    fn from(size: PtySize) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
            pixel_width: size.cols.saturating_mul(size.cell_width),
            pixel_height: size.rows.saturating_mul(size.cell_height),
        }
    }
}

/// What to run in a new PTY, and where.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SpawnOptions {
    /// The program and its arguments; the user's default shell if `None`.
    pub command: Option<Vec<String>>,
    /// The directory to start in; the user's home directory if `None`.
    pub working_directory: Option<PathBuf>,
    /// Variables added to the environment the program inherits.
    pub env: Vec<(String, String)>,
    /// Where the shell integration scripts are (see
    /// [`install_shell_integration`](crate::install_shell_integration)), to
    /// load them into the shell; `None` leaves the shell alone.
    pub shell_integration: Option<PathBuf>,
}

impl SpawnOptions {
    /// Runs `argv` instead of the shell.
    pub fn command<S: AsRef<str>>(argv: &[S]) -> Self {
        Self {
            command: Some(argv.iter().map(|arg| arg.as_ref().to_owned()).collect()),
            ..Self::default()
        }
    }
}

/// A cheap, cloneable handle to write input to a [`Pty`], usable from any thread.
#[derive(Clone)]
pub struct PtyWriter(Arc<Mutex<Box<dyn Write + Send>>>);

impl PtyWriter {
    /// Input that goes to `writer` instead of a local PTY.
    pub(crate) fn new(writer: impl Write + Send + 'static) -> Self {
        Self(Arc::new(Mutex::new(Box::new(writer))))
    }
}

impl PtyWriter {
    /// Sends input (keys, pasted text, answers to queries) to the process.
    pub fn write(&self, bytes: &[u8]) -> Result<()> {
        let mut writer = self.0.lock().unwrap_or_else(|e| e.into_inner());
        writer.write_all(bytes)?;
        writer.flush()?;
        Ok(())
    }
}

/// A child process running in a pseudo-terminal.
///
/// Start one with [`Pty::spawn`], then call [`Pty::start_reading`] and
/// [`Pty::on_exit`] to hear from it on dedicated threads. Dropping the `Pty`
/// kills the process if it is still running.
pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    writer: PtyWriter,
    /// Taken by [`Pty::on_exit`], which waits for it on another thread.
    child: Option<Box<dyn Child + Send + Sync>>,
    killer: Box<dyn ChildKiller + Send + Sync>,
    exited: Arc<AtomicBool>,
    pid: Option<u32>,
}

impl Pty {
    /// Starts what `options` describes in a new PTY of `size`.
    pub fn spawn(options: &SpawnOptions, size: PtySize) -> Result<Self> {
        let pair = native_pty_system()
            .openpty(size.into())
            .context("failed to open a PTY")?;

        let argv = options.command.as_deref().filter(|argv| !argv.is_empty());
        let integrated = options
            .shell_integration
            .as_deref()
            .and_then(|dir| crate::shell::integrate(argv, dir));
        let mut command = match (integrated, argv) {
            (Some(command), _) => command,
            (None, Some(argv)) => {
                CommandBuilder::from_argv(argv.iter().map(OsString::from).collect())
            }
            (None, None) => CommandBuilder::new_default_prog(),
        };
        let cwd = options
            .working_directory
            .as_ref()
            .filter(|dir| dir.is_dir())
            .map(|dir| dir.as_os_str().to_owned())
            .or_else(home_dir);
        if let Some(cwd) = cwd {
            command.cwd(cwd);
        }
        for (name, value) in &options.env {
            command.env(name, value);
        }
        command.env("TERM", "xterm-256color");
        command.env("TERM_PROGRAM", "hideTerm");
        command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));

        let child = pair
            .slave
            .spawn_command(command)
            .context("failed to start the process in the PTY")?;
        // Only the child keeps the slave side open, so reads end when it exits.
        drop(pair.slave);

        let writer = PtyWriter(Arc::new(Mutex::new(pair.master.take_writer()?)));
        let pid = child.process_id();
        Ok(Self {
            pid,
            master: pair.master,
            writer,
            killer: child.clone_killer(),
            child: Some(child),
            exited: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Reads the process output on a new thread, handing every chunk to
    /// `on_output`, until the PTY closes.
    pub fn start_reading<F>(&self, mut on_output: F) -> Result<()>
    where
        F: FnMut(&[u8]) + Send + 'static,
    {
        let mut reader = self.master.try_clone_reader()?;
        thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buf = vec![0; 64 * 1024];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => on_output(&buf[..n]),
                    }
                }
            })
            .context("failed to start the PTY reader thread")?;
        Ok(())
    }

    /// Calls `on_exit` on a new thread once the process exits. The end of the
    /// output is not a reliable sign: ConPTY keeps it open after the process
    /// is gone. Can be called once; later calls do nothing.
    pub fn on_exit<F>(&mut self, on_exit: F) -> Result<()>
    where
        F: FnOnce() + Send + 'static,
    {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        let exited = self.exited.clone();
        thread::Builder::new()
            .name("pty-waiter".into())
            .spawn(move || {
                let _ = child.wait();
                exited.store(true, Ordering::Release);
                on_exit();
            })
            .context("failed to start the PTY waiter thread")?;
        Ok(())
    }

    /// A handle to send input to the process.
    pub fn writer(&self) -> PtyWriter {
        self.writer.clone()
    }

    /// Tells the process the terminal changed size.
    pub fn resize(&self, size: PtySize) -> Result<()> {
        self.master.resize(size.into())
    }

    /// The process's id, if the system gives one.
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// Whether the process has exited, as far as [`Pty::on_exit`] knows.
    pub fn exited(&self) -> bool {
        self.exited.load(Ordering::Acquire)
    }

    /// Whether the process has exited.
    pub fn has_exited(&mut self) -> bool {
        match &mut self.child {
            Some(child) => !matches!(child.try_wait(), Ok(None)),
            None => self.exited.load(Ordering::Acquire),
        }
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !self.has_exited() {
            let _ = self.killer.kill();
        }
    }
}

fn home_dir() -> Option<OsString> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var).filter(|home| !home.is_empty())
}
