//! E1, E2, E20. Which parts of a recording the video keeps, how fast they run,
//! and the title cards between them.
//!
//! There are three kinds of time. Recording time counts without the pauses and
//! never changes. Video time is what the viewer sees after all cuts. Running
//! time is video time that stands still while a title card shows: the video time
//! of the same cuts without any cards. Whatever moves by itself, such as the
//! camera, goes by that one, so a card changes nothing about it.

use crate::Title;
use crate::sound::volume;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::ops::Range;

/// A part of the recording, in recording time, or a title card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub start: i64,
    pub end: i64,
    #[serde(default = "normal")]
    pub speed: f32,
    /// A1. How loud this part is. 1.0 is as loud as the others.
    #[serde(default = "normal")]
    pub volume: f32,
    /// E20. There is nothing of the recording in a card. It lies where the
    /// segment before it ends, so what was cut out there comes after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Title>,
}

fn normal() -> f32 {
    1.0
}

/// The shortest part, in recording time.
pub const LEAST: i64 = 100_000_000;
pub const SPEEDS: std::ops::RangeInclusive<f32> = 0.5..=8.0;

impl Clip {
    pub fn new(start: i64, end: i64, speed: f32) -> Self {
        Self { start, end, speed, volume: 1.0, title: None }
    }

    pub fn is_card(&self) -> bool {
        self.title.is_some()
    }

    /// How long it is in the video.
    pub fn length(&self) -> i64 {
        match &self.title {
            Some(t) => t.length,
            None if self.speed == 1.0 => self.end - self.start,
            None => ((self.end - self.start) as f64 / f64::from(self.speed)).round() as i64,
        }
    }
}

impl From<Title> for Clip {
    fn from(title: Title) -> Self {
        Self { title: Some(title), ..Self::new(0, 0, 1.0) }
    }
}

/// The parts of one recording in order, without overlaps, and the cards between
/// them. At least one is not a card.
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
            if let Some(mut t) = c.title.clone() {
                t.repair();
                good.push(t.into());
                continue;
            }
            let c = Clip { volume: volume(c.volume), ..Clip::new(c.start.clamp(from, whole), c.end.min(whole), speed(c.speed)) };
            if c.end - c.start >= LEAST.min(whole) {
                from = c.end;
                good.push(c);
            }
        }
        if good.iter().all(Clip::is_card) {
            good.push(Clip::new(0, whole, 1.0));
        }
        let mut this = Self { clips: good, starts: vec![], whole };
        this.settle();
        this
    }

    /// Belongs to every change: puts the cards in their places, and counts where
    /// everything begins.
    fn settle(&mut self) {
        let (mut at, mut end) = (0, 0);
        self.starts.clear();
        self.starts.push(0);
        for c in &mut self.clips {
            if c.is_card() {
                (c.start, c.end) = (end, end);
            }
            end = c.end;
            at += c.length().max(1);
            self.starts.push(at);
        }
    }

    /// For `project.json`. Nothing when nothing was cut.
    pub fn to_clips(&self) -> Vec<Clip> {
        if self.clips == [Clip::new(0, self.whole, 1.0)] { vec![] } else { self.clips.clone() }
    }

    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// How many parts are not cards.
    pub fn segments(&self) -> usize {
        self.clips.iter().filter(|c| !c.is_card()).count()
    }

    /// Which segment or which card part `i` is, counted from 1, and how many of
    /// that kind there are.
    pub fn number(&self, i: usize) -> (usize, usize) {
        let same = |c: &&Clip| c.is_card() == self.clips[i].is_card();
        (self.clips[..=i].iter().filter(same).count(), self.clips.iter().filter(same).count())
    }

    /// Length of the video.
    pub fn length(&self) -> i64 {
        self.starts[self.clips.len()]
    }

    /// Where a part stands in the video.
    pub fn place(&self, i: usize) -> Range<i64> {
        self.starts[i]..self.starts[i + 1]
    }

    /// The part shown at a moment of the video.
    pub fn at(&self, t: i64) -> usize {
        self.starts[..self.clips.len()].partition_point(|s| *s <= t).max(1) - 1
    }

    /// E20. The card that shows at a moment of the video.
    pub fn card_at(&self, t: i64) -> Option<usize> {
        Some(self.at(t)).filter(|i| self.clips[*i].is_card())
    }

    /// The cards in a row that part `i` is one of. None for a segment.
    fn cards(&self, i: usize) -> Option<Range<usize>> {
        let from = self.clips[..=i].iter().rposition(|c| !c.is_card()).map_or(0, |k| k + 1);
        let to = self.clips[i..].iter().position(|c| !c.is_card()).map_or(self.clips.len(), |k| i + k);
        (from < to).then_some(from..to)
    }

    /// The segment whose picture shows at a moment of the video. Under cards, that
    /// is at first the one before them, and then the one after them.
    fn under(&self, t: i64) -> usize {
        let i = self.at(t);
        let Some(cards) = self.cards(i) else { return i };
        let first_half = t - self.starts[cards.start] < self.starts[cards.end] - t;
        if cards.end == self.clips.len() || cards.start > 0 && first_half { cards.start - 1 } else { cards.end }
    }

    /// From video time to recording time. During a card, it is the picture under
    /// it.
    pub fn recording(&self, t: i64) -> i64 {
        let (now, i) = (self.at(t), self.under(t));
        match i.cmp(&now) {
            Ordering::Less => self.clips[i].end - 1,
            Ordering::Equal => self.recording_in(i, t),
            Ordering::Greater => self.clips[i].start,
        }
    }

    /// Where the recording stops after what shows at a moment of the video,
    /// because something was cut out. No picture from there on may show.
    pub fn stops(&self, t: i64) -> i64 {
        let i = self.under(t);
        let end = self.clips[i].end;
        let goes_on = self.clips[i + 1..].iter().find(|c| !c.is_card()).is_some_and(|c| c.start == end);
        if goes_on { i64::MAX } else { end }
    }

    /// The same for something that starts there. During a card, that is where the
    /// recording goes on.
    pub fn recording_start(&self, t: i64) -> i64 {
        let i = self.at(t);
        self.cards(i).map_or_else(|| self.recording_in(i, t), |cards| self.after(&cards))
    }

    /// The same for something that ends there. At a join, that is where the part
    /// before it ends, and not where the next one starts.
    pub fn recording_end(&self, t: i64) -> i64 {
        let i = self.at((t - 1).max(0));
        self.cards(i).map_or_else(|| self.recording_in(i, t), |cards| self.before(&cards))
    }

    /// Where the recording stops for these cards, or goes on if they are first.
    fn before(&self, cards: &Range<usize>) -> i64 {
        cards.start.checked_sub(1).map_or_else(|| self.clips[cards.end].start, |i| self.clips[i].end)
    }

    fn after(&self, cards: &Range<usize>) -> i64 {
        self.clips.get(cards.end).map_or_else(|| self.before(cards), |c| c.start)
    }

    fn recording_in(&self, i: usize, t: i64) -> i64 {
        let c = &self.clips[i];
        let on = t - self.starts[i];
        let on = if c.speed == 1.0 { on } else { (on as f64 * f64::from(c.speed)).round() as i64 };
        (c.start + on).clamp(c.start, c.end)
    }

    /// From recording time to video time. None for what was cut out.
    pub fn video(&self, t: i64) -> Option<i64> {
        let i = self.clips[..self.clips.partition_point(|c| c.start <= t)].iter().rposition(|c| !c.is_card())?;
        let last = self.clips[i + 1..].iter().all(Clip::is_card);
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

    /// The same for something that ends there, so it is over before a card that
    /// lies at the join.
    pub fn nearest_end(&self, t: i64) -> i64 {
        self.clips[..self.clips.partition_point(|c| c.start < t)].iter().rposition(|c| !c.is_card()).map_or(0, |i| self.video_in(i, t))
    }

    /// The same cuts without the cards. Its video time is our running time.
    pub fn running(&self) -> Self {
        let mut this = Self { clips: self.clips.iter().filter(|c| !c.is_card()).cloned().collect(), starts: vec![], whole: self.whole };
        this.settle();
        this
    }

    /// From video time to running time.
    pub fn run(&self, t: i64) -> i64 {
        let i = self.at(t);
        let here = if self.clips[i].is_card() { t - self.starts[i] } else { 0 };
        t - here - self.waited(i)
    }

    /// The same for the picture that is under a card.
    pub fn run_under(&self, t: i64) -> i64 {
        // Far enough away from the join to be before it at any speed.
        const BEFORE: i64 = 1000;
        let run = self.run(t);
        if self.under(t) < self.at(t) { (run - BEFORE).max(0) } else { run }
    }

    /// Back to video time, for something that starts there: after a card.
    pub fn wait(&self, run: i64) -> i64 {
        run + self.waits().take_while(|(place, waited)| place.start - waited <= run).last().map_or(0, |w| w.1)
    }

    /// And for something that ends there: before a card.
    pub fn wait_end(&self, run: i64) -> i64 {
        run + self.waits().find(|(place, waited)| place.end - waited >= run).map_or_else(|| self.waited(self.clips.len()), |w| w.1)
    }

    /// From when to when something shows, in running time. There, title cards take
    /// no time, so nothing is in its way.
    pub fn run_of(&self, place: &Range<i64>) -> Range<i64> {
        self.run(place.start)..self.run(place.end)
    }

    /// Back to video time.
    pub fn place_of(&self, run: &Range<i64>) -> Range<i64> {
        self.wait(run.start)..self.wait_end(run.end)
    }

    /// Where a moment of the video is after a change of the cuts: the same one of
    /// the recording, or of the same card as long as that is there.
    pub fn follow(&self, old: &Self, t: i64) -> i64 {
        let Some(i) = old.card_at(t) else { return self.nearest(old.recording(t)) };
        let cards = |c: &Self| (0..c.clips.len()).filter(|k| c.clips[*k].is_card()).collect::<Vec<_>>();
        let now = cards(self);
        let same = if now.len() == cards(old).len() { now.get(old.number(i).0 - 1).copied() } else { now.into_iter().find(|k| self.clips[*k] == old.clips[i]) };
        same.map_or_else(|| self.nearest(old.recording_start(t)), |k| (self.starts[k] + t - old.starts[i]).min(self.starts[k + 1] - 1))
    }

    /// Where each segment stands in the video, and how long the cards before it
    /// take.
    fn waits(&self) -> impl Iterator<Item = (Range<i64>, i64)> {
        let mut waited = 0;
        self.clips.iter().enumerate().filter_map(move |(i, c)| {
            if c.is_card() {
                waited += c.length();
            }
            (!c.is_card()).then(|| (self.place(i), waited))
        })
    }

    /// How long all cards before part `i` take.
    fn waited(&self, i: usize) -> i64 {
        self.clips[..i].iter().filter(|c| c.is_card()).map(Clip::length).sum()
    }

    /// Whether only the look of cards is different, or how loud something is.
    pub fn same_times(&self, other: &Self) -> bool {
        let times = |c: &Clip| (c.start, c.end, c.speed, c.is_card());
        self.starts == other.starts && self.clips.iter().map(times).eq(other.clips.iter().map(times))
    }

    /// Recording time that is missing before part `i`, or after the last one.
    pub fn missing(&self, i: usize) -> Range<i64> {
        let from = i.checked_sub(1).map_or(0, |i| self.clips[i].end);
        from..self.clips.get(i).map_or(self.whole, |c| c.start)
    }

    /// How far the ends of a segment can be pulled.
    pub fn room(&self, i: usize) -> Range<i64> {
        self.missing(i).start..self.clips[i + 1..].iter().find(|c| !c.is_card()).map_or(self.whole, |c| c.start)
    }

    /// Whether the recording simply goes on from part `i - 1` to part `i`.
    pub fn is_smooth(&self, i: usize) -> bool {
        i > 0 && i < self.clips.len() && self.are_one(&self.clips[i - 1], &self.clips[i])
    }

    fn are_one(&self, a: &Clip, b: &Clip) -> bool {
        !a.is_card() && !b.is_card() && a.end == b.start && a.speed == b.speed
    }

    /// Splits the segment under a moment of the video. False too close to an end,
    /// and in a card.
    pub fn cut(&mut self, t: i64) -> bool {
        let i = self.at(t);
        self.split(i, self.recording_in(i, t))
    }

    /// The same at a moment of the recording, if that was not cut out.
    pub fn cut_there(&mut self, t: i64) -> bool {
        let i = self.clips.partition_point(|c| c.start <= t);
        i > 0 && t < self.clips[i - 1].end && self.split(i - 1, t)
    }

    fn split(&mut self, i: usize, at: i64) -> bool {
        let c = &mut self.clips[i];
        if at - c.start < LEAST || c.end - at < LEAST {
            return false;
        }
        let after = Clip { start: at, ..c.clone() };
        c.end = at;
        self.clips.insert(i + 1, after);
        self.settle();
        true
    }

    /// Takes a part out, and everything after it moves up. The last segment
    /// stays.
    pub fn remove(&mut self, i: usize) -> bool {
        self.remove_all(&[i])
    }

    /// Takes several out at once. False if no segment were left: then all stay.
    pub fn remove_all(&mut self, which: &[usize]) -> bool {
        let goes = |i: &usize| which.contains(i);
        if which.is_empty() || which.iter().any(|i| *i >= self.clips.len()) || (0..self.clips.len()).filter(|i| !self.clips[*i].is_card()).all(|i| goes(&i)) {
            return false;
        }
        let mut left: Vec<Clip> = vec![];
        // A card that had cut a segment in two has gone since the last part.
        let mut whole_again = false;
        for (i, mut c) in std::mem::take(&mut self.clips).into_iter().enumerate() {
            if goes(&i) {
                whole_again |= c.title.is_some_and(|t| t.cut);
                continue;
            }
            match (left.last_mut(), &mut c.title) {
                // The next card takes over that it was cut here.
                (_, Some(t)) => t.cut |= std::mem::take(&mut whole_again),
                (Some(Clip { title: Some(t), .. }), None) => t.cut |= std::mem::take(&mut whole_again),
                (Some(before), None) if std::mem::take(&mut whole_again) && before.end == c.start && (before.speed, before.volume) == (c.speed, c.volume) => {
                    before.end = c.end;
                    continue;
                }
                _ => whole_again = false,
            }
            left.push(c);
        }
        self.clips = left;
        self.settle();
        true
    }

    /// Puts back what is missing before part `i`, as a part of its own.
    pub fn bring_back(&mut self, i: usize) -> bool {
        let gap = self.missing(i);
        if gap.is_empty() {
            return false;
        }
        if gap.end - gap.start >= LEAST {
            self.clips.insert(i, Clip::new(gap.start, gap.end, 1.0));
        } else if let Some(before) = i.checked_sub(1).filter(|k| i == self.clips.len() || !self.clips[*k].is_card()) {
            // Too short for one, so its neighbour takes it.
            let before = self.clips[..=before].iter().rposition(|c| !c.is_card()).unwrap_or(0);
            self.clips[before].end = gap.end;
        } else {
            self.clips[i].start = gap.start;
        }
        self.settle();
        true
    }

    pub fn set_speed(&mut self, i: usize, to: f32) {
        if !self.clips[i].is_card() {
            self.clips[i].speed = speed(to);
            self.settle();
        }
    }

    /// A1. A card has no sound.
    pub fn set_volume(&mut self, i: usize, to: f32) {
        if !self.clips[i].is_card() {
            self.clips[i].volume = volume(to);
        }
    }

    /// Moves the start of a segment to a moment of the recording, as far as its
    /// neighbour allows.
    pub fn set_start(&mut self, i: usize, t: i64) {
        let (least, most) = (self.room(i).start, self.clips[i].end - LEAST.min(self.whole));
        self.clips[i].start = t.clamp(least.min(most), most);
        self.settle();
    }

    pub fn set_end(&mut self, i: usize, t: i64) {
        let (least, most) = (self.clips[i].start + LEAST.min(self.whole), self.room(i).end);
        self.clips[i].end = t.clamp(least, most.max(least));
        self.settle();
    }

    /// E20. Puts a card at a moment of the video and gives its number. The
    /// segment there is cut in two, or the card goes to the end that is close.
    pub fn add_title(&mut self, t: i64, title: Title) -> usize {
        let i = self.at(t);
        let late = t - self.starts[i] >= self.starts[i + 1] - t;
        let cut = self.cut(t);
        let i = i + usize::from(cut || late);
        self.clips.insert(i, Title { cut, ..title }.into());
        self.settle();
        i
    }

    /// Takes a card to another moment of the video, counted with the card where
    /// it was. Gives its new number.
    pub fn move_title(&mut self, i: usize, t: i64) -> usize {
        let was = self.place(i);
        let Some(title) = self.clips[i].title.clone().filter(|_| !was.contains(&t)) else { return i };
        self.remove(i);
        self.add_title(if t < was.end { t } else { t - (was.end - was.start) }, title)
    }

    /// How a card looks, and how long it shows.
    pub fn set_title(&mut self, i: usize, mut title: Title) {
        if let Some(t) = &mut self.clips[i].title {
            title.repair();
            title.cut = t.cut;
            *t = title;
            self.settle();
        }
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
        Clip::new(start * S, end * S, speed)
    }

    fn card(seconds: i64) -> Title {
        Title { length: seconds * S, ..Title::default() }
    }

    /// A small generator of our own keeps the tests the same every time.
    fn random(mut seed: u64) -> impl FnMut(i64) -> i64 {
        move |most| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most.max(1)
        }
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
        assert_eq!([c.stops(5 * S), c.stops(10 * S - 1), c.stops(10 * S)], [10 * S, 10 * S, 30 * S]);
        assert_eq!(Cuts::new(&[clip(0, 10, 1.0), clip(10, 12, 2.0), clip(15, 20, 1.0)], 30 * S).stops(5 * S), i64::MAX, "it only gets faster");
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
    fn e1_several_go_at_once() {
        let all: Vec<Clip> = (0..6).map(|i| clip(i * 5, i * 5 + 5, 1.0)).collect();
        let mut c = Cuts::new(&all, 30 * S);
        assert!(!c.remove_all(&[0, 1, 2, 3, 4, 5]) && !c.remove_all(&[]) && !c.remove_all(&[1, 6]));
        assert!(c.remove_all(&[4, 0, 1]));
        assert_eq!(c.clips(), [clip(10, 15, 1.0), clip(15, 20, 1.0), clip(25, 30, 1.0)]);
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
    fn a1_a_segment_keeps_its_loudness() {
        let mut c = Cuts::new(&[Clip { volume: 0.5, ..clip(0, 30, 1.0) }], 30 * S);
        assert_eq!(c.to_clips().len(), 1, "it is not as it was recorded");
        assert!(c.cut(10 * S) && c.clips().iter().all(|c| c.volume == 0.5));
        let same = c.clone();
        c.set_volume(1, 9.0);
        assert_eq!((c.clips()[0].volume, c.clips()[1].volume), (0.5, 2.0));
        assert!(c.same_times(&same) && c != same && c.is_smooth(1), "the picture simply goes on");
        c.set_volume(1, f32::NAN);
        assert_eq!(c.clips()[1].volume, 1.0);
        // What a card had cut in two becomes one again, unless one of them was
        // made louder meanwhile.
        for (loud, parts) in [(1.0, 1), (0.3, 2)] {
            let mut c = Cuts::new(&[], 30 * S);
            let i = c.add_title(10 * S, card(2));
            c.set_volume(i, 0.0);
            assert_eq!(c.clips()[i].volume, 1.0, "a card has no sound");
            c.set_volume(i + 1, loud);
            assert!(c.remove(i));
            assert_eq!(c.clips().len(), parts);
        }
    }

    #[test]
    fn e20_the_video_waits_while_a_card_shows() {
        let was = Cuts::new(&[clip(0, 10, 1.0), clip(15, 30, 1.0)], 30 * S);
        // In a segment, which is cut for it.
        let mut c = was.clone();
        assert_eq!(c.add_title(4 * S, card(3)), 1);
        assert_eq!((c.length(), c.place(1), c.place(2), c.segments()), (28 * S, 4 * S..7 * S, 7 * S..13 * S, 3));
        assert_eq!([c.number(0), c.number(1), c.number(3)], [(1, 3), (1, 1), (3, 3)]);
        assert_eq!([4 * S - 1, 4 * S, 7 * S - 1, 7 * S].map(|t| c.card_at(t)), [None, Some(1), Some(1), None]);
        // Under it is first the picture before, and then the one after.
        assert_eq!([4 * S - 5, 4 * S, 5 * S, 6 * S, 7 * S, 8 * S].map(|t| c.recording(t)), [4 * S - 5, 4 * S - 1, 4 * S - 1, 4 * S, 4 * S, 5 * S]);
        assert_eq!((c.video(4 * S - 1), c.video(4 * S), c.nearest(4 * S), c.nearest_end(4 * S)), (Some(4 * S - 1), Some(7 * S), 7 * S, 4 * S));
        for t in [4 * S + 1, 5 * S, 6 * S, 7 * S - 1] {
            assert_eq!((c.recording_start(t), c.recording_end(t), c.run(t)), (4 * S, 4 * S, 4 * S));
            assert!(!c.clone().cut(t), "there is nothing to cut in a card");
        }
        assert!(!c.is_smooth(1) && !c.is_smooth(2) && c.missing(1).is_empty() && c.missing(2).is_empty());
        let same = c.clone();
        c.set_speed(1, 2.0);
        assert_eq!(c, same, "it has no speed");
        assert!(c.remove(1) && c == was, "the segment is whole again");

        // Where something was cut out, the card comes before the missing part.
        assert_eq!((c.add_title(10 * S, card(2)), c.place(1), c.missing(1), c.missing(2)), (1, 10 * S..12 * S, 10 * S..10 * S, 10 * S..15 * S));
        assert_eq!(([9 * S, 10 * S, 11 * S].map(|t| c.stops(t)), same.stops(4 * S)), ([10 * S, 10 * S, 30 * S], i64::MAX));
        assert_eq!([c.recording(10 * S), c.recording(12 * S - 1), c.recording_start(11 * S), c.recording_end(11 * S)], [10 * S - 1, 15 * S, 15 * S, 10 * S]);
        assert_eq!((c.video(12 * S), c.nearest(12 * S), c.nearest_end(12 * S)), (None, 12 * S, 10 * S));
        // The segment before gets longer, and the card goes along.
        c.set_end(0, 13 * S);
        assert_eq!((c.place(1), c.missing(2)), (13 * S..15 * S, 13 * S..15 * S));
        c.set_end(0, 99 * S);
        assert_eq!((c.room(0), c.room(2), c.missing(2)), (0..15 * S, 15 * S..30 * S, 15 * S..15 * S));
        c.set_start(2, 20 * S);
        assert!(c.bring_back(2));
        assert_eq!(c.clips().iter().map(|c| (c.start / S, c.end / S, c.is_card())).collect::<Vec<_>>(), [(0, 15, false), (15, 15, true), (15, 20, false), (20, 30, false)]);
        assert!(c.remove(1) && c.segments() == 3, "someone else has cut here, so it stays cut");

        // Before everything and after everything.
        let mut c = was.clone();
        assert_eq!((c.add_title(0, card(1)), c.add_title(99 * S, card(2))), (0, 3));
        assert_eq!((c.length(), c.video(0), c.video(30 * S), c.run(28 * S)), (28 * S, Some(S), Some(26 * S), 25 * S));
        assert_eq!([0, S - 1, S, 26 * S - 1, 26 * S, 28 * S].map(|t| c.recording(t)), [0, 0, 0, 30 * S - 1, 30 * S - 1, 30 * S - 1]);
        assert_eq!((c.recording_end(0), c.recording_end(S / 2), c.recording_start(27 * S)), (0, 0, 30 * S), "nothing can start or end in there");
        assert!(c.remove_all(&[1, 3]) && !c.remove(1), "cards alone are no video");
        assert_eq!(Cuts::new(&[card(1).into()], 30 * S).segments(), 1);
    }

    #[test]
    fn e20_several_cards_in_a_row_are_like_one() {
        let was = Cuts::new(&[], 30 * S);
        let mut c = was.clone();
        let first = c.add_title(10 * S, card(4));
        assert_eq!(c.add_title(10 * S + 1, card(2)), first, "in its first half, so before it");
        assert_eq!(c.add_title(15 * S, card(8)), first + 2, "and after it");
        assert_eq!((c.place(1), c.place(2), c.place(3)), (10 * S..12 * S, 12 * S..16 * S, 16 * S..24 * S));
        // All three together have one first half.
        assert_eq!([16 * S, 17 * S - 1, 17 * S, 23 * S].map(|t| c.recording(t)), [10 * S - 1, 10 * S - 1, 10 * S, 10 * S]);
        assert_eq!([12 * S, 17 * S - 1, 17 * S, 24 * S].map(|t| c.run_under(t)), [10 * S - 1000, 10 * S - 1000, 10 * S, 10 * S]);
        assert_eq!((c.wait(10 * S), c.wait_end(10 * S), c.wait(10 * S - 1), c.wait_end(10 * S + 1)), (24 * S, 10 * S, 10 * S - 1, 24 * S + 1));
        // In any order: the last one that goes makes the segment whole again.
        for order in [[1, 1, 1], [2, 1, 1], [3, 2, 1], [2, 2, 1], [3, 1, 1], [1, 2, 1]] {
            let mut c = c.clone();
            assert!(order.iter().all(|i| c.remove(*i)) && c == was, "{order:?}");
        }
        assert!(c.clone().remove_all(&[1, 2, 3]));
        // One half goes together with the cards, so there is nothing to join.
        for (gone, left) in [(vec![0, 1, 2, 3], (10, 30)), (vec![3, 2, 4, 1], (0, 10))] {
            let mut c = c.clone();
            assert!(c.remove_all(&gone));
            assert_eq!(c.clips(), [clip(left.0, left.1, 1.0)]);
        }
        // Two halves that no longer run alike stay two.
        c.set_speed(4, 2.0);
        assert!(c.remove_all(&[1, 2, 3]) && c.segments() == 2);
    }

    #[test]
    fn e20_a_card_goes_to_another_place() {
        let was = Cuts::new(&[clip(0, 10, 1.0), clip(10, 20, 2.0), clip(20, 30, 1.0)], 30 * S);
        let mut c = was.clone();
        let i = c.add_title(5 * S, card(3));
        let here = c.clone();
        for t in [5 * S, 6 * S, 8 * S - 1, 8 * S, 5 * S - 1] {
            assert_eq!(c.move_title(i, t), i);
            assert_eq!(c.place(i).start, if t == 5 * S - 1 { t } else { 5 * S }, "{t}");
            c = here.clone();
        }
        // Counted in the video that the user sees, with the card in it.
        let i = c.move_title(i, 15 * S + S / 2);
        assert_eq!((i, c.place(i)), (2, 12 * S + S / 2..15 * S + S / 2));
        assert_eq!((c.clips()[0].clone(), c.clips()[1].clone()), (clip(0, 10, 1.0), clip(10, 15, 2.0)));
        let i = c.move_title(i, 18 * S);
        assert_eq!((i, c.place(i).start, c.segments()), (2, 15 * S, 3), "the segment behind it is whole again, and a join needs no cut");
        assert!(c.remove(i) && c == was);
    }

    #[test]
    fn e20_the_white_line_stays_where_it_was() {
        let was = Cuts::new(&[clip(0, 10, 1.0), clip(12, 30, 2.0)], 30 * S);
        let mut one = was.clone();
        let i = one.add_title(4 * S, card(3));
        assert_eq!([S, 4 * S - 1, 4 * S, 9 * S].map(|t| one.follow(&was, t)), [S, 4 * S - 1, 7 * S, 12 * S], "a card comes in before the rest");
        // On the card, at the same moment of it as long as it has that.
        let change = |of: &Cuts, how: &dyn Fn(&mut Cuts)| { let mut c = of.clone(); how(&mut c); c };
        let at = |c: &Cuts, t: i64| c.follow(&one, t);
        assert_eq!(at(&change(&one, &|c| c.set_title(i, card(5))), 6 * S), 6 * S);
        assert_eq!(at(&change(&one, &|c| c.set_title(i, card(1))), 6 * S), 5 * S - 1);
        assert_eq!(at(&change(&one, &|c| c.set_speed(0, 2.0)), 6 * S), 4 * S);
        assert_eq!(at(&change(&one, &|c| c.set_start(0, 3 * S)), 5 * S), 2 * S);
        assert_eq!(at(&change(&one, &|c| { c.remove(i); }), 5 * S), 4 * S, "without it, where the recording goes on");
        // With more than one.
        let mut two = one.clone();
        let k = two.add_title(20 * S, card(2));
        assert_eq!((two.follow(&one, 5 * S), one.follow(&two, 5 * S)), (5 * S, 5 * S));
        assert_eq!(one.follow(&two, two.place(k).start + S), 20 * S);
        let moved = change(&two, &|c| { c.move_title(i, 9 * S); });
        assert_eq!(moved.follow(&two, 5 * S), 7 * S);
    }

    #[test]
    fn e20_a_thousand_cards_leave_everything_on_its_moment() {
        for seed in 0..6 {
            let mut random = random(seed);
            let mut c = Cuts::new(&[], 600 * S);
            for _ in 0..random(12) {
                c.cut(random(c.length()));
                let i = random(c.clips().len() as i64) as usize;
                c.set_speed(i, [0.5, 1.0, 1.0, 3.0][random(4) as usize]);
                if random(4) == 0 {
                    c.remove(i);
                }
            }
            let was = c.clone();
            // Zooms, clicks, markers and all else are moments of the recording.
            let moments: Vec<i64> = (0..60).map(|_| random(600 * S)).collect();
            let runs: Vec<i64> = (0..60).map(|_| random(was.length())).collect();
            for n in 0..1000 {
                let cards: Vec<usize> = (0..c.clips().len()).filter(|i| c.clips()[*i].is_card()).collect();
                let one = cards.get(random(cards.len() as i64) as usize);
                match (random(5), one) {
                    (0, Some(i)) => assert!(c.remove(*i)),
                    (1, Some(i)) => {
                        c.move_title(*i, random(c.length() + S));
                    }
                    (2, Some(i)) => c.set_title(*i, card(random(9))),
                    _ if cards.len() < 60 => {
                        c.add_title(random(c.length() + S), card(1 + random(5)));
                    }
                    _ => {}
                }
                assert!(n % 100 > 0 || Cuts::new(&c.to_clips(), 600 * S) == c);
                // Each cut can round a nanosecond away.
                let near = |a: i64, b: i64| (a - b).abs() <= 100;
                for t in &moments {
                    let v = c.video(*t);
                    assert_eq!(v.is_some(), was.video(*t).is_some());
                    if let (Some(v), Some(before)) = (v, was.video(*t)) {
                        assert!(near(c.run(v), before) && near(c.recording(v), *t), "{t}");
                        assert!(near(c.wait(before), v) && near(c.wait_end(before), v) && near(c.nearest_end(*t), v), "{t}");
                    }
                    assert!(near(c.run(c.nearest(*t)), was.nearest(*t)) && near(c.run(c.nearest_end(*t)), was.nearest_end(*t)), "{t}");
                }
                for r in &runs {
                    assert!(near(c.run(c.wait(*r)), *r) && near(c.running().recording(*r), was.recording(*r)), "{r}");
                }
                // A bar passes over all of them, and is as long as before.
                for r in runs.chunks(2) {
                    let r = r[0].min(r[1])..r[0].max(r[1]);
                    let place = c.place_of(&r);
                    assert!(c.run_of(&place) == r && c.place_of(&c.run_of(&place)) == place, "{r:?} {place:?}");
                    assert!(c.card_at(place.start).is_none() && c.card_at(place.end - 1).is_none(), "{place:?}");
                }
            }
            while let Some(i) = c.clips().iter().rposition(Clip::is_card) {
                assert!(c.remove(i));
            }
            assert_eq!(c, was);
        }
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
    fn e20_a_tiny_hole_beside_a_card_goes_to_a_segment() {
        let near = LEAST / 2;
        let ends = |c: &Cuts| c.clips().iter().filter(|c| !c.is_card()).map(|c| (c.start, c.end)).collect::<Vec<_>>();
        let mut c = Cuts::new(&[Clip::new(near, 5 * S, 1.0), card(1).into(), Clip::new(5 * S + near, 9 * S - near, 1.0), card(1).into()], 9 * S);
        assert!(c.bring_back(4));
        assert_eq!(ends(&c), [(near, 5 * S), (5 * S + near, 9 * S)]);
        assert!(c.bring_back(2) && c.bring_back(0));
        assert_eq!((ends(&c), c.clips()[1].start, c.clips()[3].start), (vec![(0, 5 * S), (5 * S, 9 * S)], 5 * S, 9 * S));
        assert!(!(0..=4).any(|i| c.bring_back(i)));
    }

    #[test]
    fn damaged_files_give_something_usable() {
        let bad = [clip(5, 3, 1.0), clip(-4, 6, f32::NAN), clip(2, 9, 0.0), clip(40, 50, 1.0)];
        let c = Cuts::new(&bad, 30 * S);
        assert_eq!(c.clips(), [clip(0, 6, 1.0), clip(6, 9, 0.5)]);
        assert_eq!(Cuts::new(&bad[..1], 30 * S), Cuts::new(&[], 30 * S));
        assert_eq!(Cuts::new(&[], 0).length(), 1);
        // A card has no times of its own, and no strange length.
        let lost = Clip { start: 99, end: -7, speed: 0.1, volume: 7.0, title: Some(card(-5)) };
        let c = Cuts::new(&[lost.clone(), clip(2, 4, 1.0), lost], 30 * S);
        assert_eq!(c.clips().iter().map(|c| (c.start, c.end, c.speed)).collect::<Vec<_>>(), [(0, 0, 1.0), (2 * S, 4 * S, 1.0), (4 * S, 4 * S, 1.0)]);
        assert_eq!(c.length(), 2 * S + 2 * Title::LENGTHS.start());
    }

    #[test]
    fn both_directions_agree_after_random_changes() {
        let mut random = random(7);
        for round in 0..200 {
            let mut c = Cuts::new(&[], 60 * S);
            for _ in 0..12 {
                let i = random(c.clips().len() as i64) as usize;
                match random(if round % 2 == 0 { 6 } else { 8 }) {
                    0 | 1 => drop(c.cut(random(c.length()))),
                    2 => drop(c.remove(i)),
                    3 => c.set_speed(i, [0.5, 1.0, 1.5, 2.0, 8.0][random(5) as usize]),
                    4 if !c.clips()[i].is_card() => c.set_start(i, random(60 * S)),
                    5 if !c.clips()[i].is_card() => c.set_end(i, random(60 * S)),
                    6 => drop(c.bring_back(i)),
                    _ => drop(c.add_title(random(c.length()), card(1 + random(3)))),
                }
            }
            let mut last = -1;
            for t in (0..c.length()).step_by((c.length() / 97 + 1) as usize) {
                let r = c.recording(t);
                let waits = c.clips()[c.at(t)].is_card();
                assert!(r > last || waits && r >= last, "time never runs backwards");
                last = if waits { r - 1 } else { r };
                if let Some(v) = c.video(r).filter(|_| !waits) {
                    assert!((v - t).abs() <= 1, "{t} {v}");
                }
            }
            assert_eq!(Cuts::new(&c.to_clips(), 60 * S), c);
        }
    }
}
