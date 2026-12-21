//! What a window and the session server say to each other over their local
//! socket.
//!
//! Every message is a frame: its length (`u32`, little-endian, not counting
//! itself), a kind (`u8`), a pane id (`u64`) and a body. Control messages
//! are JSON; a pane's input and output are its raw bytes, so the busiest path
//! costs nothing to encode.

use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};

use crate::pty::{PtySize, SpawnOptions};

/// Bumped when a change would confuse the other side. A window refuses a
/// server that speaks another version, as that server holds shells it must
/// not lose.
pub const PROTOCOL_VERSION: u32 = 1;

/// Frames larger than this are refused: a dump of a big scrollback is a few
/// megabytes.
const MAX_FRAME: usize = 256 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A [`Request`] or a [`Reply`], as JSON.
    Control = 0,
    /// Input for a pane (to the server) or its output (to a window).
    Data = 1,
    /// The screen of a pane a window attached to: `cols` and `rows` as two
    /// `u16`, then [`Terminal::dump`](hideterm_core::Terminal::dump).
    Snapshot = 2,
}

/// From a window to the server.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Request {
    Hello {
        version: u32,
    },
    /// Starts a pane; the window that asked is attached to it.
    Spawn {
        request: u64,
        options: SpawnOptions,
        size: PtySize,
    },
    /// Sends the pane's screen, then its output as it comes.
    Attach {
        request: u64,
        pane: u64,
    },
    /// Stops sending the pane's output; the pane runs on.
    Detach {
        pane: u64,
    },
    Resize {
        pane: u64,
        size: PtySize,
    },
    /// Ends the pane's process.
    Kill {
        pane: u64,
    },
    /// The panes alive, and the layouts windows left.
    List {
        request: u64,
    },
    /// Keeps a window's layout, as the window writes it, for the next one
    /// that opens.
    SetLayout {
        window: String,
        layout: String,
    },
    RemoveLayout {
        window: String,
    },
}

/// From the server to a window.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Reply {
    Hello {
        version: u32,
    },
    Spawned {
        request: u64,
        result: Result<u64, String>,
        /// The pane's process, to tell what runs in it. Servers before
        /// 0.1.17 leave it out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pid: Option<u32>,
    },
    /// The pane's screen follows in a [`Kind::Snapshot`] frame, unless this
    /// is an error.
    Attached {
        request: u64,
        result: Result<u64, String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pid: Option<u32>,
    },
    Exited {
        pane: u64,
    },
    Listed {
        request: u64,
        panes: Vec<RemotePane>,
        layouts: Vec<RemoteLayout>,
    },
}

/// A window's layout as the server keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteLayout {
    /// The window's own key.
    pub window: String,
    pub layout: String,
    /// The window that saved it is still connected: it shows it already.
    pub in_use: bool,
}

/// A pane the server keeps.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePane {
    pub id: u64,
    pub title: String,
    pub working_directory: Option<String>,
}

pub(crate) fn write_frame(
    writer: &mut impl Write,
    kind: Kind,
    pane: u64,
    body: &[u8],
) -> io::Result<()> {
    let len = u32::try_from(1 + 8 + body.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    let mut header = [0u8; 13];
    header[..4].copy_from_slice(&len.to_le_bytes());
    header[4] = kind as u8;
    header[5..].copy_from_slice(&pane.to_le_bytes());
    // One write, so frames from different threads never interleave when
    // the writer is shared behind a lock.
    let mut frame = Vec::with_capacity(header.len() + body.len());
    frame.extend_from_slice(&header);
    frame.extend_from_slice(body);
    writer.write_all(&frame)?;
    writer.flush()
}

pub(crate) fn write_control(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message).map_err(io::Error::other)?;
    write_frame(writer, Kind::Control, 0, &body)
}

/// The next frame, or `None` at the end of the stream.
pub(crate) fn read_frame(reader: &mut impl Read) -> io::Result<Option<(Kind, u64, Vec<u8>)>> {
    let mut len = [0u8; 4];
    match reader.read_exact(&mut len) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error),
    }
    let len = u32::from_le_bytes(len) as usize;
    if !(9..=MAX_FRAME).contains(&len) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "bad frame length",
        ));
    }
    let mut frame = vec![0u8; len];
    reader.read_exact(&mut frame)?;
    let kind = match frame[0] {
        0 => Kind::Control,
        1 => Kind::Data,
        2 => Kind::Snapshot,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown frame kind",
            ));
        }
    };
    let pane = u64::from_le_bytes(frame[1..9].try_into().expect("8 bytes"));
    frame.drain(..9);
    Ok(Some((kind, pane, frame)))
}

pub(crate) fn parse<T: for<'de> Deserialize<'de>>(body: &[u8]) -> io::Result<T> {
    serde_json::from_slice(body).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, Kind::Data, 7, b"hello").unwrap();
        write_control(&mut buf, &Request::Kill { pane: 3 }).unwrap();
        let mut reader = buf.as_slice();
        let (kind, pane, body) = read_frame(&mut reader).unwrap().unwrap();
        assert_eq!(
            (kind, pane, body.as_slice()),
            (Kind::Data, 7, &b"hello"[..])
        );
        let (kind, _, body) = read_frame(&mut reader).unwrap().unwrap();
        assert_eq!(kind, Kind::Control);
        assert!(matches!(
            parse::<Request>(&body).unwrap(),
            Request::Kill { pane: 3 }
        ));
        assert!(read_frame(&mut reader).unwrap().is_none());
    }
}
