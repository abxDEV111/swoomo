//! A1. How loud a video is. Nothing else happens to what was recorded. Which sounds
//! are muted is in `Rows`, and how loud a single segment is in `Clip`.

use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sound {
    /// 1.0 is as loud as it was recorded.
    pub microphone: f32,
    pub system: f32,
    /// A8. The recorded voice is heard wherever no other one takes its place.
    pub recorded: bool,
}

/// How loud a track or a segment can be.
pub const VOLUMES: RangeInclusive<f32> = 0.0..=2.0;

impl Default for Sound {
    fn default() -> Self {
        Self { microphone: 1.0, system: 1.0, recorded: true }
    }
}

impl Sound {
    pub(crate) fn repair(&mut self) {
        self.microphone = volume(self.microphone);
        self.system = volume(self.system);
    }
}

pub(crate) fn volume(v: f32) -> f32 {
    if v.is_finite() { v.clamp(*VOLUMES.start(), *VOLUMES.end()) } else { 1.0 }
}
