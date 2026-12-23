//! The pointer's shape (C1) and its illustrated look (C3).
//!
//! A recording holds pictures of the real pointer. `Themes` compares them with
//! the cursor themes on this computer to learn their shape, and `draw` makes
//! an original illustration of that shape, sharp at any size.

mod art;
mod built_in;
mod shape;
mod theme;

pub use art::{Drawing, FRAMES, draw};
pub use shape::Shape;
pub use theme::Themes;

use serde::{Deserialize, Serialize};

/// C3. How the pointer is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Bright colours with a white edge, like a sticker.
    #[default]
    Pop,
    /// Cream with a thick outline and a hard shadow, like a comic.
    Comic,
    /// Black arrows and white hands with thin edges.
    // Its name in projects saved before 23 December 2026.
    #[serde(alias = "mac")]
    Classic,
    /// Black with a white edge.
    Dark,
    /// White with a dark edge.
    Light,
    /// The pictures from the recording.
    Recorded,
}

impl Style {
    pub const ALL: [Self; 6] = [Self::Pop, Self::Comic, Self::Classic, Self::Dark, Self::Light, Self::Recorded];
}
