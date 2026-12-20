use std::ffi::OsString;
use std::io::{Read, Write};
use std::thread;

use anyhow::{Context, Result};
use portable_pty::{Child, CommandBuilder, MasterPty, native_pty_system};

/// The size of a terminal in character cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
}

impl From<PtySize> for portable_pty::PtySize {
    fn from(size: PtySize) -> Self {
        Self {
            cols: size.cols,
            rows: size.rows,
            // TODO(M1): pass the cell size in pixels, for programs that draw images.
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

/// A child process running in a pseudo-terminal.
///
/// Its output is read on a dedicated thread and handed to the `on_output`
/// callback given to [`Pty::spawn`]. Dropping the `Pty` kills the process.
pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    child: Box<dyn Child + Send + Sync>,
}

impl Pty {
    /// Starts `argv` in a new PTY, or the user's default shell if `argv` is
    /// `None`.
    ///
    /// `on_output` runs on the reader thread for every chunk the process
    /// writes, until the process exits or the PTY is closed.
    pub fn spawn<F>(argv: Option<&[&str]>, size: PtySize, mut on_output: F) -> Result<Self>
    where
        F: FnMut(&[u8]) + Send + 'static,
    {
        let pair = native_pty_system()
            .openpty(size.into())
            .context("failed to open a PTY")?;

        let command = match argv {
            Some(argv) => CommandBuilder::from_argv(argv.iter().map(OsString::from).collect()),
            None => CommandBuilder::new_default_prog(),
        };
        let child = pair
            .slave
            .spawn_command(command)
            .context("failed to start the process in the PTY")?;
        // Only the child keeps the slave side open, so reads end when it exits.
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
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

        Ok(Self {
            master: pair.master,
            writer,
            child,
        })
    }

    /// Sends input (keys, pasted text) to the process.
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        self.writer.write_all(bytes)?;
        self.writer.flush()?;
        Ok(())
    }

    /// Tells the process the terminal changed size.
    pub fn resize(&self, size: PtySize) -> Result<()> {
        self.master.resize(size.into())
    }

    /// Whether the process has exited.
    pub fn has_exited(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !self.has_exited() {
            let _ = self.child.kill();
        }
    }
}
