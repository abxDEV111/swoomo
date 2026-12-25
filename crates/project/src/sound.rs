//! A1, A2. How a video sounds. Which sounds are muted is in `Rows`, and how loud
//! a single segment is in `Clip`.

use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// 1.0 is as loud as it was recorded.
    pub microphone: f32,
    pub system: f32,
    /// A2. What happens to the microphone.
    pub voice: Voice,
    /// A1. It is known whether anybody speaks. If nobody does, the microphone
    /// gets muted, but only this once: who wants to hear it can switch it on.
    pub heard: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    /// As it was recorded.
    Off,
    /// Without noise, and everything about equally loud.
    Clean,
    /// Also warmer and denser.
    Podcast,
    /// Louder and clearer, for phones and noisy places.
    Loud,
}

/// How loud a track or a segment can be.
pub const VOLUMES: RangeInclusive<f32> = 0.0..=2.0;

impl Default for Sound {
    fn default() -> Self {
        Self { microphone: 1.0, system: 1.0, voice: Voice::Clean, heard: false }
    }
}

impl Sound {
    /// As it was recorded.
    pub fn plain() -> Self {
        Self { voice: Voice::Off, heard: true, ..Self::default() }
    }

    pub(crate) fn repair(&mut self) {
        self.microphone = volume(self.microphone);
        self.system = volume(self.system);
    }
}

pub(crate) fn volume(v: f32) -> f32 {
    if v.is_finite() { v.clamp(*VOLUMES.start(), *VOLUMES.end()) } else { 1.0 }
}
