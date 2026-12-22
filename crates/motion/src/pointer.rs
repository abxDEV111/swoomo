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

/// The path of the pointer through the whole video.
pub struct Pointer {
    path: Vec<[f32; 2]>,
    /// First and last moment of each stretch in which it can be seen.
    seen: Vec<(i64, i64)>,
    /// The recorded places of each stretch, when nothing is smoothed.
    exact: Option<Vec<Vec<Place>>>,
}

impl Pointer {
    /// `stretches` are the times when the pointer was visible without a break,
    /// each with its places in order. It stays at its last place until `end`.
    pub fn new(stretches: &[(Vec<Place>, i64)], clicks: &[i64], smoothing: Smoothing, length: i64) -> Self {
        let mut path = vec![[0.0; 2]; steps(length)];
        let (mut seen, mut exact) = (vec![], vec![]);
        for (places, end) in stretches {
            let (Some(first), end) = (places.first(), (*end).min(length)) else { continue };
            if end <= first.t {
                continue;
            }
            seen.push((first.t, end));
            if smoothing == Smoothing::None {
                exact.push(places.clone());
                continue;
            }
            let from = (first.t.max(0) * STEPS / SECOND) as usize;
            let to = ((end * STEPS / SECOND) as usize + 2).min(path.len());
            let mut calm: Vec<[f32; 2]> = (from..to).map(|s| at(places, time_of(s))).collect();
            // Averaging three times gives a soft curve without any delay.
            for _ in 0..3 {
                calm = average(&calm, smoothing.reach());
            }
            let near: Vec<i64> = clicks.iter().copied().filter(|t| (first.t..=end).contains(t)).collect();
            pull(&mut calm, from, places, &near);
            path[from..to].copy_from_slice(&calm);
        }
        Self { path, seen, exact: (smoothing == Smoothing::None).then_some(exact) }
    }

    /// None while the pointer is hidden or outside.
    pub fn at(&self, t: i64) -> Option<(f32, f32)> {
        let i = self.seen.partition_point(|s| s.0 <= t);
        if i == 0 || t > self.seen[i - 1].1 {
            return None;
        }
        if let Some(stretches) = &self.exact {
            let [x, y] = at(&stretches[i - 1], t);
            return Some((x, y));
        }
        let (a, b, part) = around(t, self.path.len());
        let (a, b) = (self.path[a], self.path[b]);
        Some((a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part))
    }

    /// Where it is at each step, for the camera. The last place while hidden.
    pub(crate) fn step(&self, s: usize) -> Option<(f32, f32)> {
        self.at(time_of(s))
    }
}

/// The recorded place at a moment.
fn at(places: &[Place], t: i64) -> [f32; 2] {
    let n = places.partition_point(|p| p.t <= t);
    let Some(a) = n.checked_sub(1).map(|n| places[n]) else { return [places[0].x, places[0].y] };
    match places.get(n) {
        Some(b) if b.t - a.t < JOIN => {
            let part = (t - a.t) as f32 / (b.t - a.t) as f32;
            [a.x + (b.x - a.x) * part, a.y + (b.y - a.y) * part]
        }
        _ => [a.x, a.y],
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
fn pull(calm: &mut [[f32; 2]], from: usize, places: &[Place], clicks: &[i64]) {
    let index = |t: i64| ((t * STEPS / SECOND) as usize).saturating_sub(from);
    // How far off the calm path is at each click.
    let off: Vec<[f32; 2]> = clicks
        .iter()
        .map(|&t| {
            let (i, (_, _, part)) = (index(t).min(calm.len() - 1), around(t, usize::MAX));
            let (a, b) = (calm[i], calm[(i + 1).min(calm.len() - 1)]);
            let truth = at(places, t);
            [0, 1].map(|k| truth[k] - (a[k] + (b[k] - a[k]) * part))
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
            let p = Pointer::new(&[(places.clone(), length)], &clicks, s, length);
            for &t in &clicks {
                let (truth, (x, y)) = (at(&places, t), p.at(t).unwrap());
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
        let p = Pointer::new(&[(places.clone(), 2 * SECOND)], &[], Smoothing::None, 2 * SECOND);
        for w in places.windows(2) {
            assert_eq!(p.at(w[0].t), Some((w[0].x, w[0].y)));
            let (x, y) = p.at((w[0].t + w[1].t) / 2).unwrap();
            assert!((x - (w[0].x + w[1].x) / 2.0).abs() < 0.01 && (y - (w[0].y + w[1].y) / 2.0).abs() < 0.01);
        }
    }

    #[test]
    fn c1_it_is_hidden_outside_its_stretches() {
        let still = |t, x| vec![Place { t: t * MS, x, y: 5.0 }];
        let parts = [(still(100, 10.0), 500 * MS), (still(800, 900.0), 5000 * MS), (vec![], 9000 * MS)];
        for s in [Smoothing::None, Smoothing::Smooth] {
            let p = Pointer::new(&parts, &[], s, 1000 * MS);
            let x = |t: i64| p.at(t * MS).map(|p| p.0);
            // No sliding from one place to the other in between.
            assert_eq!([x(50), x(100), x(499), x(600), x(800), x(1000)], [None, Some(10.0), Some(10.0), None, Some(900.0), Some(900.0)]);
        }
    }

    #[test]
    fn a_jump_after_a_rest_does_not_start_early() {
        let places = [Place { t: 0, x: 0.0, y: 0.0 }, Place { t: SECOND, x: 100.0, y: 0.0 }];
        assert_eq!(at(&places, SECOND - 1), [0.0, 0.0]);
        assert_eq!(at(&places, SECOND), [100.0, 0.0]);
    }
}
