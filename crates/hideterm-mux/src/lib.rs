//! Sessions, tabs and panes for hideTerm, and the PTYs behind them.
//!
//! A [`Pane`] is one terminal session: a process in a [`Pty`] and the screen
//! it draws. A [`Layout`] is how a tab's panes split its area. Like
//! `hideterm-core`, this crate must not depend on the GUI.

mod layout;
mod pane;
mod pty;
mod replay;
mod shell;
mod tmux;
mod tmux_protocol;

pub use layout::{Axis, Direction, Divider, Layout, LayoutTree, PaneId, Rect};
pub use pane::{Pane, PaneEvent};
pub use pty::{Pty, PtySize, PtyWriter, SpawnOptions};
pub use replay::Replay;
pub use shell::{bash_major_version, install_shell_integration};
pub use tmux::{Tmux, TmuxEvent, TmuxLayout};
pub use tmux_protocol::TmuxLayoutKind;
