//! Sessions, tabs and panes for hideTerm, and the PTYs behind them.
//!
//! Today this crate only holds [`Pty`]: a child process attached to a
//! pseudo-terminal, with a thread that reads its output. The tree of windows,
//! tabs and split panes lands here in milestone M3 (see `docs/ROADMAP.md`).
//! Like `hideterm-core`, it must not depend on the GUI.

mod pty;

pub use pty::{Pty, PtySize};
