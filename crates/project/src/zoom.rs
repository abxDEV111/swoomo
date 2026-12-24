use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// Z2, Z3, Z4. A zoom on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoomPart {
    /// In recording time, so that cuts do not move it to another moment.
    pub start: i64,
    pub end: i64,
    /// 2.0 shows half of the width and half of the height, if the video has the
    /// shape of the recording. Otherwise see `enlarges`.
    pub level: f32,
    /// Where the camera looks: parts of the recorded picture, from 0.0 to 1.0.
    /// They count before any crop, so another crop or frame does not move it.
    pub x: f32,
    pub y: f32,
    /// Z2. It keeps looking there. Otherwise it follows the pointer.
    pub stay: bool,
    /// Z4. The picture jumps there and back.
    pub at_once: bool,
    /// Someone has set both ends. Otherwise they belong to the clicks it was
    /// made for, and cuts leave it its usual time to get there and to stay.
    pub exact: bool,
    /// Z1. Made from the clicks, and never changed by hand. `Edit::auto_zoom`
    /// switches all of these off and on.
    pub auto: bool,
}

impl Default for ZoomPart {
    fn default() -> Self {
        Self { start: 0, end: Self::LENGTH, level: 2.0, x: 0.5, y: 0.5, stay: false, at_once: false, exact: true, auto: false }
    }
}

impl ZoomPart {
    pub const LEVELS: RangeInclusive<f32> = 1.1..=5.0;
    /// The shortest one.
    pub const LEAST: i64 = 100_000_000;
    /// A new one.
    pub const LENGTH: i64 = 2_000_000_000;

    /// L3. How many times larger a zoom of this level makes the picture. `closer`
    /// is 1.0, or less if the video only shows a part of the recording. Then
    /// everything is large already, and the same zoom has less to do.
    pub fn enlarges(level: f32, closer: f32) -> f32 {
        1.0 + (level - 1.0) * closer
    }

    /// The other way round.
    pub fn level_for(times: f32, closer: f32) -> f32 {
        1.0 + (times - 1.0) / closer
    }

    /// False when nothing useful is left of it.
    pub(crate) fn repair(&mut self) -> bool {
        self.level = if self.level.is_finite() { self.level.clamp(*Self::LEVELS.start(), *Self::LEVELS.end()) } else { 2.0 };
        for v in [&mut self.x, &mut self.y] {
            *v = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.5 };
        }
        self.start >= 0 && self.start < self.end
    }
}
