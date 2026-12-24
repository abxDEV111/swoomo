//! A calm path for the pointer that still hits every click.

use crate::{SECOND, STEPS, around, steps, time_of};
use serde::{Deserialize, Serialize};

/// A recorded position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub t: i64,
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Smoothing {
    #[default]
    Smooth,
    Medium,
    Rapid,
    None,
}

impl Smoothing {
    /// How far the smoothing reaches to each side, in steps.
    fn reach(self) -> usize {
        let ms = match self {
            Self::Smooth => 90,
            Self::Medium => 50,
            Self::Rapid => 25,
            Self::None => 0,
        };
        (ms * STEPS / 1000) as usize
    }
}

/// Places closer in time than this are joined by a straight line. A longer gap
/// means that the pointer rested and then jumped.
const JOIN: i64 = 60_000_000;

/// Around a click, the path returns to the recorded one within this time.
const PULL: i64 = 250_000_000;

/// Movement within this many canvas pixels to each side is trembling.
const TREMBLE: f32 = 2.5;

/// The pointer fades out within this time, and is back this long before it
/// moves again.
const FADE: i64 = 300_000_000;
const RETURN: i64 = 160_000_000;

/// A time during which the pointer was visible without a break or a cut.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    /// In order. The pointer stays at the last one until `end`.
    pub places: Vec<Place>,
    pub end: i64,
    /// How fast this part of the recording runs. Its places are already in
    /// video time.
    pub speed: f32,
}

/// How to treat the recorded movement.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Manner {
    pub smoothing: Smoothing,
    /// C6. Leave out trembling. Without smoothing it does nothing.
    pub steady: bool,
    /// C4. Hide it after resting for this long.
    pub hide: Option<i64>,
}

/// The path of the pointer through the whole video.
pub struct Pointer {
    /// First and last moment of each stretch in which it can be seen.
    seen: Vec<(i64, i64)>,
    /// The first step of each stretch, and its places from there on. Kept
    /// apart, so that nothing slides across a cut.
    calm: Vec<(usize, Vec<[f32; 2]>)>,
    /// The recorded places of each stretch, when nothing is smoothed.
    exact: Option<Vec<Stretch>>,
    /// When it moved or clicked, and how long it may rest.
    busy: Option<(Vec<(i64, i64)>, i64)>,
}

impl Pointer {
    pub fn new(stretches: &[Stretch], clicks: &[i64], manner: Manner, length: i64) -> Self {
        let (mut seen, mut exact, mut paths) = (vec![], vec![], vec![]);
        let mut busy: Vec<(i64, i64)> = vec![];
        let mut before: Option<([f32; 2], i64)> = None;
        for part in stretches {
            let (Some(first), end) = (part.places.first(), part.end.min(length)) else { continue };
            if end <= first.t {
                continue;
            }
            seen.push((first.t, end));
            let from = (first.t.max(0) * STEPS / SECOND) as usize;
            let to = ((end * STEPS / SECOND) as usize + 2).min(steps(length));
            let near: Vec<i64> = clicks.iter().copied().filter(|t| (first.t..=end).contains(t)).collect();
            let sampled = || -> Vec<[f32; 2]> { (from..to).map(|s| part.at(time_of(s))).collect() };
            if manner.hide.is_some() {
                // It appears here, unless it goes on where it was.
                if before.is_none_or(|(p, t)| first.t - t > SECOND / STEPS || far(p, part.at(first.t))) {
                    busy.push((first.t, first.t));
                }
                let mut still = sampled();
                steady(&mut still, from, &[]);
                for i in (1..still.len()).filter(|i| still[*i] != still[i - 1]).map(|i| i - 1) {
                    let t = time_of(from + i);
                    match busy.last_mut() {
                        Some(b) if t - b.1 < 2 * SECOND / STEPS => b.1 = time_of(from + i + 1),
                        _ => busy.push((t, time_of(from + i + 1))),
                    }
                }
                busy.extend(near.iter().map(|t| (*t, *t)));
                before = Some((part.at(end), end));
            }
            if manner.smoothing == Smoothing::None {
                exact.push(part.clone());
                continue;
            }
            let mut calm = sampled();
            if manner.steady {
                steady(&mut calm, from, &near);
            }
            // Averaging three times gives a soft curve without any delay.
            for _ in 0..3 {
                calm = average(&calm, manner.smoothing.reach());
            }
            pull(&mut calm, from, part, &near);
            paths.push((from, calm));
        }
        busy.sort_unstable();
        // One long movement may hold short ones, such as a click.
        let mut all: Vec<(i64, i64)> = vec![];
        for b in busy {
            match all.last_mut() {
                Some(l) if b.0 <= l.1 => l.1 = l.1.max(b.1),
                _ => all.push(b),
            }
        }
        Self { calm: paths, seen, exact: (manner.smoothing == Smoothing::None).then_some(exact), busy: manner.hide.map(|h| (all, h)) }
    }

    /// C4. From 0.0 while it rests too long, up to 1.0.
    pub fn opacity(&self, t: i64) -> f32 {
        let Some((busy, wait)) = &self.busy else { return 1.0 };
        let next = busy.partition_point(|b| b.0 <= t);
        let gone = match next.checked_sub(1).map(|i| busy[i].1) {
            Some(last) => (t - last - wait) as f32 / FADE as f32,
            None => 1.0,
        };
        let back = busy.get(next).map_or(0.0, |b| 1.0 - (b.0 - t) as f32 / RETURN as f32);
        (1.0 - gone.clamp(0.0, 1.0)).max(back.clamp(0.0, 1.0))
    }

    /// Z7. How far it moves within a time around this moment.
    pub fn moved(&self, t: i64, within: i64) -> (f32, f32) {
        let Some((from, end)) = self.seen.partition_point(|s| s.0 <= t).checked_sub(1).map(|i| self.seen[i]) else { return (0.0, 0.0) };
        // Not across a cut, where it jumps.
        let (a, b) = ((t - within / 2).max(from), (t + within / 2).min(end - 1));
        match (self.at(a), self.at(b)) {
            (Some(a), Some(b)) => (b.0 - a.0, b.1 - a.1),
            _ => (0.0, 0.0),
        }
    }

    /// None while the pointer is hidden or outside.
    pub fn at(&self, t: i64) -> Option<(f32, f32)> {
        let i = self.seen.partition_point(|s| s.0 <= t);
        if i == 0 || t > self.seen[i - 1].1 {
            return None;
        }
        if let Some(stretches) = &self.exact {
            let [x, y] = stretches[i - 1].at(t);
            return Some((x, y));
        }
        let (from, path) = &self.calm[i - 1];
        let (a, b, part) = around(t, usize::MAX);
        let get = |step: usize| path[step.saturating_sub(*from).min(path.len() - 1)];
        let (a, b) = (get(a), get(b));
        Some((a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part))
    }

    /// The same, but while it is hidden, where it was last. None if it was never
    /// there.
    pub fn near(&self, t: i64) -> Option<(f32, f32)> {
        let last = || Some(match self.seen.partition_point(|s| s.0 <= t) {
            0 => self.seen.first()?.0,
            i => self.seen[i - 1].1,
        });
        self.at(t).or_else(|| self.at(last()?))
    }

    /// Where it is at each step, for the camera. The last place while hidden.
    pub(crate) fn step(&self, s: usize) -> Option<(f32, f32)> {
        self.at(time_of(s))
    }
}

impl Stretch {
    /// The recorded place at a moment. There must be at least one.
    fn at(&self, t: i64) -> [f32; 2] {
        at(&self.places, t, (JOIN as f32 / self.speed.max(0.01)) as i64)
    }
}

/// The place at a moment, from places in order. `None` without any.
pub fn place_at(places: &[Place], t: i64) -> Option<(f32, f32)> {
    (!places.is_empty()).then(|| at(places, t, JOIN).into())
}

fn at(places: &[Place], t: i64, join: i64) -> [f32; 2] {
    let n = places.partition_point(|p| p.t <= t);
    let Some(a) = n.checked_sub(1).map(|n| places[n]) else { return [places[0].x, places[0].y] };
    match places.get(n) {
        Some(b) if b.t - a.t < join => {
            let part = (t - a.t) as f32 / (b.t - a.t) as f32;
            [a.x + (b.x - a.x) * part, a.y + (b.y - a.y) * part]
        }
        _ => [a.x, a.y],
    }
}

fn far(a: [f32; 2], b: [f32; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) > TREMBLE
}

/// Takes out trembling: the path only moves when the recorded one would get
/// further away than `TREMBLE`. Following it from the front would always trail
/// a little behind, so the same is done from the back, and the middle counts.
/// At clicks it is exactly right.
fn steady(path: &mut [[f32; 2]], from: usize, clicks: &[i64]) {
    let mut most = vec![TREMBLE; path.len()];
    for t in clicks {
        let i = ((t * STEPS / SECOND) as usize).saturating_sub(from);
        most.iter_mut().skip(i).take(2).for_each(|m| *m = 0.0);
    }
    let follow = |now: &mut [f32; 2], real: [f32; 2], most: f32| {
        for k in 0..2 {
            now[k] = now[k].clamp(real[k] - most, real[k] + most);
        }
        *now
    };
    let Some(mut now) = path.first().copied() else { return };
    let front: Vec<[f32; 2]> = path.iter().zip(&most).map(|(p, m)| follow(&mut now, *p, *m)).collect();
    let mut now = path[path.len() - 1];
    for i in (0..path.len()).rev() {
        let back = follow(&mut now, path[i], most[i]);
        path[i] = [0, 1].map(|k| (front[i][k] + back[k]) / 2.0);
    }
}

/// The mean of each value and `reach` more on both sides. The ends repeat.
fn average(path: &[[f32; 2]], reach: usize) -> Vec<[f32; 2]> {
    if reach == 0 || path.is_empty() {
        return path.to_vec();
    }
    let last = path.len() as isize - 1;
    let get = |i: isize| path[i.clamp(0, last) as usize].map(f64::from);
    let reach = reach as isize;
    let mut sum = (-reach..=reach).fold([0.0; 2], |s, i| [s[0] + get(i)[0], s[1] + get(i)[1]]);
    let count = (2 * reach + 1) as f64;
    (0..=last)
        .map(|i| {
            let mean = sum.map(|v| (v / count) as f32);
            let (new, old) = (get(i + reach + 1), get(i - reach));
            sum = [sum[0] + new[0] - old[0], sum[1] + new[1] - old[1]];
            mean
        })
        .collect()
}

/// Bends the calm path so that it is exactly right at every click.
fn pull(calm: &mut [[f32; 2]], from: usize, part: &Stretch, clicks: &[i64]) {
    let index = |t: i64| ((t * STEPS / SECOND) as usize).saturating_sub(from);
    // How far off the calm path is at each click.
    let off: Vec<[f32; 2]> = clicks
        .iter()
        .map(|&t| {
            let (i, (_, _, between)) = (index(t).min(calm.len() - 1), around(t, usize::MAX));
            let (a, b) = (calm[i], calm[(i + 1).min(calm.len() - 1)]);
            let truth = part.at(t);
            [0, 1].map(|k| truth[k] - (a[k] + (b[k] - a[k]) * between))
        })
        .collect();
    for (i, &t) in clicks.iter().enumerate() {
        // Each click pulls up to the next one at most, so they do not disturb
        // each other.
        let before = i.checked_sub(1).map_or(PULL, |p| (t - clicks[p]).min(PULL));
        let after = clicks.get(i + 1).map_or(PULL, |n| (n - t).min(PULL));
        for s in index(t - before.min(t))..=index(t + after) {
            let away = time_of(from + s) - t;
            let most = if away < 0 { before } else { after };
            let Some(p) = calm.get_mut(s).filter(|_| away.abs() < most) else { continue };
            let v = away.abs() as f32 / most as f32;
            let force = 1.0 - v * v * (3.0 - 2.0 * v);
            (p[0], p[1]) = (p[0] + off[i][0] * force, p[1] + off[i][1] * force);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    /// A shaky path with sharp turns, recorded 60 times a second.
    fn shaky(seconds: i64) -> Vec<Place> {
        (0..seconds * 60)
            .map(|i| {
                let t = i as f32 / 60.0;
                let shake = if i % 2 == 0 { 6.0 } else { -6.0 };
                Place { t: i * SECOND / 60, x: 900.0 + 700.0 * (t * 2.1).sin() + shake, y: 500.0 + 400.0 * (t * 3.3).cos() - shake }
            })
            .collect()
    }

    fn part(places: Vec<Place>, end: i64) -> Stretch {
        Stretch { places, end, speed: 1.0 }
    }

    fn only(smoothing: Smoothing) -> Manner {
        Manner { smoothing, steady: false, hide: None }
    }

    fn turns(p: &Pointer, length: i64) -> f32 {
        let at = |i: i64| p.at(i * SECOND / 60).unwrap();
        (1..length * 60 / SECOND - 1)
            .map(|i| {
                let (a, b, c) = (at(i - 1), at(i), at(i + 1));
                (a.0 - 2.0 * b.0 + c.0).hypot(a.1 - 2.0 * b.1 + c.1)
            })
            .sum()
    }

    #[test]
    fn c2_clicks_are_hit_and_the_rest_is_calm() {
        let (places, length) = (shaky(10), 10 * SECOND);
        // Some clicks are very close to each other.
        let clicks: Vec<i64> = [500, 1003, 1100, 1117, 4321, 7000, 9999].map(|t| t * MS).to_vec();
        let mut last = f32::MAX;
        for s in [Smoothing::None, Smoothing::Rapid, Smoothing::Medium, Smoothing::Smooth] {
            let p = Pointer::new(&[part(places.clone(), length)], &clicks, only(s), length);
            for &t in &clicks {
                let (truth, (x, y)) = (at(&places, t, JOIN), p.at(t).unwrap());
                let off = (truth[0] - x).hypot(truth[1] - y);
                assert!(s == Smoothing::None || off < 2.0, "{s:?} at {t}: {off}");
            }
            let shake = turns(&p, length);
            assert!(shake < last, "{s:?} {shake} {last}");
            last = shake;
        }
    }

    #[test]
    fn c2_without_smoothing_it_shows_what_was_recorded() {
        let places = shaky(2);
        let p = Pointer::new(&[part(places.clone(), 2 * SECOND)], &[], only(Smoothing::None), 2 * SECOND);
        for w in places.windows(2) {
            assert_eq!(p.at(w[0].t), Some((w[0].x, w[0].y)));
            let (x, y) = p.at((w[0].t + w[1].t) / 2).unwrap();
            assert!((x - (w[0].x + w[1].x) / 2.0).abs() < 0.01 && (y - (w[0].y + w[1].y) / 2.0).abs() < 0.01);
        }
    }

    #[test]
    fn c1_it_is_hidden_outside_its_stretches() {
        let still = |t, x| vec![Place { t: t * MS, x, y: 5.0 }];
        let parts = [part(still(100, 10.0), 500 * MS), part(still(800, 900.0), 5000 * MS), part(vec![], 9000 * MS)];
        for s in [Smoothing::None, Smoothing::Smooth] {
            let p = Pointer::new(&parts, &[], only(s), 1000 * MS);
            let x = |t: i64| p.at(t * MS).map(|p| p.0);
            // No sliding from one place to the other in between.
            assert_eq!([x(50), x(100), x(499), x(600), x(800), x(1000)], [None, Some(10.0), Some(10.0), None, Some(900.0), Some(900.0)]);
        }
    }

    #[test]
    fn a_jump_after_a_rest_does_not_start_early() {
        let places = [Place { t: 0, x: 0.0, y: 0.0 }, Place { t: SECOND, x: 100.0, y: 0.0 }];
        assert_eq!(at(&places, SECOND - 1, JOIN), [0.0, 0.0]);
        assert_eq!(at(&places, SECOND, JOIN), [100.0, 0.0]);
    }

    /// Moves for a second, rests for 3 seconds with a trembling hand, and moves on.
    fn trembling(hand: f32) -> Vec<Place> {
        (0..300)
            .map(|i| {
                let t = i as f32 / 60.0;
                let shake = [0.0, 2.0, -1.0, 1.0, -2.0][i as usize % 5] * hand;
                Place { t: i * SECOND / 60, x: 200.0 + 600.0 * (t.min(1.0) + (t - 4.0).max(0.0)) + shake, y: 500.0 - shake }
            })
            .collect()
    }

    #[test]
    fn c6_a_trembling_hand_does_not_show() {
        let (places, length, click) = (trembling(1.0), 5 * SECOND, 2500 * MS);
        let new = |steady| Pointer::new(&[part(places.clone(), length)], &[click], Manner { steady, ..only(Smoothing::Rapid) }, length);
        let (shaky, calm) = (new(false), new(true));
        // At rest, away from the click, it does not move at all.
        let still: Vec<(f32, f32)> = (1300..2200).step_by(7).map(|t| calm.at(t * MS).unwrap()).collect();
        assert!(still.windows(2).all(|w| (w[0].0 - w[1].0).abs() < 0.01 && (w[0].1 - w[1].1).abs() < 0.01));
        let perfect = Pointer::new(&[part(trembling(0.0), length)], &[], only(Smoothing::Rapid), length);
        let [before, after, best] = [&shaky, &calm, &perfect].map(|p| turns(p, length));
        assert!(after - best < (before - best) * 0.35, "{before} {after} {best}");
        // It is never far from the truth, and right at the click.
        for t in (0..5000).step_by(9).map(|t| t * MS) {
            let (a, b) = (shaky.at(t).unwrap(), calm.at(t).unwrap());
            assert!((a.0 - b.0).hypot(a.1 - b.1) < 5.0, "{t}");
        }
        let (truth, (x, y)) = (at(&places, click, JOIN), calm.at(click).unwrap());
        assert!((truth[0] - x).hypot(truth[1] - y) < 0.5);
    }

    #[test]
    fn c4_a_resting_pointer_fades_and_comes_back_in_time() {
        let (places, length) = (trembling(1.0), 5 * SECOND);
        for smoothing in [Smoothing::None, Smoothing::Smooth] {
            let hide = |clicks: &[i64]| Pointer::new(&[part(places.clone(), length)], clicks, Manner { smoothing, steady: true, hide: Some(SECOND) }, length);
            let p = hide(&[]);
            let o = |t: i64| p.opacity(t * MS);
            assert_eq!([o(0), o(500), o(1900), o(2500), o(3700), o(4100)], [1.0, 1.0, 1.0, 0.0, 0.0, 1.0], "{smoothing:?}");
            // A click counts as movement.
            assert_eq!(hide(&[2500 * MS]).opacity(3300 * MS), 1.0);
        }
        // At a cut, it stays hidden if it is still in the same place.
        let rest = |t| part(vec![Place { t, x: 5.0, y: 5.0 }], t + 2 * SECOND);
        let p = Pointer::new(&[rest(0), rest(2 * SECOND)], &[], Manner { hide: Some(SECOND), ..Manner::default() }, 4 * SECOND);
        assert_eq!([p.opacity(500 * MS), p.opacity(1900 * MS), p.opacity(2001 * MS), p.opacity(3900 * MS)], [1.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn e1_nothing_slides_across_a_cut() {
        let still = |t, x| part(vec![Place { t, x, y: 5.0 }], t + SECOND);
        let p = Pointer::new(&[still(0, 10.0), still(SECOND, 900.0)], &[], Manner { steady: true, ..only(Smoothing::Smooth) }, 2 * SECOND);
        assert!((p.at(SECOND - 1).unwrap().0 - 10.0).abs() < 0.1);
        assert!((p.at(SECOND).unwrap().0 - 900.0).abs() < 0.1);
        assert_eq!(p.moved(SECOND, 30 * MS), (0.0, 0.0));
    }

    #[test]
    fn z7_the_blur_follows_the_speed() {
        // 600 pixels a second.
        let p = Pointer::new(&[part(trembling(1.0), 5 * SECOND)], &[], Manner { steady: true, ..only(Smoothing::Smooth) }, 5 * SECOND);
        let (x, y) = p.moved(500 * MS, 20 * MS);
        assert!((x - 12.0).abs() < 1.0 && y.abs() < 1.0, "{x} {y}");
        assert!(p.moved(2500 * MS, 20 * MS).0.abs() < 0.01);
    }
}
