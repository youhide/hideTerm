//! Terminal state for hideTerm.
//!
//! This crate turns the bytes a program writes to its terminal into a grid of
//! styled cells. It knows nothing about windows or GPUs, and does no I/O
//! except reading the image files kitty's graphics protocol names: feed
//! it bytes with [`Terminal::advance`] and read the result back from
//! [`Terminal::visible_row`]. That keeps it fast to test and free to move
//! between front ends.

mod cell;
mod dump;
mod grid;
mod image;
mod kitty;
mod links;
mod modes;
mod mouse;
mod palette;
mod quick_select;
mod search;
mod selection;
mod sixel;
mod state;
mod terminal;
mod triggers;

pub use cell::{Cell, Color, Flags, Style, Width};
pub use grid::{CommandInfo, CommandState, Grid, Mark, Row};
pub use image::{Image, ImageSlice};
pub use links::{Link, LinkKind};
pub use modes::{CursorShape, KeyboardFlags, Modes, MouseEncoding, MouseMode};
pub use mouse::{MouseAction, MouseButton, MouseReport};
pub use palette::{Palette, Rgb};
pub use quick_select::{Candidate, CandidateKind};
pub use search::{MAX_MATCHES, SearchMatch};
pub use selection::{Point, Selection, SelectionKind, SelectionRange, Side};
pub use state::{DEFAULT_SCROLLBACK, leaves_this_computer, path_of_file_url};
pub use terminal::{CommandBlock, Cursor, Terminal, TerminalEvent};
pub use triggers::{Trigger, Triggered};
