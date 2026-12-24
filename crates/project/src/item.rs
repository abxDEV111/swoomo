use crate::Color;
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// E9, E10. Something at a place in the picture, for some time: a light on it,
/// or a mask that hides it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// In recording time, so that cuts do not move it to another moment.
    pub start: i64,
    pub end: i64,
    /// Its place: parts of the recorded picture, from 0.0 to 1.0. They count
    /// before any crop, so another crop or frame does not move it.
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: Kind,
    /// Blur and pixels: the size of a block, in a picture of 1080 lines.
    pub blocks: f32,
    /// The colour of a cover.
    pub color: Color,
    // The rest is for a highlight.
    pub form: Form,
    /// How dark the rest gets, from 0.0 to 1.0.
    pub dim: f32,
    /// Both count as pixels in a video of 1080 lines.
    pub corners: f32,
    pub soft: f32,
    /// A bright line around it.
    pub edge: bool,
    pub comes: Comes,
    /// The light goes along with the pointer. Only its size counts then.
    pub follow: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The rest of the picture gets dark.
    Highlight,
    Blur,
    Pixels,
    /// One colour. Nothing at all is left of what was there.
    Cover,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Box,
    Round,
    Circle,
}

/// How a highlight comes in, and goes out again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comes {
    Fade,
    Grow,
    AtOnce,
}

impl Kind {
    /// It keeps something secret.
    pub fn hides(self) -> bool {
        self != Self::Highlight
    }
}

impl Default for Item {
    fn default() -> Self {
        Self {
            start: 0,
            end: Self::LENGTH,
            x: 0.35,
            y: 0.375,
            width: 0.3,
            height: 0.25,
            kind: Kind::Highlight,
            blocks: 24.0,
            color: [20, 22, 28],
            form: Form::Round,
            dim: 0.6,
            corners: 14.0,
            soft: 4.0,
            edge: true,
            comes: Comes::Fade,
            follow: false,
        }
    }
}

impl Item {
    /// Smaller than this, it could not be grabbed.
    pub const SMALLEST: f32 = 0.01;
    /// Letters of the usual size must not survive the smallest blocks.
    pub const BLOCKS: RangeInclusive<f32> = 12.0..=80.0;
    pub const CORNERS: RangeInclusive<f32> = 0.0..=100.0;
    pub const SOFT: RangeInclusive<f32> = 0.0..=100.0;
    /// The shortest one.
    pub const LEAST: i64 = 100_000_000;
    /// A new one.
    pub const LENGTH: i64 = 3_000_000_000;

    /// False when nothing useful is left of it.
    pub(crate) fn repair(&mut self) -> bool {
        let usual = Self::default();
        if ![self.x, self.y, self.width, self.height].iter().all(|v| v.is_finite()) {
            // A mask in a damaged file hides too much rather than too little.
            (self.x, self.y, self.width, self.height) = if self.kind.hides() { (0.0, 0.0, 1.0, 1.0) } else { (usual.x, usual.y, usual.width, usual.height) };
        }
        self.width = self.width.clamp(Self::SMALLEST, 1.0);
        self.height = self.height.clamp(Self::SMALLEST, 1.0);
        self.x = self.x.clamp(0.0, 1.0 - self.width);
        self.y = self.y.clamp(0.0, 1.0 - self.height);
        let within = |v: &mut f32, r: RangeInclusive<f32>, usual: f32| *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { usual };
        within(&mut self.blocks, Self::BLOCKS, usual.blocks);
        within(&mut self.dim, 0.0..=1.0, usual.dim);
        within(&mut self.corners, Self::CORNERS, usual.corners);
        within(&mut self.soft, Self::SOFT, usual.soft);
        self.start >= 0 && self.start < self.end
    }
}
