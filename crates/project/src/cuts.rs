//! E1, E2. Which parts of a recording the video keeps, and how fast they run.
//!
//! There are two kinds of time. Recording time counts without the pauses and
//! never changes. Video time is what the viewer sees after all cuts.

use serde::{Deserialize, Serialize};

/// A part of the recording, in recording time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub start: i64,
    pub end: i64,
    #[serde(default = "normal")]
    pub speed: f32,
}

fn normal() -> f32 {
    1.0
}

/// The shortest part, in recording time.
pub const LEAST: i64 = 100_000_000;
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.5..=8.0;

impl Clip {
    /// How long it is in the video.
    pub fn length(&self) -> i64 {
        if self.speed == 1.0 { self.end - self.start } else { ((self.end - self.start) as f64 / f64::from(self.speed)).round() as i64 }
    }
}

/// The parts of one recording in order, without overlaps. Never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Cuts {
    clips: Vec<Clip>,
    /// Where each begins in the video, and the video's end.
    starts: Vec<i64>,
    /// Length of the recording.
    whole: i64,
}

impl Cuts {
    /// `clips` may come from a damaged file. No clips means everything.
    pub fn new(clips: &[Clip], whole: i64) -> Self {
        let whole = whole.max(1);
        let mut from = 0;
        let mut good: Vec<Clip> = vec![];
        for c in clips {
            let c = Clip { start: c.start.clamp(from, whole), end: c.end.min(whole), speed: speed(c.speed) };
            if c.end - c.start >= LEAST.min(whole) {
                from = c.end;
                good.push(c);
            }
        }
        if good.is_empty() {
            good.push(Clip { start: 0, end: whole, speed: 1.0 });
        }
        let mut this = Self { clips: good, starts: vec![], whole };
        this.count();
        this
    }

    fn count(&mut self) {
        let mut at = 0;
        self.starts = std::iter::once(0).chain(self.clips.iter().map(|c| { at += c.length().max(1); at })).collect();
    }

    /// For `project.json`. Nothing when nothing was cut.
    pub fn to_clips(&self) -> Vec<Clip> {
        if self.clips == [Clip { start: 0, end: self.whole, speed: 1.0 }] { vec![] } else { self.clips.clone() }
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// Length of the video.
    pub fn length(&self) -> i64 {
        self.starts[self.clips.len()]
    }

    /// Where a part stands in the video.
    pub fn place(&self, i: usize) -> std::ops::Range<i64> {
        self.starts[i]..self.starts[i + 1]
    }

    /// The part shown at a moment of the video.
    pub fn at(&self, t: i64) -> usize {
        self.starts[..self.clips.len()].partition_point(|s| *s <= t).max(1) - 1
    }

    /// From video time to recording time.
    pub fn recording(&self, t: i64) -> i64 {
        let i = self.at(t);
        self.recording_in(i, t)
    }

    /// The same for something that ends there. At a join, that is where the part
    /// before it ends, and not where the next one starts.
    pub fn recording_end(&self, t: i64) -> i64 {
        self.recording_in(self.at((t - 1).max(0)), t)
    }

    fn recording_in(&self, i: usize, t: i64) -> i64 {
        let c = &self.clips[i];
        let on = t - self.starts[i];
        let on = if c.speed == 1.0 { on } else { (on as f64 * f64::from(c.speed)).round() as i64 };
        (c.start + on).clamp(c.start, c.end)
    }

    /// From recording time to video time. None for what was cut out.
    pub fn video(&self, t: i64) -> Option<i64> {
        let i = self.clips.partition_point(|c| c.start <= t).checked_sub(1)?;
        let last = i + 1 == self.clips.len();
        (t < self.clips[i].end || last && t == self.clips[i].end).then(|| self.video_in(i, t))
    }

    /// The same for a moment that lies in part `i`.
    pub fn video_in(&self, i: usize, t: i64) -> i64 {
        let c = &self.clips[i];
        let on = t - c.start;
        let on = if c.speed == 1.0 { on } else { (on as f64 / f64::from(c.speed)).round() as i64 };
        (self.starts[i] + on).clamp(self.starts[i], self.starts[i + 1])
    }

    /// The same, but gives the join for what was cut out.
    pub fn nearest(&self, t: i64) -> i64 {
        self.video(t).unwrap_or_else(|| self.starts[self.clips.partition_point(|c| c.start <= t)])
    }

    /// Recording time that is missing before part `i`, or after the last one.
    pub fn missing(&self, i: usize) -> std::ops::Range<i64> {
        let from = i.checked_sub(1).map_or(0, |i| self.clips[i].end);
        from..self.clips.get(i).map_or(self.whole, |c| c.start)
    }

    /// Whether the recording simply goes on from part `i - 1` to part `i`.
    pub fn is_smooth(&self, i: usize) -> bool {
        i > 0 && i < self.clips.len() && self.missing(i).is_empty() && self.clips[i - 1].speed == self.clips[i].speed
    }

    /// Splits the part under a moment of the video. False too close to an end.
    pub fn cut(&mut self, t: i64) -> bool {
        self.split(self.at(t), self.recording(t))
    }

    /// The same at a moment of the recording, if that was not cut out.
    pub fn cut_there(&mut self, t: i64) -> bool {
        let i = self.clips.partition_point(|c| c.start <= t);
        i > 0 && t < self.clips[i - 1].end && self.split(i - 1, t)
    }

    fn split(&mut self, i: usize, at: i64) -> bool {
        let c = self.clips[i];
        if at - c.start < LEAST || c.end - at < LEAST {
            return false;
        }
        self.clips[i].end = at;
        self.clips.insert(i + 1, Clip { start: at, ..c });
        self.count();
        true
    }

    /// Takes a part out, and everything after it moves up. The last one stays.
    pub fn remove(&mut self, i: usize) -> bool {
        if self.clips.len() < 2 || i >= self.clips.len() {
            return false;
        }
        self.clips.remove(i);
        self.count();
        true
    }

    /// Puts back what is missing before part `i`, as a part of its own.
    pub fn bring_back(&mut self, i: usize) -> bool {
        let gap = self.missing(i);
        if gap.is_empty() {
            return false;
        }
        if gap.end - gap.start >= LEAST {
            self.clips.insert(i, Clip { start: gap.start, end: gap.end, speed: 1.0 });
        } else if i > 0 {
            // Too short for one, so its neighbour takes it.
            self.clips[i - 1].end = gap.end;
        } else {
            self.clips[0].start = 0;
        }
        self.count();
        true
    }

    pub fn set_speed(&mut self, i: usize, to: f32) {
        self.clips[i].speed = speed(to);
        self.count();
    }

    /// Moves the start of a part to a moment of the recording, as far as its
    /// neighbour allows.
    pub fn set_start(&mut self, i: usize, t: i64) {
        let (least, most) = (self.missing(i).start, self.clips[i].end - LEAST.min(self.whole));
        self.clips[i].start = t.clamp(least.min(most), most);
        self.count();
    }

    pub fn set_end(&mut self, i: usize, t: i64) {
        let (least, most) = (self.clips[i].start + LEAST.min(self.whole), self.missing(i + 1).end);
        self.clips[i].end = t.clamp(least, most.max(least));
        self.count();
    }
}

fn speed(v: f32) -> f32 {
    if v.is_finite() { v.clamp(*SPEEDS.start(), *SPEEDS.end()) } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    fn clip(start: i64, end: i64, speed: f32) -> Clip {
        Clip { start: start * S, end: end * S, speed }
    }

    #[test]
    fn e1_a_deleted_part_closes_its_gap() {
        let mut c = Cuts::new(&[], 30 * S);
        assert!(c.to_clips().is_empty() && c.length() == 30 * S);
        assert!(c.cut(10 * S) && c.cut(15 * S));
        assert_eq!((c.clips().len(), c.length()), (3, 30 * S));
        assert!(c.is_smooth(1) && c.is_smooth(2), "a cut alone changes nothing");
        assert!(c.remove(1));
        assert_eq!((c.length(), c.place(1), c.missing(1)), (25 * S, 10 * S..25 * S, 10 * S..15 * S));
        // The video goes on with what came after the deleted part.
        assert_eq!([c.recording(10 * S - 1), c.recording(10 * S), c.recording(25 * S)], [10 * S - 1, 15 * S, 30 * S]);
        assert_eq!([c.video(12 * S), c.video(16 * S), c.video(30 * S)], [None, Some(11 * S), Some(25 * S)]);
        assert_eq!(c.nearest(12 * S), 10 * S);
        assert_eq!([c.recording_end(10 * S), c.recording_end(10 * S + 1), c.recording_end(0)], [10 * S, 15 * S + 1, 0]);
        assert!(c.bring_back(1) && c.length() == 30 * S && c.missing(1).is_empty());
        assert!(!c.bring_back(1));
        assert!(!c.cut(5_000), "too close to the start");
        c.remove(0);
        c.remove(0);
        assert!(!c.remove(0), "something has to stay");
    }

    #[test]
    fn e1_a_cut_at_a_moment_of_the_recording_is_exact() {
        let mut c = Cuts::new(&[clip(0, 10, 3.0), clip(15, 30, 0.7)], 30 * S);
        assert!(c.cut_there(3_333_333_333) && c.cut_there(21_000_000_001));
        assert_eq!(c.clips().iter().map(|c| (c.start, c.end)).collect::<Vec<_>>(), [(0, 3_333_333_333), (3_333_333_333, 10 * S), (15 * S, 21_000_000_001), (21_000_000_001, 30 * S)]);
        let same = c.clone();
        for t in [-5, 0, 3_333_333_333, 3_400_000_000, 10 * S, 12 * S, 15 * S, 30 * S, 99 * S] {
            assert!(!c.cut_there(t), "{t} is cut out, an end, or too close to one");
        }
        assert_eq!(c, same);
    }

    #[test]
    fn e2_speed_changes_the_length_and_moves_the_rest() {
        let mut c = Cuts::new(&[clip(0, 10, 1.0), clip(10, 20, 1.0), clip(20, 30, 1.0)], 30 * S);
        c.set_speed(1, 4.0);
        assert_eq!((c.length(), c.place(2)), (22 * S + S / 2, 12 * S + S / 2..22 * S + S / 2));
        assert_eq!((c.recording(11 * S), c.video(14 * S)), (14 * S, Some(11 * S)));
        c.set_speed(1, 100.0);
        assert_eq!(c.clips()[1].speed, 8.0);
    }

    #[test]
    fn the_ends_stop_at_their_neighbours() {
        let mut c = Cuts::new(&[clip(2, 8, 1.0), clip(10, 20, 1.0)], 30 * S);
        c.set_start(1, 5 * S);
        assert_eq!(c.clips()[1].start, 8 * S);
        c.set_end(0, 9 * S);
        assert_eq!(c.clips()[0].end, 8 * S);
        c.set_start(0, -5);
        c.set_end(1, 99 * S);
        assert_eq!((c.clips()[0].start, c.clips()[1].end), (0, 30 * S));
        c.set_end(0, 0);
        assert_eq!(c.clips()[0].end, LEAST);
    }

    #[test]
    fn damaged_files_give_something_usable() {
        let bad = [clip(5, 3, 1.0), clip(-4, 6, f32::NAN), clip(2, 9, 0.0), clip(40, 50, 1.0)];
        let c = Cuts::new(&bad, 30 * S);
        assert_eq!(c.clips(), [clip(0, 6, 1.0), clip(6, 9, 0.5)]);
        assert_eq!(Cuts::new(&bad[..1], 30 * S), Cuts::new(&[], 30 * S));
        assert_eq!(Cuts::new(&[], 0).length(), 1);
    }

    #[test]
    fn both_directions_agree_after_random_changes() {
        // A small generator of our own keeps the test the same every time.
        let mut seed = 7u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most.max(1)
        };
        for _ in 0..200 {
            let mut c = Cuts::new(&[], 60 * S);
            for _ in 0..12 {
                let i = random(c.clips().len() as i64) as usize;
                match random(6) {
                    0 | 1 => drop(c.cut(random(c.length()))),
                    2 => drop(c.remove(i)),
                    3 => c.set_speed(i, [0.5, 1.0, 1.5, 2.0, 8.0][random(5) as usize]),
                    4 => c.set_start(i, random(60 * S)),
                    _ => c.set_end(i, random(60 * S)),
                }
            }
            let mut last = -1;
            for t in (0..c.length()).step_by((c.length() / 97 + 1) as usize) {
                let r = c.recording(t);
                assert!(r > last, "time never runs backwards");
                last = r;
                if let Some(v) = c.video(r) {
                    assert!((v - t).abs() <= 1, "{t} {v}");
                }
            }
            assert_eq!(Cuts::new(&c.to_clips(), 60 * S), c);
        }
    }
}
