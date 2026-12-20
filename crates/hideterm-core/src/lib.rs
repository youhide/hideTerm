//! Terminal state for hideTerm.
//!
//! This crate turns the bytes a program writes to its terminal into a grid of
//! cells. It does no I/O and knows nothing about windows or GPUs: feed it bytes
//! with [`Terminal::advance`] and read the result back from [`Terminal::grid`].
//! That keeps it fast to test and free to move between front ends.

mod grid;
mod terminal;

pub use grid::{Cell, Grid};
pub use terminal::{Cursor, Terminal};
