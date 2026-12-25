//! A1. Two loud sounds together can go over full scale, which would crackle. This
//! makes them quieter for that moment. All else stays exactly as it is.

use std::collections::VecDeque;

/// 1 ms, in samples. Each has one factor at its start and one at its end.
const TICK: usize = 48;
/// It gets quieter so many ticks before a loud sound.
const AHEAD: usize = 5;
/// And within one tick, this much of what is missing comes back.
const BACK: f32 = 0.03;
const FULL: f32 = 32_767.0;

#[derive(Default)]
pub struct Limiter {
    waiting: VecDeque<[f32; 2]>,
    /// The highest factor that each tick of `waiting` allows, and before them that
    /// of the last one that went out.
    room: VecDeque<f32>,
    /// Where the last tick ended.
    now: Option<f32>,
    ended: bool,
    ready: Vec<i16>,
    taken: usize,
}

impl Limiter {
    /// What comes next. It is held back until it is known what follows.
    pub fn give(&mut self, sound: &[[f32; 2]]) {
        self.waiting.extend(sound);
        self.work();
    }

    /// Nothing more comes.
    pub fn end(&mut self) {
        self.ended = true;
        self.work();
    }

    /// All of it was taken.
    pub fn is_over(&self) -> bool {
        self.ended && self.taken == self.ready.len()
    }

    /// Fills `out` as far as something is ready. Returns how many samples it is.
    pub fn take(&mut self, out: &mut [i16]) -> usize {
        // Always both sides.
        let n = (self.ready.len() - self.taken).min(out.len() / 2 * 2);
        out[..n].copy_from_slice(&self.ready[self.taken..self.taken + n]);
        self.taken += n;
        n
    }

    fn work(&mut self) {
        self.ready.drain(..self.taken);
        self.taken = 0;
        if self.room.is_empty() {
            self.room.push_back(1.0);
        }
        let ticks = if self.ended { self.waiting.len().div_ceil(TICK) } else { self.waiting.len() / TICK };
        for k in self.room.len() - 1..ticks {
            let most = self.waiting.range(k * TICK..((k + 1) * TICK).min(self.waiting.len())).flatten().fold(0f32, |m, v| m.max(v.abs()));
            self.room.push_back((FULL / most.max(1.0)).min(1.0));
        }
        while !self.waiting.is_empty() && (self.ended || self.room.len() > AHEAD + 2) {
            let from = self.now.unwrap_or_else(|| self.factor(0, 1.0));
            let to = self.factor(1, from);
            let n = TICK.min(self.waiting.len());
            for (i, v) in self.waiting.drain(..n).enumerate() {
                let f = from + (to - from) * i as f32 / TICK as f32;
                self.ready.extend(v.map(|v| (v * f).round() as i16));
            }
            self.room.pop_front();
            self.now = Some(to);
        }
    }

    /// The factor where tick `k` begins, if it was `was` one tick before.
    fn factor(&self, k: usize, was: f32) -> f32 {
        let room = |k: usize| self.room.get(k).copied().unwrap_or(1.0);
        let limit = |k: usize| room(k).min(room(k + 1));
        let coming = (0..=AHEAD).map(|j| limit(k + j) + (1.0 - limit(k + j)) * j as f32 / AHEAD as f32).fold(1.0, f32::min);
        let back = was + (1.0 - was) * BACK;
        // It would come closer and closer to all of it, but never arrive.
        coming.min(if back > 0.9995 { 1.0 } else { back })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends a sound through it in blocks, and takes it out in others.
    fn run(sound: &[[f32; 2]], block: usize, take: usize) -> Vec<i16> {
        let (mut l, mut out, mut blocks) = (Limiter::default(), vec![], sound.chunks(block));
        while !l.is_over() {
            let mut some = vec![0; take];
            let n = l.take(&mut some);
            out.extend_from_slice(&some[..n]);
            if n == 0 {
                match blocks.next() {
                    Some(b) => l.give(b),
                    None => l.end(),
                }
            }
        }
        out
    }

    fn tone(n: usize, loud: f32) -> [f32; 2] {
        let v = loud * (n as f32 * 0.05).sin();
        [v, -v * 0.7]
    }

    #[test]
    fn a1_what_fits_stays_as_it_is() {
        let sound: Vec<[f32; 2]> = (0..10_007).map(|n| tone(n, 32_700.0)).collect();
        let whole: Vec<i16> = sound.iter().flatten().map(|v| v.round() as i16).collect();
        for (block, take) in [(4800, 9600), (7, 100), (48, 2), (20_000, 7)] {
            assert_eq!(run(&sound, block, take), whole, "{block}, {take}");
        }
        assert!(run(&[], 100, 100).is_empty());
    }

    #[test]
    fn a1_what_is_too_loud_gets_quieter_and_never_crackles() {
        // Three times too loud, for a while in the middle.
        let sound: Vec<[f32; 2]> = (0..48_000).map(|n| tone(n, if (20_000..24_000).contains(&n) { 98_000.0 } else { 20_000.0 })).collect();
        let out = run(&sound, 4800, 9600);
        assert_eq!(out.len(), 96_000);
        let left = |r: std::ops::Range<usize>| r.map(|n| i32::from(out[n * 2])).collect::<Vec<_>>();
        let loudest = |v: &[i32]| v.iter().map(|v| v.abs()).max().unwrap();
        assert!((32_000..=32_767).contains(&loudest(&left(20_000..24_000))), "{}", loudest(&left(20_000..24_000)));
        // Cut off, it would stand still at the top. A tone never does for long.
        let still = left(20_200..23_800).windows(6).filter(|w| w.iter().all(|v| *v == w[0])).count();
        assert_eq!(still, 0);
        // Long before and long after, nothing has changed. Shortly after, it comes
        // back slowly.
        for n in (0..19_700).chain(36_000..48_000) {
            assert_eq!(i32::from(out[n * 2]), sound[n][0].round() as i32, "{n}");
        }
        assert!(loudest(&left(24_300..24_500)) < 12_000);
        // Both sides together, so nothing moves to one side.
        for n in 20_100..23_900 {
            assert!((f32::from(out[n * 2]) * -0.7 - f32::from(out[n * 2 + 1])).abs() < 1.5);
        }
    }
}
