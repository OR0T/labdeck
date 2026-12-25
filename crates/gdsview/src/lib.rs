//! Reads GDSII stream files and answers what a window on one of their cells shows.
//!
//! The input is taken to be hostile: every count and size has a limit, nothing is
//! allocated from a number the file declares, and no walk over the cells recurses.

pub mod geom;
pub mod lyp;
mod model;
mod read;
pub mod view;
pub mod write;

pub use model::{Cell, CellLayer, Library, Ref, Text};
pub use read::{read, read_bytes, Error, Limits};
