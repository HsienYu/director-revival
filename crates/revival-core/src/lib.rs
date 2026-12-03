//! Unpack Macromedia/Adobe Director files and export their media.

pub mod archive;
pub mod bitmap;
pub mod cast;
pub mod compat;
pub mod container;
pub mod controls;
pub mod decompiler;
pub mod disc;
mod error;
pub mod export;
pub mod legacy;
pub mod linked;
pub mod media;
pub mod palette;
pub mod paths;
pub mod pipeline;
pub mod play;
pub mod project;
pub mod riff;
pub mod scratch;
pub mod sound;
pub mod text;
pub mod video;
pub mod viewer;

pub use error::{Error, Result};
