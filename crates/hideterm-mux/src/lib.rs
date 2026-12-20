//! Sessions, tabs and panes for hideTerm, and the PTYs behind them.
//!
//! A [`Pane`] is one terminal session: a process in a [`Pty`] and the screen
//! it draws. The tree of windows, tabs and split panes lands here in
//! milestone M3 (see `docs/ROADMAP.md`). Like `hideterm-core`, this crate must
//! not depend on the GUI.

mod pane;
mod pty;

pub use pane::{Pane, PaneEvent};
pub use pty::{Pty, PtySize, PtyWriter};
