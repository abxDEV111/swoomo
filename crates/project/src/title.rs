use crate::{Color, Frame, Motion, Note, NoteKind, TextStyle};
use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// E20. A title card: words on a background that fills the whole video, while
/// the recording waits. See `Clip::title`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Title {
    /// How long the video shows it.
    pub length: i64,
    /// From the top left corner to the bottom right one.
    pub background: (Color, Color),
    /// The words and how they look. It has no times of its own.
    pub text: Note,
    /// A segment was cut in two to make room for it. Without the card, it is one
    /// again.
    pub cut: bool,
}

impl Default for Title {
    fn default() -> Self {
        let text = Note { moves: false, width: 0.84, style: TextStyle::Title, size: 60.0, comes: Motion::Fade, ..Note::default() };
        Self { length: 3_000_000_000, background: Frame::default().background, text, cut: false }
    }
}

impl Title {
    pub const LENGTHS: RangeInclusive<i64> = 500_000_000..=30_000_000_000;

    pub(crate) fn repair(&mut self) {
        let usual = Self::default();
        self.length = self.length.clamp(*Self::LENGTHS.start(), *Self::LENGTHS.end());
        let t = &mut self.text;
        (t.start, t.end, t.moves) = (usual.text.start, usual.text.end, false);
        if t.kind != NoteKind::Text || !t.repair() {
            *t = usual.text;
        }
    }
}
