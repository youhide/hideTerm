//! Sessions, tabs and panes for hideTerm, and the PTYs behind them.
//!
//! A [`Pane`] is one terminal session: a process in a [`Pty`] and the screen
//! it draws. A [`Layout`] is how a tab's panes split its area. Like
//! `hideterm-core`, this crate must not depend on the GUI.

mod client;
mod handoff;
mod layout;
mod pane;
mod process;
mod protocol;
mod pty;
mod replay;
mod server;
mod shell;
mod socket;
mod tmux;
mod tmux_protocol;

pub use client::{Listing, MuxClient};
pub use handoff::{OpenRequest, hand_over, listen};
pub use layout::{Axis, Direction, Divider, Layout, LayoutTree, PaneId, Rect};
pub use pane::{Pane, PaneEvent};
pub use process::{Child, ListChildren, Processes, Running, SHELLS, host_name};
pub use protocol::{PROTOCOL_VERSION, RemoteLayout, RemotePane};
pub use pty::{Pty, PtySize, PtyWriter, SpawnOptions};
pub use replay::Replay;
pub use server::{serve, serve_forever};
pub use shell::{bash_major_version, install_shell_integration};
pub use socket::{app_socket, session_socket};
pub use tmux::{Tmux, TmuxEvent, TmuxLayout};
pub use tmux_protocol::TmuxLayoutKind;
