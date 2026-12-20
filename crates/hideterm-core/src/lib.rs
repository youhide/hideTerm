//! Terminal state for hideTerm.
//!
//! This crate turns the bytes a program writes to its terminal into a grid of
//! styled cells. It does no I/O and knows nothing about windows or GPUs: feed
//! it bytes with [`Terminal::advance`] and read the result back from
//! [`Terminal::visible_row`]. That keeps it fast to test and free to move
//! between front ends.

mod cell;
mod grid;
mod links;
mod modes;
mod mouse;
mod palette;
mod search;
mod selection;
mod state;
mod terminal;

pub use cell::{Cell, Color, Flags, Style, Width};
pub use grid::{CommandState, Grid, Mark, Row};
pub use links::Link;
pub use modes::{CursorShape, Modes, MouseEncoding, MouseMode};
pub use mouse::{MouseAction, MouseButton, MouseReport};
pub use palette::{Palette, Rgb};
pub use search::{MAX_MATCHES, SearchMatch};
pub use selection::{Point, Selection, SelectionKind, SelectionRange, Side};
pub use state::DEFAULT_SCROLLBACK;
pub use terminal::{Cursor, Terminal, TerminalEvent};
