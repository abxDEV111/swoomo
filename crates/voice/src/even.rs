//! Makes a voice even and loud enough. It listens to all of it first, so every
//! moment gets its loudness from what comes before and after it, and nothing
//! ever has to jump.
//!
//! Three things happen, from slow to fast. Passages that are quieter or louder
//! than usual come closer to the rest. Single loud words are pressed down. And
//! nothing goes over full scale. All three together are one curve: how much
//! louder each moment has to be.

use crate::filter::{Filter, Shape};
use crate::loudness::{lufs, weighting, whole};
use crate::{RATE, STEP};
use std::sync::Arc;

/// How a voice shall sound.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sound {
    pub filters: &'static [Shape],
    /// How much of the difference between quiet and loud passages goes, from 0.0
    /// to 1.0.
    pub even: f64,
    /// From this many dB over its usual loudness on, a voice only gets louder by
    /// one dB for each `press` dB.
    pub from: f64,
    pub press: f64,
    /// How loud all of it is, in LUFS.
    pub loud: f64,
}

/// As it was spoken, only without rumble, and always equally loud.
pub const CLEAN: Sound = Sound { filters: &[Shape::Above(75.0)], even: 0.6, from: 3.0, press: 2.0, loud: -16.0 };
/// Warm, close and dense.
pub const PODCAST: Sound = Sound {
    filters: &[Shape::Above(70.0), Shape::Low(170.0, 2.5), Shape::Around(350.0, 1.0, -2.5), Shape::Around(3200.0, 0.8, 2.5), Shape::High(9000.0, 1.5)],
    even: 0.85,
    from: 0.0,
    press: 3.0,
    loud: -16.0,
};
/// To be understood on a phone, and where it is noisy.
pub const LOUD: Sound = Sound { filters: &[Shape::Above(100.0), Shape::Around(300.0, 1.0, -2.0), Shape::Around(3000.0, 0.8, 4.0)], even: 0.9, from: -2.0, press: 4.0, loud: -14.0 };

/// 1 ms. The curve has one value for each.
const TICK: usize = 48;
const TICKS: usize = STEP / TICK;
/// Quiet passages are compared with what is said within this many steps around
/// them: 1.5 s each way.
const AROUND: usize = 75;
/// And get at most this many dB louder or quieter.
const MOST_EVEN: f64 = 12.0;
/// No voice is so quiet that it needs more than this. Noise would come up.
const MOST: f64 = 36.0;
/// After a loud word, it needs so many steps for one dB.
const BACK: f64 = 0.4;
/// Highest sample. A little is left, because AAC does not keep it exactly.
const FULL: f64 = 0.8;
/// The curve goes down this many ticks before a loud sound.
const AHEAD: usize = 5;
/// A voice of less than this many steps is none.
const LEAST: usize = 50;
/// So sure must the network be.
pub const TALK: u8 = 128;

/// How many seconds of these steps are a voice.
pub fn seconds(talk: &[u8]) -> f64 {
    let mut steps = 0;
    // Something short is a click or a cough.
    for run in talk.split(|t| *t < TALK).filter(|r| r.len() >= 10) {
        steps += run.len();
    }
    steps as f64 * STEP as f64 / f64::from(RATE)
}

/// What is known about a voice after the filters.
#[derive(Debug, Clone, Default)]
pub struct Heard {
    /// Its weighted power, for each step.
    power: Vec<f64>,
    /// Its highest sample, for each tick.
    peak: Vec<f32>,
}

impl Heard {
    pub(crate) fn power(&self) -> &[f64] {
        &self.power
    }
}

/// Listens to all sections of a recording, one after the other.
pub struct Listener {
    sound: Sound,
    filters: Vec<Filter>,
    weighting: [Filter; 2],
    heard: Heard,
}

impl Listener {
    pub fn new(sound: Sound) -> Self {
        Self { sound, filters: vec![], weighting: weighting(), heard: Heard::default() }
    }

    /// The next section begins. The one before must end with a whole step.
    pub fn section(&mut self) {
        self.filters = self.sound.filters.iter().map(|s| Filter::of(*s)).collect();
        self.weighting = weighting();
    }

    /// Whole steps only.
    pub fn listen(&mut self, samples: &[i16]) {
        for step in samples.as_chunks::<STEP>().0 {
            let mut power = 0.0;
            for tick in step.as_chunks::<TICK>().0 {
                let mut peak = 0f64;
                for s in tick {
                    let v = self.filters.iter_mut().fold(f64::from(*s) / 32768.0, |v, f| f.run(v));
                    peak = peak.max(v.abs());
                    power += self.weighting.iter_mut().fold(v, |v, f| f.run(v)).powi(2);
                }
                self.heard.peak.push(peak as f32);
            }
            self.heard.power.push(power / STEP as f64);
        }
    }

    pub fn finish(self) -> Heard {
        self.heard
    }
}

/// The mean of what is around each value.
fn around(v: &[f64], half: usize) -> Vec<f64> {
    let mut sums = Vec::with_capacity(v.len() + 1);
    sums.push(0.0);
    for x in v {
        sums.push(sums[sums.len() - 1] + x);
    }
    (0..v.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(v.len()));
            (sums[b] - sums[a]) / (b - a) as f64
        })
        .collect()
}

fn factor(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

/// How many dB louder each step has to be, before all of it gets louder.
fn evened(power: &[f64], talk: &[bool], sound: &Sound, usual: f64) -> Vec<f64> {
    // Twice, so that nothing jumps when a loud word comes into sight.
    let near = |v: Vec<f64>| around(&around(&v, AROUND), AROUND);
    let voice = near(power.iter().zip(talk).map(|(p, t)| if *t { *p } else { 0.0 }).collect());
    let there = near(talk.iter().map(|t| f64::from(*t)).collect());
    let mut even: Vec<f64> = vec![0.0; power.len()];
    let mut last: Option<usize> = None;
    for i in 0..power.len() {
        if there[i] < 0.03 {
            continue;
        }
        even[i] = ((usual - lufs(voice[i] / there[i])) * sound.even).clamp(-MOST_EVEN, MOST_EVEN);
        // Where nobody speaks for long, it goes slowly from one to the other.
        let (from, a) = last.map_or((0, even[i]), |l| (l + 1, even[l]));
        let (n, b) = ((i - from + 1) as f64, even[i]);
        for (k, v) in even[from..i].iter_mut().enumerate() {
            *v = a + (b - a) * (k + 1) as f64 / n;
        }
        last = Some(i);
    }
    let last = last.map_or(0, |l| l + 1);
    let end = if last > 0 { even[last - 1] } else { 0.0 };
    even[last..].fill(end);
    // Single loud words.
    const KNEE: f64 = 6.0;
    let now = around(power, 1);
    let pressed = |i: usize| {
        let over = lufs(now[i]) + even[i] - usual - sound.from;
        let over = if over >= KNEE / 2.0 { over } else { (over + KNEE / 2.0).max(0.0).powi(2) / (2.0 * KNEE) };
        over * (1.0 - 1.0 / sound.press)
    };
    let mut held = 0f64;
    let down: Vec<f64> = (0..power.len())
        .map(|i| {
            held = pressed(i).max(pressed((i + 1).min(power.len() - 1))).max(held - BACK);
            held
        })
        .collect();
    even.iter().zip(down).map(|(e, d)| e - d).collect()
}

/// The curve for a voice: one factor at the start of each tick, and one at the
/// end. `talk` says for each step how likely it is a voice.
pub fn curve(heard: &Heard, talk: &[u8], sound: &Sound) -> Vec<f32> {
    let Heard { power, peak } = heard;
    let talks: Vec<bool> = (0..power.len()).map(|i| talk.get(i).is_some_and(|t| *t >= TALK)).collect();
    let spoken = power.iter().zip(&talks).filter(|(_, t)| **t).map(|(p, _)| *p);
    let usual = (talks.iter().filter(|t| **t).count() >= LEAST).then_some(spoken).and_then(whole);
    let Some(usual) = usual else { return vec![1.0; peak.len() + 1] };
    let even = evened(power, &talks, sound, usual);

    // The start of tick `k`, between the middles of two steps.
    let at = |k: usize| {
        let place = ((k as f64 / TICKS as f64) - 0.5).clamp(0.0, (even.len() - 1) as f64);
        let i = place as usize;
        even[i] + (even[(i + 1).min(even.len() - 1)] - even[i]) * (place - i as f64)
    };
    let steady: Vec<f64> = (0..=peak.len()).map(|k| factor(at(k))).collect();
    let mut curve = steady.clone();
    let mut up = 0.0;
    // What goes over full scale is pressed down, so all of it is quieter then
    // than it should be. Three rounds are enough.
    for _ in 0..3 {
        let louder = |i: usize| curve[i * TICKS..=(i + 1) * TICKS].iter().map(|v| v * v).sum::<f64>() / (TICKS + 1) as f64;
        let now = whole((0..power.len()).map(|i| power[i] * louder(i))).unwrap_or(sound.loud);
        up = f64::min(up + sound.loud - now, MOST);
        let all = factor(up);
        let room = |k: usize| peak.get(k).map_or(f64::MAX, |p| FULL / f64::from(*p).max(1e-9));
        let limit = |k: usize| (room(k).min(if k > 0 { room(k - 1) } else { f64::MAX }) / (steady[k.min(peak.len())] * all)).min(1.0);
        let mut held = 1.0;
        for (k, c) in curve.iter_mut().enumerate() {
            let coming = (0..=AHEAD).map(|j| limit(k + j) + (1.0 - limit(k + j)) * j as f64 / AHEAD as f64).fold(1.0, f64::min);
            held = coming.min(held + (1.0 - held) * 0.03);
            *c = steady[k] * all * held;
        }
    }
    curve.into_iter().map(|v| v as f32).collect()
}

/// Gives a voice the filters and the curve that were found for it.
#[derive(Clone)]
pub struct Shaper {
    sound: Sound,
    filters: Vec<Filter>,
    /// For all sections. This one begins at tick `first`.
    curve: Arc<[f32]>,
    first: usize,
    at: u64,
}

impl Shaper {
    /// It can begin anywhere, once it has heard this many samples before.
    pub const WARM: u64 = 4800;
    /// Its curve has one value for each of these.
    pub const TICK: usize = TICK;

    pub fn new(sound: Sound, curve: Arc<[f32]>, first: usize) -> Self {
        let mut this = Self { sound, filters: vec![], curve, first, at: 0 };
        this.begin(0);
        this
    }

    /// The next sample is this one of the section.
    pub fn begin(&mut self, at: u64) {
        self.filters = self.sound.filters.iter().map(|s| Filter::of(*s)).collect();
        self.at = at;
    }

    pub fn run(&mut self, samples: &mut [i16]) {
        for s in samples {
            let v = self.filters.iter_mut().fold(f64::from(*s), |v, f| f.run(v));
            let (k, on) = (self.first + (self.at / TICK as u64) as usize, (self.at % TICK as u64) as f32 / TICK as f32);
            let end = self.curve.len() - 1;
            let (a, b) = (self.curve[k.min(end)], self.curve[(k + 1).min(end)]);
            *s = (v * f64::from(a + (b - a) * on)).round() as i16;
            self.at += 1;
        }
    }
}
