//! Turns clicks and pointer positions into movement: which parts to zoom into
//! (Z1), how the camera gets there (Z6), and a calm path for the pointer (C2).
//!
//! Everything here is plain numbers without files or pictures, so it can be
//! tested without a screen. Times are nanoseconds without pauses. Zooms are
//! found in the recording's time; paths run in that of the finished video.
//! Positions are canvas pixels.

mod camera;
mod pointer;
mod zooms;

pub use camera::{Camera, Reach, Room, Style, View};
pub use pointer::{Manner, Place, Pointer, Smoothing, Stretch, place_at};
pub use zooms::{Click, HOLD, LEAD, Zoom, from_clicks, from_rests};

/// Steps a second for all paths. They are worked out once, so jumping to a
/// moment shows exactly what playing up to it shows.
const STEPS: i64 = 240;

const SECOND: i64 = 1_000_000_000;

/// Steps needed for a video of this length, with one at each end.
fn steps(length: i64) -> usize {
    (length.max(0) * STEPS / SECOND) as usize + 2
}

fn time_of(step: usize) -> i64 {
    step as i64 * SECOND / STEPS
}

/// The two steps around a moment, and how far it is between them.
fn around(t: i64, steps: usize) -> (usize, usize, f32) {
    let exact = t.max(0) as f64 * STEPS as f64 / SECOND as f64;
    let first = (exact as usize).min(steps - 1);
    (first, (first + 1).min(steps - 1), (exact - first as f64).clamp(0.0, 1.0) as f32)
}
