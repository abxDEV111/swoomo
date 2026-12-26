//! U1. The rows of the timeline, which can be hidden and locked.

use crate::Track;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    /// It is not in the video either. A sound is muted.
    pub hidden: bool,
    /// Nothing in it can be changed by mistake.
    pub locked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Rows {
    /// Can only be locked: without it, no video would be left.
    pub video: Row,
    pub zoom: Row,
    /// E18, E19. Texts and shapes.
    pub notes: Row,
    /// E9, E10. Highlights and masks.
    pub items: Row,
    /// C10. Pressed shortcuts.
    pub keys: Row,
    pub camera: Row,
    pub microphone: Row,
    pub system: Row,
    /// A3.
    pub music: Row,
}

impl Rows {
    pub fn sound(&self, track: Track) -> Row {
        match track {
            Track::Microphone => self.microphone,
            Track::System => self.system,
        }
    }
}
