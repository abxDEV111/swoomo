//! A8. A voice that was recorded afterwards, while the video was playing.
//!
//! Its file is plain sound in the project's folder `voice`. The file goes on evenly
//! with the video as it was cut at that moment. `Piece` remembers which moment of the
//! recording each part of it belongs to, so the voice stays with its picture when
//! something is cut out or made faster later. A take takes the place of the recorded
//! voice, and never changes it: without the take, the old one is back.

use crate::sound::volume;
use crate::{Cuts, Edit};
use serde::{Deserialize, Serialize};
use std::ops::Range;

/// One of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    /// The name of a file in the project's folder `voice`. Several takes have the
    /// same one after a later take has cut them in two.
    pub file: String,
    /// 1.0 is as loud as it was recorded.
    #[serde(default = "normal")]
    pub volume: f32,
    /// What is used of the file, in nanoseconds from its start.
    pub from: i64,
    pub to: i64,
    pub pieces: Vec<Piece>,
}

/// A part of the file that belongs to one segment, or to one title card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// In recording time. For a card, what was cut out around it: all cards in a row
    /// have the same.
    pub start: i64,
    pub end: i64,
    /// In the file. It is less than nothing if the voice began in the middle of a
    /// card.
    pub from: i64,
    pub to: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub card: bool,
}

fn normal() -> f32 {
    1.0
}

/// A part of a take where it is heard in the video.
#[derive(Debug, Clone, PartialEq)]
pub struct Voiced {
    /// Which take it is.
    pub take: usize,
    pub place: Range<i64>,
    /// Where it begins in the file.
    pub from: i64,
    /// How much faster than it was spoken.
    pub speed: f64,
    /// Whose place it takes, in recording time. Nothing in a title card.
    pub recording: Option<Range<i64>>,
    /// The part before it belongs to the same take, and ends just here.
    pub follows: bool,
    /// And nothing is missing between the two.
    pub smooth: bool,
}

/// Rounding is never more than this, in nanoseconds.
const NEAR: i64 = 5;

impl Voiced {
    /// Where it ends in the file.
    pub fn to(&self) -> i64 {
        self.at(self.place.end)
    }

    /// Which moment of the file is heard at a moment of the video.
    pub fn at(&self, t: i64) -> i64 {
        self.from + times(t - self.place.start, self.speed)
    }

    /// Forgets what comes before this moment of the video.
    fn begin(&mut self, t: i64) {
        self.from = self.at(t);
        if let Some(r) = &mut self.recording {
            let part = (t - self.place.start) as f64 / (self.place.end - self.place.start).max(1) as f64;
            r.start += times(r.end - r.start, part);
        }
        self.place.start = t;
    }
}

fn times(t: i64, by: f64) -> i64 {
    if by == 1.0 { t } else { (t as f64 * by).round() as i64 }
}

/// `t` lies in the first range. The same place in the second one.
fn over(t: i64, a: &Range<i64>, b: &Range<i64>) -> i64 {
    let (x, y) = (i128::from(a.end - a.start).max(1), i128::from(b.end - b.start));
    b.start + (i128::from(t - a.start) * y / x) as i64
}

impl Piece {
    fn recording(&self) -> Range<i64> {
        self.start..self.end
    }

    fn file(&self) -> Range<i64> {
        self.from..self.to
    }
}

impl Take {
    /// Shorter ones are nothing.
    pub const LEAST: i64 = 100_000_000;

    /// `file` was spoken during this part of the video.
    pub fn new(file: String, place: &Range<i64>, cuts: &Cuts) -> Self {
        let mut pieces = vec![];
        for (i, c) in cuts.clips().iter().enumerate() {
            let at = cuts.place(i);
            let (a, b) = (at.start.max(place.start), at.end.min(place.end));
            if c.is_card() {
                let gap = gap(cuts, i);
                // Also those in front of it, so that they can be counted.
                let row = cuts.clips()[i..].iter().take_while(|c| c.is_card()).count();
                if at.start < place.end && cuts.place(i + row - 1).end > place.start {
                    pieces.push(Piece { start: gap.start, end: gap.end, from: at.start - place.start, to: b - place.start, card: true });
                }
            } else if a < b {
                pieces.push(Piece { start: over(a, &at, &(c.start..c.end)), end: over(b, &at, &(c.start..c.end)), from: a - place.start, to: b - place.start, card: false });
            }
        }
        Self { file, volume: 1.0, from: 0, to: place.end - place.start, pieces }
    }

    /// False if there is nothing to hear, or if it could make us read another file.
    pub(crate) fn repair(&mut self) -> bool {
        /// Eleven days.
        const MOST: i64 = 1_000_000_000_000_000;
        self.volume = volume(self.volume);
        self.pieces.retain(|p| [p.start, p.end, p.from, p.to].iter().all(|t| t.abs() < MOST) && p.start >= 0 && p.start < p.end + i64::from(p.card) && (p.card || p.from < p.to));
        self.pieces.sort_by_key(|p| p.from);
        self.from = self.from.max(0);
        self.to = self.to.min(self.length());
        let good = !self.file.is_empty() && !self.file.contains(['/', '\\', '\0']) && !self.file.starts_with('.');
        good && self.to - self.from >= Self::LEAST
    }

    /// How long its file is.
    fn length(&self) -> i64 {
        self.pieces.iter().map(|p| p.to).max().unwrap_or(0)
    }

    /// Where this part of the file is heard in the video, one after the other.
    fn places(&self, take: usize, used: &Range<i64>, cuts: &Cuts) -> Vec<Voiced> {
        let mut all: Vec<Voiced> = vec![];
        for (i, c) in cuts.clips().iter().enumerate() {
            let at = cuts.place(i);
            if c.is_card() {
                let (gap, nth) = (gap(cuts, i), cuts.clips()[..i].iter().rev().take_while(|c| c.is_card()).count());
                let Some(p) = self.pieces.iter().filter(|p| p.card && p.start <= gap.end && p.end >= gap.start).nth(nth) else { continue };
                let from = p.from.max(used.start);
                let start = at.start + from - p.from;
                let place = start..(start + p.to.min(used.end) - from).min(at.end);
                all.push(Voiced { take, place, from, speed: 1.0, recording: None, follows: false, smooth: false });
                continue;
            }
            for p in self.pieces.iter().filter(|p| !p.card && p.start < c.end && p.end > c.start) {
                let mut r = c.start.max(p.start)..c.end.min(p.end);
                let mut from = over(r.start, &p.recording(), &p.file());
                if from < used.start {
                    (from, r.start) = (used.start, over(used.start, &p.file(), &p.recording()));
                }
                if over(r.end, &p.recording(), &p.file()) > used.end {
                    r.end = over(used.end, &p.file(), &p.recording());
                }
                if r.is_empty() {
                    continue;
                }
                let speed = (p.to - p.from) as f64 / (p.end - p.start) as f64 * f64::from(c.speed);
                let speed = if (speed - 1.0).abs() < 1e-4 { 1.0 } else { speed };
                all.push(Voiced { take, place: cuts.video_in(i, r.start)..cuts.video_in(i, r.end), from, speed, recording: Some(r), follows: false, smooth: false });
            }
        }
        all.retain(|v| !v.place.is_empty());
        all
    }

    /// From when to when it is heard in the video. Empty if all of it was cut out.
    pub fn place(&self, cuts: &Cuts) -> Range<i64> {
        let all = self.places(0, &(self.from..self.to), cuts);
        all.first().map_or(0..0, |a| a.place.start..all[all.len() - 1].place.end)
    }

    /// As far as it could go, because so much was spoken.
    fn whole(&self, cuts: &Cuts) -> Vec<Voiced> {
        self.places(0, &(0..self.length()), cuts)
    }

    /// Uses only what is heard here in the video.
    pub fn put(&mut self, place: &Range<i64>, cuts: &Cuts) {
        let all = self.whole(cuts);
        let old = self.place(cuts);
        // An end that stays keeps also what was cut out beside it.
        if place.start != old.start
            && let Some(v) = all.iter().find(|v| v.place.end > place.start)
        {
            self.from = v.at(place.start.max(v.place.start));
        }
        if place.end != old.end
            && let Some(v) = all.iter().rfind(|v| v.place.start < place.end)
        {
            self.to = v.at(place.end.min(v.place.end));
        }
    }

    /// What is left of it when something else is heard there.
    fn without(&self, there: &Range<i64>, cuts: &Cuts) -> Vec<Self> {
        let all = self.places(0, &(self.from..self.to), cuts);
        if !all.iter().any(|v| v.place.start < there.end && v.place.end > there.start) {
            return vec![self.clone()];
        }
        let before = all.iter().rfind(|v| v.place.start < there.start).map(|v| Self { to: v.at(v.place.end.min(there.start)), ..self.clone() });
        let after = all.iter().find(|v| v.place.end > there.end).map(|v| Self { from: v.at(v.place.start.max(there.end)), ..self.clone() });
        before.into_iter().chain(after).filter(|t| t.to - t.from >= Self::LEAST).collect()
    }
}

/// What was cut out around a title card.
fn gap(cuts: &Cuts, i: usize) -> Range<i64> {
    let after = cuts.clips()[i..].iter().position(|c| !c.is_card()).map_or(cuts.clips().len(), |k| i + k);
    cuts.clips()[i].start..cuts.missing(after).end.max(cuts.clips()[i].start)
}

/// Where all takes are heard, one after the other. Two are never heard at once.
pub fn voiced(takes: &[Take], cuts: &Cuts) -> Vec<Voiced> {
    let mut all: Vec<Voiced> = takes.iter().enumerate().flat_map(|(i, t)| t.places(i, &(t.from..t.to), cuts)).collect();
    all.sort_by_key(|v| v.place.start);
    let mut good: Vec<Voiced> = vec![];
    for mut v in all {
        if let Some(b) = good.last() {
            if v.place.start < b.place.end {
                v.begin(b.place.end);
            }
            if v.place.is_empty() {
                continue;
            }
            v.follows = v.take == b.take && v.place.start - b.place.end <= NEAR;
            v.smooth = v.follows && v.speed == b.speed && (v.from - b.to()).abs() <= NEAR;
        }
        good.push(v);
    }
    good
}

impl Edit {
    /// A8. A new take is heard there from now on, instead of older ones. Returns its
    /// number.
    pub fn add_take(&mut self, take: Take, cuts: &Cuts) -> usize {
        let there = take.place(cuts);
        let new = take.file.clone();
        self.takes = self.takes.iter().flat_map(|t| t.without(&there, cuts)).chain([take]).collect();
        self.takes.sort_by_key(|t| (t.pieces.first().map_or(0, |p| p.start) + t.from, t.from));
        self.takes.iter().position(|t| t.file == new).unwrap_or(0)
    }

    /// How far the ends of a take can be pulled in the video: as far as there was
    /// spoken, and up to its neighbours.
    pub fn take_room(&self, i: usize, cuts: &Cuts) -> Range<i64> {
        let (now, whole) = (self.takes[i].place(cuts), self.takes[i].whole(cuts));
        let mut room = whole.first().map_or(now.clone(), |a| a.place.start..whole[whole.len() - 1].place.end);
        for p in self.takes.iter().enumerate().filter(|t| t.0 != i).map(|t| t.1.place(cuts)).filter(|p| !p.is_empty()) {
            if p.end <= now.start {
                room.start = room.start.max(p.end);
            } else if p.start >= now.end {
                room.end = room.end.min(p.start);
            }
        }
        room
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Clip, Title};

    const S: i64 = 1_000_000_000;

    fn heard(takes: &[Take], cuts: &Cuts) -> Vec<(i64, i64, i64, f64)> {
        voiced(takes, cuts).into_iter().map(|v| (v.place.start / 1_000_000, v.place.end / 1_000_000, v.from / 1_000_000, v.speed)).collect()
    }

    fn take(name: &str, place: Range<i64>, cuts: &Cuts) -> Take {
        Take::new(name.into(), &(place.start * S..place.end * S), cuts)
    }

    fn card(length: i64) -> Clip {
        Title { length: length * S, ..Title::default() }.into()
    }

    #[test]
    fn a8_a_voice_stays_with_its_picture() {
        let whole = Cuts::new(&[], 20 * S);
        let t = [take("a", 4..10, &whole)];
        assert_eq!(heard(&t, &whole), [(4000, 10_000, 0, 1.0)]);
        // Two seconds in the middle go, and the rest is twice as fast.
        let cuts = Cuts::new(&[Clip::new(0, 6 * S, 1.0), Clip::new(8 * S, 20 * S, 2.0)], 20 * S);
        assert_eq!(heard(&t, &cuts), [(4000, 6000, 0, 1.0), (6000, 7000, 4000, 2.0)]);
        let v = voiced(&t, &cuts);
        assert_eq!((v[1].follows, v[1].smooth, v[1].recording.clone()), (true, false, Some(8 * S..10 * S)));
        // A cut alone changes nothing that one could hear.
        let mut split = whole.clone();
        assert!(split.cut(7 * S));
        assert!(voiced(&t, &split)[1].smooth);
        // All of it is gone, and it comes back with its picture.
        let gone = Cuts::new(&[Clip::new(11 * S, 20 * S, 1.0)], 20 * S);
        assert_eq!((heard(&t, &gone), t[0].place(&gone)), (vec![], 0..0));
    }

    #[test]
    fn a8_a_voice_over_a_fast_part_is_not_faster() {
        let cuts = Cuts::new(&[Clip::new(0, 4 * S, 1.0), Clip::new(4 * S, 20 * S, 8.0)], 20 * S);
        let t = [take("a", 3..6, &cuts)];
        assert_eq!(heard(&t, &cuts), [(3000, 4000, 0, 1.0), (4000, 6000, 1000, 1.0)]);
        assert!(voiced(&t, &cuts)[1].smooth);
        // At its usual speed again, the voice is slower.
        assert_eq!(heard(&t, &Cuts::new(&[], 20 * S))[1], (4000, 20_000, 1000, 0.125));
    }

    #[test]
    fn a8_a_voice_goes_on_over_title_cards() {
        let cuts = Cuts::new(&[card(2), Clip::new(0, 5 * S, 1.0), card(3), card(4), Clip::new(6 * S, 20 * S, 1.0)], 20 * S);
        // It begins in the middle of the second card of two.
        let t = [take("a", 11..16, &cuts)];
        assert_eq!(heard(&t, &cuts), [(11_000, 14_000, 0, 1.0), (14_000, 16_000, 3000, 1.0)]);
        assert!(voiced(&t, &cuts)[1].smooth && voiced(&t, &cuts)[0].recording.is_none());
        // The segment before the cards gets shorter, and then longer.
        for (end, first) in [(4 * S, 10_000), (6 * S, 12_000)] {
            let cuts = Cuts::new(&[card(2), Clip::new(0, end, 1.0), card(3), card(4), Clip::new(6 * S, 20 * S, 1.0)], 20 * S);
            assert_eq!(heard(&t, &cuts)[0], (first, first + 3000, 0, 1.0), "{end}");
        }
        // The card gets shorter: what was spoken there later is not heard.
        let short = Cuts::new(&[card(2), Clip::new(0, 5 * S, 1.0), card(3), card(2), Clip::new(6 * S, 20 * S, 1.0)], 20 * S);
        assert_eq!(heard(&t, &short), [(11_000, 12_000, 0, 1.0), (12_000, 14_000, 3000, 1.0)]);
        // Over the first card, and no card there any more.
        let t = [take("a", 0..4, &cuts)];
        assert_eq!(heard(&t, &Cuts::new(&[], 20 * S)), [(0, 2000, 2000, 1.0)]);
        // A new card in the middle of a voice: both wait.
        let t = [take("a", 4..10, &Cuts::new(&[], 20 * S))];
        let cuts = Cuts::new(&[Clip::new(0, 6 * S, 1.0), card(3), Clip::new(6 * S, 20 * S, 1.0)], 20 * S);
        assert_eq!(heard(&t, &cuts), [(4000, 6000, 0, 1.0), (9000, 13_000, 2000, 1.0)]);
        assert!(!voiced(&t, &cuts)[1].follows);
    }

    #[test]
    fn a8_a_new_voice_takes_the_place_of_older_ones() {
        let cuts = Cuts::new(&[Clip::new(0, 5 * S, 1.0), Clip::new(8 * S, 20 * S, 2.0)], 20 * S);
        let mut e = Edit::default();
        assert_eq!(e.add_take(take("a", 1..9, &cuts), &cuts), 0);
        assert_eq!(e.add_take(take("b", 4..6, &cuts), &cuts), 1);
        assert_eq!(heard(&e.takes, &cuts), [(1000, 4000, 0, 1.0), (4000, 5000, 0, 1.0), (5000, 6000, 1000, 1.0), (6000, 9000, 5000, 1.0)]);
        assert_eq!(e.takes.iter().map(|t| &*t.file).collect::<Vec<_>>(), ["a", "b", "a"]);
        // Over the end of one, and over all of another.
        assert_eq!(e.add_take(take("c", 3..7, &cuts), &cuts), 1);
        assert_eq!(heard(&e.takes, &cuts), [(1000, 3000, 0, 1.0), (3000, 5000, 0, 1.0), (5000, 7000, 2000, 1.0), (7000, 9000, 6000, 1.0)]);
        assert_eq!(e.takes.len(), 3);
        // One that is not in the video stays as it is.
        let gone = Cuts::new(&[Clip::new(18 * S, 20 * S, 1.0)], 20 * S);
        e.add_take(take("d", 0..2, &gone), &gone);
        assert_eq!(e.takes.len(), 4);
    }

    #[test]
    fn a8_its_ends_can_be_pulled_and_come_back() {
        let whole = Cuts::new(&[], 20 * S);
        let mut e = Edit::default();
        e.add_take(take("a", 4..10, &whole), &whole);
        e.add_take(take("b", 12..15, &whole), &whole);
        e.takes[0].put(&(5 * S..8 * S), &whole);
        assert_eq!((e.takes[0].from, e.takes[0].to, e.takes[0].place(&whole)), (S, 4 * S, 5 * S..8 * S));
        assert_eq!((e.take_room(0, &whole), e.take_room(1, &whole)), (4 * S..10 * S, 12 * S..15 * S));
        // Further than there was spoken.
        e.takes[0].put(&(0..20 * S), &whole);
        assert_eq!(e.takes[0].place(&whole), 4 * S..10 * S);
        // Only up to the next one.
        e.add_take(take("c", 6..9, &whole), &whole);
        assert_eq!(e.take_room(0, &whole), 4 * S..6 * S);
        assert_eq!(e.take_room(2, &whole), 9 * S..10 * S);
        // What is cut out just now stays, if the end beside it does.
        let cuts = Cuts::new(&[Clip::new(0, 13 * S, 1.0)], 20 * S);
        let mut b = take("b", 12..15, &whole);
        b.put(&(12 * S + S / 2..13 * S), &cuts);
        assert_eq!(b.place(&whole), 12 * S + S / 2..15 * S);
    }

    #[test]
    fn a8_a_broken_file_does_no_harm() {
        let whole = Cuts::new(&[], 20 * S);
        let good = take("a.wav", 4..10, &whole);
        let ok = |f: &dyn Fn(&mut Take)| {
            let mut t = good.clone();
            f(&mut t);
            t.repair()
        };
        assert!(ok(&|_| {}));
        for bad in ["", "../a.wav", "a/b", ".wav", "a\\b", "a\0"] {
            assert!(!ok(&|t| t.file = bad.into()), "{bad}");
        }
        assert!(!ok(&|t| t.pieces.clear()) && !ok(&|t| t.pieces[0].end = i64::MAX) && !ok(&|t| t.from = 9 * S));
        let mut t = Take { volume: f32::NAN, from: -5, to: i64::MAX, ..good.clone() };
        assert!(t.repair());
        assert_eq!(t, good);
    }
}
