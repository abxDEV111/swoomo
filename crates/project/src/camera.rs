use serde::{Deserialize, Serialize};

/// L5, L6. How the camera shows in the video.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraLook {
    /// What shows from when on, in order. Never empty, and the first one
    /// starts at 0.
    pub views: Vec<ViewFrom>,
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
    /// Left and right change places, as in a mirror.
    pub mirror: bool,
    /// The small box gets smaller during zooms.
    pub shrink: bool,
    /// Milliseconds. More shows the camera later, to match the voice.
    pub delay: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewFrom {
    /// In recording time, so that cuts do not move it to another moment.
    pub start: i64,
    pub view: View,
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
    /// Only the screen.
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
        Self {
            views: vec![ViewFrom { start: 0, view: View::Small }],
            x: 1.0,
            y: 1.0,
            size: 0.26,
            shape: BoxShape::Square,
            corners: 0.35,
            shadow: 0.5,
            mirror: false,
            shrink: true,
            delay: 0,
        }
    }
}

impl CameraLook {
    pub const SIZES: std::ops::RangeInclusive<f32> = 0.12..=0.7;
    pub const MOST_DELAY: i32 = 500;
    /// How far the place may reach past the margins.
    pub const PLACES: std::ops::RangeInclusive<f32> = -0.2..=1.2;
    /// A shorter view could not be seen or grabbed.
    pub const LEAST: i64 = 200_000_000;

    /// The view at a moment of the recording, by its number.
    pub fn at(&self, t: i64) -> usize {
        self.views.partition_point(|v| v.start <= t).max(1) - 1
    }

    /// Shows `view` from `t` until the next change. Close to the start of a
    /// view, it changes that whole view. Returns its number.
    pub fn show(&mut self, t: i64, view: View) -> usize {
        let near = self.views.iter().position(|v| (v.start - t).abs() < Self::LEAST);
        let i = near.unwrap_or_else(|| {
            let i = self.at(t) + 1;
            self.views.insert(i, ViewFrom { start: t, view });
            i
        });
        self.change(i, view)
    }

    /// Changes one view. Returns its number afterwards, because views that
    /// follow each other and are the same become one.
    pub fn change(&mut self, i: usize, view: View) -> usize {
        self.views[i].view = view;
        let t = self.views[i].start;
        self.tidy();
        self.at(t)
    }

    /// The view before takes its time. Without one before, the next does.
    pub fn remove(&mut self, i: usize) {
        if self.views.len() > 1 && i < self.views.len() {
            self.views.remove(i);
            self.tidy();
        }
    }

    /// Moves the start of a view, but not past its neighbours. `before` is the
    /// view that shows before it. What lies between the two was cut out, and
    /// goes, or it would come back. Returns the view's number afterwards.
    pub fn move_start(&mut self, before: usize, i: usize, to: i64) -> usize {
        if before >= i || i >= self.views.len() {
            return i;
        }
        self.views.drain(before + 1..i);
        let most = self.views.get(before + 2).map_or(i64::MAX, |v| v.start - Self::LEAST);
        self.views[before + 1].start = to.min(most).max(self.views[before].start + Self::LEAST);
        before + 1
    }

    fn tidy(&mut self) {
        self.views.dedup_by_key(|v| v.view);
        self.views[0].start = 0;
    }

    /// For files that were changed by hand.
    pub(crate) fn repair(&mut self) {
        let usual = Self::default();
        self.views.retain(|v| v.start >= 0);
        self.views.sort_by_key(|v| v.start);
        self.views.dedup_by(|v, before| v.start - before.start < Self::LEAST);
        if self.views.is_empty() {
            self.views = usual.views;
        }
        self.tidy();
        let within = |v: &mut f32, r: std::ops::RangeInclusive<f32>, usual: f32| *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { usual };
        within(&mut self.x, Self::PLACES, usual.x);
        within(&mut self.y, Self::PLACES, usual.y);
        within(&mut self.size, Self::SIZES, usual.size);
        within(&mut self.corners, 0.0..=1.0, usual.corners);
        within(&mut self.shadow, 0.0..=1.0, usual.shadow);
        self.delay = self.delay.clamp(-Self::MOST_DELAY, Self::MOST_DELAY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn views(l: &CameraLook) -> Vec<(i64, View)> {
        l.views.iter().map(|v| (v.start / S, v.view)).collect()
    }

    #[test]
    fn l5_views_change_from_a_moment_on() {
        use View::*;
        let mut l = CameraLook::default();
        assert_eq!(l.show(5 * S, Full), 1);
        assert_eq!(l.show(9 * S, Small), 2);
        assert_eq!(views(&l), [(0, Small), (5, Full), (9, Small)]);
        assert_eq!([l.at(0), l.at(5 * S - 1), l.at(5 * S), l.at(99 * S)], [0, 0, 1, 2]);
        // Right at a change, that view becomes another one.
        assert_eq!(l.show(5 * S + 1000, Split), 1);
        assert_eq!(views(&l), [(0, Small), (5, Split), (9, Small)]);
        // The same as its neighbours: all three become one.
        assert_eq!(l.change(1, Small), 0);
        assert_eq!(views(&l), [(0, Small)]);
        assert_eq!(l.show(3 * S, Small), 0);
        assert_eq!(views(&l), [(0, Small)]);
        l.show(3 * S, Screen);
        l.show(6 * S, Full);
        assert_eq!(l.move_start(0, 1, 8 * S), 1);
        assert_eq!(l.views[1].start, 6 * S - CameraLook::LEAST);
        l.move_start(1, 2, 0);
        assert_eq!(l.views[2].start, 6 * S);
        l.move_start(0, 0, 9 * S);
        // The one between them was cut out of the video.
        let mut cut = l.clone();
        assert_eq!(cut.move_start(0, 2, 4 * S), 1);
        assert_eq!(views(&cut), [(0, Small), (4, Full)]);
        l.remove(0);
        assert_eq!(views(&l), [(0, Screen), (6, Full)]);
        l.remove(1);
        l.remove(0);
        assert_eq!(views(&l), [(0, Screen)], "one always stays");
    }

    #[test]
    fn l6_bad_settings_are_repaired() {
        let mut l: CameraLook = serde_json::from_str(r#"{"views": [{"start": 9000000000, "view": "full"}, {"start": -4, "view": "split"}, {"start": 3, "view": "screen"}, {"start": 9100000000, "view": "small"}], "x": 7, "size": 0, "delay": 90000}"#).unwrap();
        l.repair();
        assert_eq!(l.views, [ViewFrom { start: 0, view: View::Screen }, ViewFrom { start: 9 * S, view: View::Full }]);
        assert_eq!((l.x, l.size, l.delay, l.y), (1.2, 0.12, 500, 1.0));
        let mut l: CameraLook = serde_json::from_str(r#"{"views": []}"#).unwrap();
        l.repair();
        assert_eq!(l, CameraLook::default());
    }
}
