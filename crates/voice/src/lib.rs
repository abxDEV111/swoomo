//! A2. Takes the noise out of a voice, and makes it even, clear and loud enough.
//! Everything happens on this computer, and nothing is sent anywhere.
//!
//! First comes the noise (`clean`), once for each recording, because this takes
//! the longest: about a second for each minute and a half. Its result is kept.
//! What the modes do after that is quick, so they can be changed at any time: a
//! `Listener` hears all of it, `curve` finds out how loud each moment has to be,
//! and a `Shaper` changes the samples while they play.

mod even;
mod filter;
mod loudness;
mod noise;

pub use even::{CLEAN, Heard, LOUD, Listener, PODCAST, Shaper, Sound, TALK, curve, seconds};
pub use filter::Shape;
pub use noise::{Cleaned, clean};

/// All sounds of a recording have this many samples a second.
pub const RATE: u32 = 48_000;
/// 10 ms. Everything here goes in steps of this many samples.
pub const STEP: usize = 480;

/// Of a sound that is the same on both sides, for measuring.
pub fn loudness(samples: &[i16]) -> Option<f64> {
    let mut l = Listener::new(Sound { filters: &[], ..CLEAN });
    l.section();
    l.listen(samples);
    loudness::whole(l.finish().power().iter().copied())
}
