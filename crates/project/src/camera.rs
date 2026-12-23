use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// L5, L6. How the camera shows in the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraLook {
    /// The camera's strip on the timeline, in order. Never empty, and the
    /// first one starts at 0.
    pub parts: Vec<CameraPart>,
    /// Left and right change places, as in a mirror.
    pub mirror: bool,
    /// Milliseconds. More shows the camera later, to match the voice.
    pub delay: i32,
}

/// What shows from `start` until the next part. Two parts that look the same
/// stay two, because someone has cut them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraPart {
    /// In recording time, so that cuts do not move it to another moment.
    pub start: i64,
    pub view: View,
    /// Where the small box is: 0.0 for the left or top margin, 1.0 for the
    /// right or bottom one. A little more reaches the edge.
    pub x: f32,
    pub y: f32,
    /// Height of the small box, as a part of the video's shorter side.
    pub size: f32,
    pub shape: BoxShape,
    /// 0.0 for sharp corners, 1.0 for as round as possible.
    pub corners: f32,
    /// 0.0 to 1.0.
    pub shadow: f32,
    /// The small box gets smaller during zooms.
    pub shrink: bool,
    /// Side by side: the camera stands left, or on top in upright videos.
    pub first: bool,
    /// Side by side: the camera's part of the width, or of the height.
    pub share: f32,
    /// It glides here from the part before. Otherwise the picture jumps.
    pub soft: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum View {
    /// The screen, with the camera in a small box.
    Small,
    /// Only the camera.
    Full,
    /// Both side by side.
    Split,
    /// Only the screen: the camera is hidden.
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoxShape {
    Circle,
    Square,
    /// As wide as the camera's own picture.
    Wide,
}

impl Default for CameraLook {
    fn default() -> Self {
        Self { parts: vec![CameraPart::default()], mirror: false, delay: 0 }
    }
}

impl Default for CameraPart {
    fn default() -> Self {
        Self {
            start: 0,
            view: View::Small,
            x: 1.0,
            y: 1.0,
            size: 0.26,
            shape: BoxShape::Square,
            corners: 0.35,
            shadow: 0.5,
            shrink: true,
            first: false,
            share: 0.28,
            soft: true,
        }
    }
}

impl CameraPart {
    pub const SIZES: RangeInclusive<f32> = 0.12..=0.7;
    /// How far the place may reach past the margins.
    pub const PLACES: RangeInclusive<f32> = -0.2..=1.2;
    pub const SHARES: RangeInclusive<f32> = 0.15..=0.6;

    pub fn new(start: i64, view: View) -> Self {
        Self { start, view, ..Self::default() }
    }

    /// Whether nothing changes from one to the other.
    pub fn looks_like(&self, other: &Self) -> bool {
        Self { start: other.start, soft: other.soft, ..self.clone() } == *other
    }

    fn repair(&mut self) {
        let usual = Self::default();
        let within = |v: &mut f32, r: RangeInclusive<f32>, usual: f32| *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { usual };
        within(&mut self.x, Self::PLACES, usual.x);
        within(&mut self.y, Self::PLACES, usual.y);
        within(&mut self.size, Self::SIZES, usual.size);
        within(&mut self.corners, 0.0..=1.0, usual.corners);
        within(&mut self.shadow, 0.0..=1.0, usual.shadow);
        within(&mut self.share, Self::SHARES, usual.share);
    }
}

impl CameraLook {
    pub const MOST_DELAY: i32 = 500;
    /// A shorter part could not be seen or grabbed.
    pub const LEAST: i64 = 200_000_000;

    /// The camera does not show.
    pub fn hidden() -> Self {
        Self { parts: vec![CameraPart::new(0, View::Screen)], ..Self::default() }
    }

    /// The part at a moment of the recording, by its number.
    pub fn at(&self, t: i64) -> usize {
        self.parts.partition_point(|v| v.start <= t).max(1) - 1
    }

    /// Cuts the strip in two that look the same. Returns the number of the
    /// second one, or None too close to another border.
    pub fn cut(&mut self, t: i64) -> Option<usize> {
        let i = self.at(t);
        let next = self.parts.get(i + 1).map_or(i64::MAX, |n| n.start);
        if t - self.parts[i].start < Self::LEAST || next - t < Self::LEAST {
            return None;
        }
        let soft = CameraPart::default().soft;
        self.parts.insert(i + 1, CameraPart { start: t, soft, ..self.parts[i].clone() });
        Some(i + 1)
    }

    /// The part before takes this one's time.
    pub fn join(&mut self, i: usize) {
        if i > 0 && i < self.parts.len() {
            self.parts.remove(i);
        }
    }

    /// Everything but the view and the start, for all parts.
    pub fn use_for_all(&mut self, i: usize) {
        let from = self.parts[i].clone();
        for p in &mut self.parts {
            *p = CameraPart { start: p.start, view: p.view, soft: p.soft, ..from.clone() };
        }
    }

    /// Moves the start of a part, but not past its neighbours. `before` is the
    /// part that shows before it. What lies between the two was cut out, and
    /// goes, or it would come back. Returns the part's number afterwards.
    pub fn move_start(&mut self, before: usize, i: usize, to: i64) -> usize {
        if before >= i || i >= self.parts.len() {
            return i;
        }
        self.parts.drain(before + 1..i);
        let most = self.parts.get(before + 2).map_or(i64::MAX, |v| v.start - Self::LEAST);
        self.parts[before + 1].start = to.min(most).max(self.parts[before].start + Self::LEAST);
        before + 1
    }

    /// For files that were changed by hand.
    pub(crate) fn repair(&mut self) {
        self.parts.retain(|v| v.start >= 0);
        self.parts.sort_by_key(|v| v.start);
        self.parts.dedup_by(|v, before| v.start - before.start < Self::LEAST);
        if self.parts.is_empty() {
            self.parts = Self::default().parts;
        }
        self.parts[0].start = 0;
        self.parts.iter_mut().for_each(CameraPart::repair);
        self.delay = self.delay.clamp(-Self::MOST_DELAY, Self::MOST_DELAY);
    }

    /// Until version 3, all parts had the same place, size and shape, and
    /// `views` said only what shows.
    pub(crate) fn from_views(old: &serde_json::Value) -> Option<serde_json::Value> {
        let look = old.as_object()?;
        let views = look.get("views")?.as_array()?;
        let parts = views.iter().filter_map(|v| {
            let mut part = look.clone();
            for (name, value) in v.as_object()? {
                part.insert(name.clone(), value.clone());
            }
            part.remove("views");
            // The camera's column was on the side of its small box.
            part.insert("first".into(), look.get("x").and_then(serde_json::Value::as_f64).is_some_and(|x| x < 0.5).into());
            Some(part.into())
        });
        let mut new = look.clone();
        new.insert("parts".into(), serde_json::Value::Array(parts.collect()));
        Some(new.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn parts(l: &CameraLook) -> Vec<(i64, View)> {
        l.parts.iter().map(|v| (v.start / S, v.view)).collect()
    }

    #[test]
    fn l5_the_strip_is_cut_and_each_part_changes_alone() {
        use View::*;
        let mut l = CameraLook::default();
        assert_eq!((l.cut(5 * S), l.cut(9 * S)), (Some(1), Some(2)));
        assert_eq!(parts(&l), [(0, Small), (5, Small), (9, Small)], "equal parts stay apart");
        assert_eq!([l.at(0), l.at(5 * S - 1), l.at(5 * S), l.at(99 * S)], [0, 0, 1, 2]);
        assert_eq!([l.cut(5 * S + 1000), l.cut(9 * S - 1000), l.cut(1000)], [None; 3], "too close to a border");
        l.parts[1] = CameraPart { view: Split, size: 0.5, x: 0.0, first: true, soft: false, ..l.parts[1].clone() };
        assert_eq!((l.parts[0].size, l.parts[2].size), (0.26, 0.26));
        // A cut in it takes its look along.
        assert_eq!(l.cut(7 * S), Some(2));
        assert!(l.parts[2].looks_like(&l.parts[1]) && l.parts[2].soft);
        assert!(!l.parts[1].looks_like(&l.parts[0]));
        l.join(2);
        l.join(0);
        assert_eq!(parts(&l), [(0, Small), (5, Split), (9, Small)]);
        l.use_for_all(1);
        assert_eq!(parts(&l), [(0, Small), (5, Split), (9, Small)], "the views stay");
        assert!(l.parts.iter().all(|p| p.size == 0.5 && p.x == 0.0 && p.first) && l.parts[0].soft && !l.parts[1].soft);
    }

    #[test]
    fn l5_borders_move_but_not_past_others() {
        use View::*;
        let mut l = CameraLook { parts: [(0, Small), (3, Screen), (6, Full)].map(|v| CameraPart::new(v.0 * S, v.1)).into(), ..CameraLook::default() };
        assert_eq!(l.move_start(0, 1, 8 * S), 1);
        assert_eq!(l.parts[1].start, 6 * S - CameraLook::LEAST);
        l.move_start(1, 2, 0);
        assert_eq!(l.parts[2].start, 6 * S);
        l.move_start(0, 0, 9 * S);
        // The one between them was cut out of the video.
        assert_eq!(l.move_start(0, 2, 4 * S), 1);
        assert_eq!(parts(&l), [(0, Small), (4, Full)]);
    }

    #[test]
    fn l6_bad_settings_are_repaired() {
        let mut l: CameraLook = serde_json::from_str(r#"{"parts": [{"start": 9000000000, "view": "full"}, {"start": -4, "view": "split"}, {"start": 3, "view": "screen", "x": 7, "size": 0, "share": 9}, {"start": 9100000000, "view": "small"}], "delay": 90000}"#).unwrap();
        l.repair();
        assert_eq!(parts(&l), [(0, View::Screen), (9, View::Full)]);
        let p = &l.parts[0];
        assert_eq!((p.x, p.size, l.delay, p.y, p.share), (1.2, 0.12, 500, 1.0, 0.6));
        let mut l: CameraLook = serde_json::from_str(r#"{"parts": []}"#).unwrap();
        l.repair();
        assert_eq!(l, CameraLook::default());
    }
}
