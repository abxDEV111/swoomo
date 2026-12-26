//! A3. The user's own music under the video, and C9: the sounds of clicks.

use crate::sound::volume;
use crate::Cuts;
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// A3. One piece of music. It begins again as often as the video needs it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Music {
    /// The name of a file in the project's folder `music`.
    pub file: String,
    /// What its own file was called.
    pub name: String,
    /// 1.0 is as loud as in its file.
    pub volume: f32,
    /// It gets quieter while someone speaks.
    pub quieter: bool,
    /// It fades out at its end.
    pub fades: bool,
    /// From when to when it plays, in recording time. None is the start and the
    /// end of the video, with all title cards that are there.
    pub start: Option<i64>,
    pub end: Option<i64>,
}

impl Default for Music {
    fn default() -> Self {
        Self { file: String::new(), name: String::new(), volume: 0.4, quieter: true, fades: true, start: None, end: None }
    }
}

impl Music {
    /// None if there is nothing to play, or if it could make us read another file.
    pub(crate) fn repaired(mut self) -> Option<Self> {
        if self.file.is_empty() || self.file.contains(['/', '\\', '\0']) || self.file.starts_with('.') {
            return None;
        }
        self.name.retain(|c| !c.is_control());
        self.volume = if self.volume.is_finite() { volume(self.volume) } else { Self::default().volume };
        Some(self)
    }

    /// From when to when it plays in the video. It is empty if that part has been
    /// cut out.
    pub fn place(&self, cuts: &Cuts) -> Range<i64> {
        let start = self.start.map_or(0, |t| cuts.nearest(t));
        start..self.end.map_or(cuts.length(), |t| cuts.nearest_end(t)).max(start)
    }

    /// It plays from here to there in the video.
    pub fn put(&mut self, place: &Range<i64>, cuts: &Cuts) {
        self.start = (place.start > 0).then(|| cuts.recording_start(place.start));
        self.end = (place.end < cuts.length()).then(|| cuts.recording_end(place.end));
    }
}

/// C9. What one hears with every click. All of them are made by this program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickSound {
    #[default]
    None,
    /// A low and short one, like a finger on wood.
    Soft,
    /// Like the button of a mouse.
    Mouse,
    /// Like a drop of water.
    Drop,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clip, Title};

    #[test]
    fn a3_music_keeps_its_place_when_the_video_is_cut() {
        const S: i64 = 1_000_000_000;
        let whole = Cuts::new(&[], 20 * S);
        let mut m = Music { file: "1.wav".into(), ..Music::default() };
        assert_eq!(m.place(&whole), 0..20 * S);
        m.put(&(4 * S..20 * S), &whole);
        assert_eq!((m.start, m.end), (Some(4 * S), None));
        m.put(&(4 * S..10 * S), &whole);
        // Twice as fast at first, and a title card in front.
        let card = Title { length: 3 * S, ..Title::default() };
        let cuts = Cuts::new(&[card.into(), Clip::new(0, 8 * S, 2.0), Clip::new(9 * S, 20 * S, 1.0)], 20 * S);
        assert_eq!(m.place(&cuts), 5 * S..8 * S);
        assert_eq!(Music { start: None, ..m.clone() }.place(&cuts), 0..8 * S, "also under the card");
        // It comes back to the same places.
        for place in [0..18 * S, 5 * S..8 * S, 3 * S..18 * S] {
            m.put(&place, &cuts);
            assert_eq!(m.place(&cuts), place);
        }
        // All of it was cut out.
        m.put(&(4 * S..6 * S), &whole);
        assert!(m.place(&Cuts::new(&[Clip::new(9 * S, 20 * S, 1.0)], 20 * S)).is_empty());
    }
}
