//! Places both sound tracks on the timeline, corrects their drift against the
//! recording clock, and mixes them. A3, C9: the music and the sounds of clicks
//! come on top, in video time. The preview and the export both listen here,
//! so they sound the same.

use crate::clicks::click_sound;
use crate::limit::Limiter;
use crate::music::{Course, Quieter, Tune};
use crate::Movie;
use crate::stretch::Stretcher;
use crate::voice::Spoken;
use anyhow::Context;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_project::{ClickSound, Clip, Cuts, Edit, Event, Rows, Track, Voice};
use swoomo_voice::Shaper;

/// Samples handled at once.
const BLOCK: usize = 4800;
/// A jump larger than this is a real gap, such as a device that stalled.
const JUMP: f64 = 0.040 * RATE as f64;
/// Drift is only measured over longer stretches: over a short one, the noise
/// in the readings would change the pitch more than the drift does.
const DRIFT_SECONDS: f64 = 60.0;
/// Half the width of the resampling filter.
const TAPS: usize = 16;

/// Which sample is heard when: sample = (t - t0) * rate + s0, from `t0` on.
/// Times are seconds since the section's start.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Line {
    from: f64,
    t0: f64,
    s0: f64,
    rate: f64,
}

impl Line {
    fn at(&self, t: f64) -> f64 {
        (t - self.t0) * self.rate + self.s0
    }
}

/// Fits straight lines through (time, sample) readings, splitting at jumps.
fn fit(readings: &[(f64, f64)]) -> Vec<Line> {
    let nominal = f64::from(RATE);
    let Some(&(first, _)) = readings.first() else {
        // No reading at all: the file starts with the section.
        return vec![Line { from: f64::MIN, t0: 0.0, s0: 0.0, rate: nominal }];
    };
    let offset = |(t, s): (f64, f64)| s - (t - first) * nominal;
    let mut parts: Vec<Vec<(f64, f64)>> = vec![vec![]];
    for (i, &r) in readings.iter().enumerate() {
        let part = parts.last_mut().expect("never empty");
        // Compare with the last reading that was kept, not with a bad one.
        let Some(&last) = part.last() else {
            part.push(r);
            continue;
        };
        let jump = offset(r) - offset(last);
        if jump.abs() <= JUMP {
            part.push(r);
            continue;
        }
        // Two readings in a row must agree on a jump: one alone is noise.
        let agreed = readings.get(i + 1).is_some_and(|n| (offset(*n) - offset(r)).abs() <= JUMP);
        match (agreed, part.len()) {
            (false, _) => {}
            // The first reading of a part was the bad one.
            (true, 1) => part[0] = r,
            (true, _) => parts.push(vec![r]),
        }
    }
    let from = |i: usize, p: &[(f64, f64)]| if i == 0 { f64::MIN } else { p[0].0 };
    parts.iter().enumerate().map(|(i, p)| line(p, from(i, p), nominal)).collect()
}

fn line(part: &[(f64, f64)], from: f64, nominal: f64) -> Line {
    let n = part.len() as f64;
    let (mt, ms) = part.iter().fold((0.0, 0.0), |a, r| (a.0 + r.0 / n, a.1 + r.1 / n));
    let span = part[part.len() - 1].0 - part[0].0;
    let mut rate = nominal;
    if span >= DRIFT_SECONDS {
        let (top, bottom) = part.iter().fold((0.0, 0.0), |a, r| {
            (a.0 + (r.0 - mt) * (r.1 - ms), a.1 + (r.0 - mt) * (r.0 - mt))
        });
        // Real sound cards stay far below 0.2 percent.
        rate = (top / bottom).clamp(nominal * 0.998, nominal * 1.002);
    }
    // The median ignores single bad readings.
    let mut offsets: Vec<f64> = part.iter().map(|r| r.1 - (r.0 - mt) * rate).collect();
    offsets.sort_by(f64::total_cmp);
    Line { from, t0: mt, s0: offsets[offsets.len() / 2], rate }
}

/// Reads a file from any position, between samples too.
pub(crate) struct Source {
    file: WavReader,
    channels: usize,
    lines: Vec<Line>,
    /// Samples `start..start + len` of the file, interleaved.
    kept: Vec<i16>,
    start: i64,
    filter: Vec<[f32; TAPS * 2]>,
    /// A2. What happens to a cleaned voice.
    shaper: Option<Shaper>,
}

/// When which sample of a sound was recorded, in seconds of its section.
fn readings(movie: &Movie, index: usize, track: Track) -> Vec<(f64, f64)> {
    let start = movie.spans[index].section.start_ns;
    let of = |e: &Event| match *e {
        Event::Clock { t, track: k, section, sample } if k == track && section as usize == index => Some(((t - start) as f64 / 1e9, sample as f64)),
        _ => None,
    };
    movie.events.iter().filter_map(of).collect()
}

/// A3. Whether someone speaks, for each 10 ms of the recording.
pub(crate) fn talking(movie: &Movie, spoken: &Spoken) -> Vec<bool> {
    const STEP: i64 = 10_000_000;
    let mut all = vec![false; (movie.length() / STEP + 1) as usize];
    for (i, span) in movie.spans.iter().enumerate() {
        let Some(talk) = spoken.talk(i) else { continue };
        // Something short is a click or a cough.
        let mut said: Vec<bool> = talk.iter().map(|t| *t >= swoomo_voice::TALK).collect();
        said.chunk_by_mut(|a, b| a == b).filter(|r| r.len() < 10).for_each(|r| r.fill(false));
        let lines = fit(&readings(movie, i, Track::Microphone));
        let (from, to) = (span.start / STEP, (span.start + span.length) / STEP);
        for (n, v) in all[from as usize..=(to as usize)].iter_mut().enumerate() {
            let t = (n as f64 + 0.5) * STEP as f64 / 1e9;
            let line = lines[lines.iter().rposition(|l| l.from <= t).unwrap_or(0)];
            let step = line.at(t) / (f64::from(RATE) * STEP as f64 / 1e9);
            *v = step >= 0.0 && said.get(step as usize).copied().unwrap_or(false);
        }
    }
    all
}

/// Finer than any audible error in timing.
const PHASES: usize = 512;

fn filter() -> Vec<[f32; TAPS * 2]> {
    (0..=PHASES)
        .map(|p| {
            let shift = p as f64 / PHASES as f64;
            let mut f = [0f32; TAPS * 2];
            for (i, v) in f.iter_mut().enumerate() {
                let x = i as f64 - (TAPS as f64 - 1.0) - shift;
                let sinc = |x: f64| if x.abs() < 1e-9 { 1.0 } else { (x * std::f64::consts::PI).sin() / (x * std::f64::consts::PI) };
                *v = if x.abs() < TAPS as f64 { (sinc(x) * sinc(x / TAPS as f64)) as f32 } else { 0.0 };
            }
            let sum: f32 = f.iter().sum();
            f.map(|v| v / sum)
        })
        .collect()
}

impl Source {
    /// One sound of one section, if there is one. `voice` is for the microphone.
    pub fn of(movie: &Movie, index: usize, track: Track, voice: Option<(&Spoken, Voice)>) -> anyhow::Result<Option<Self>> {
        let s = &movie.spans[index].section;
        let Some(name) = (if track == Track::Microphone { &s.microphone } else { &s.system }) else { return Ok(None) };
        let readings = readings(movie, index, track);
        let Some((spoken, voice)) = voice.filter(|_| track == Track::Microphone) else {
            return Self::open(&movie.project.media(name)?, &readings).map(Some);
        };
        let (path, shaper) = spoken.part(index, voice).context("the voice is not ready")?;
        Ok(Some(Self { shaper: Some(shaper), ..Self::open(path, &readings)? }))
    }

    /// E6. The loudest sample between two moments, from 0 to 255. The moments
    /// must go on from call to call.
    pub fn loudest(&mut self, from: f64, to: f64) -> anyhow::Result<u8> {
        let line = self.lines[self.lines.iter().rposition(|l| l.from <= from).unwrap_or(0)];
        let (a, b) = (line.at(from).floor().max(0.0) as i64, line.at(to).ceil().max(0.0) as i64);
        if a < self.start || b > self.start + (self.kept.len() / self.channels) as i64 {
            // More than needed, so that this is rare.
            self.load(a, b + 10 * BLOCK as i64)?;
        }
        let at = |s: i64| ((s - self.start).max(0) as usize * self.channels).min(self.kept.len());
        let most = self.kept[at(a)..at(b).max(at(a))].iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        Ok((most >> 7).min(255) as u8)
    }

    fn open(path: &Path, readings: &[(f64, f64)]) -> anyhow::Result<Self> {
        let file = WavReader::open(path)?;
        let channels = usize::from(file.channels);
        Ok(Self { file, channels, lines: fit(readings), kept: vec![], start: 0, filter: filter(), shaper: None })
    }

    /// Loads the file up to sample `end` and forgets what lies before `begin`.
    fn load(&mut self, begin: i64, end: i64) -> anyhow::Result<()> {
        let begin = begin.max(0);
        if begin < self.start || begin > self.start + (self.kept.len() / self.channels) as i64 {
            self.kept.clear();
            self.start = begin;
            // Filters have to hear what comes before.
            let before = if self.shaper.is_some() { begin.min(Shaper::WARM as i64) } else { 0 };
            self.file.seek((begin - before) as u64)?;
            if let Some(s) = &mut self.shaper {
                s.begin((begin - before) as u64);
                let mut heard = vec![0; before as usize];
                self.file.read(&mut heard)?;
                s.run(&mut heard);
            }
        }
        let drop = (begin - self.start).clamp(0, (self.kept.len() / self.channels) as i64) as usize;
        self.kept.drain(..drop * self.channels);
        self.start += drop as i64;
        while self.start + ((self.kept.len() / self.channels) as i64) < end {
            let at = self.kept.len();
            self.kept.resize(at + BLOCK * self.channels, 0);
            let n = self.file.read(&mut self.kept[at..])?;
            self.kept.truncate(at + n / self.channels * self.channels);
            if n == 0 {
                break;
            }
            if let Some(s) = &mut self.shaper {
                s.run(&mut self.kept[at..]);
            }
        }
        Ok(())
    }

    /// Adds the sound heard from `t` on, in stereo. `loud` is how loud at first,
    /// and how much more with every sample.
    fn add(&mut self, t: f64, out: &mut [[f32; 2]], loud: (f32, f32)) -> anyhow::Result<()> {
        let step = 1.0 / f64::from(RATE);
        let mut done = 0;
        while done < out.len() {
            let now = t + done as f64 * step;
            let i = self.lines.iter().rposition(|l| l.from <= now + step / 2.0).unwrap_or(0);
            let line = self.lines[i];
            // Up to the next jump, if it comes in this block.
            let until = self.lines.get(i + 1).map_or(f64::MAX, |l| l.from);
            let n = (((until - now) / step).ceil().max(1.0).min((out.len() - done) as f64)) as usize;
            let (a, b) = (line.at(now), line.at(now + n as f64 * step));
            self.load(a.floor() as i64 - TAPS as i64, b.ceil() as i64 + TAPS as i64 + 1)?;
            let have = (self.kept.len() / self.channels) as i64;
            for (k, o) in out[done..done + n].iter_mut().enumerate() {
                let pos = line.at(now + k as f64 * step);
                let whole = pos.floor();
                let f = &self.filter[((pos - whole) * PHASES as f64).round() as usize];
                let first = whole as i64 - (TAPS as i64 - 1) - self.start;
                let loud = loud.0 + loud.1 * (done + k) as f32;
                for (c, o) in o.iter_mut().enumerate() {
                    let c = c.min(self.channels - 1);
                    *o += loud * f.iter().zip(first..).filter(|(_, i)| (0..have).contains(i)).map(|(f, i)| {
                        f * f32::from(self.kept[i as usize * self.channels + c])
                    }).sum::<f32>();
                }
            }
            done += n;
        }
        Ok(())
    }
}

/// A1. How loud the microphone and the computer's sound are, and each segment.
/// A3, C9. And the music and the clicks.
#[derive(Clone)]
struct Loud {
    tracks: [f32; 2],
    clips: Vec<f32>,
    more: [f32; 2],
}

/// A3, C9. What nobody recorded.
#[derive(Clone)]
struct More {
    music: Option<(PathBuf, Course)>,
    click: ClickSound,
    /// The samples of the video at which someone clicked.
    clicks: Vec<u64>,
}

impl More {
    fn is_same(&self, other: &Self) -> bool {
        let music = |m: &Self| m.music.as_ref().map(|(p, c)| (p.clone(), c.place.clone(), c.fades, c.quieter.as_ref().map(Arc::as_ptr)));
        self.click == other.click && self.clicks == other.clicks && music(self) == music(other)
    }

    fn open(&self) -> Extra {
        // A video without its music is better than none.
        let tune = self.music.as_ref().and_then(|(path, course)| {
            Tune::open(path, course.clone(), sample(course.place.start)).inspect_err(|e| eprintln!("the music is not heard: {e:#}")).ok()
        });
        Extra { tune, click: click_sound(self.click), clicks: self.clicks.clone() }
    }
}

/// The same, while it is being read.
struct Extra {
    tune: Option<Tune>,
    click: &'static [f32],
    clicks: Vec<u64>,
}

impl Extra {
    fn is_empty(&self) -> bool {
        self.tune.is_none() && self.clicks.is_empty()
    }

    /// Adds everything from sample `at` of the video on. It is as loud as in `was`
    /// at first, and as in `loud` at the end.
    fn add(&mut self, at: u64, out: &mut [[f32; 2]], was: [f32; 2], loud: [f32; 2]) -> anyhow::Result<()> {
        let more = [0, 1].map(|n| (loud[n] - was[n]) / out.len() as f32);
        if let Some(t) = &mut self.tune {
            t.add(at, out, (was[0], more[0]))?;
        }
        let end = at + out.len() as u64;
        // Also those that began before and still sound.
        let first = self.clicks.partition_point(|c| c + self.click.len() as u64 <= at);
        for c in self.clicks[first..].iter().take_while(|c| **c < end) {
            let (from, skip) = (c.saturating_sub(at) as usize, at.saturating_sub(*c) as usize);
            for (i, (o, v)) in out[from..].iter_mut().zip(&self.click[skip..]).enumerate() {
                let v = v * (was[1] + more[1] * (from + i) as f32);
                *o = o.map(|o| o + v);
            }
        }
        Ok(())
    }
}

/// A1, A2. What decides how a video sounds, besides its cuts.
#[derive(Clone)]
pub struct Sounds {
    rows: Rows,
    voice: Option<(Arc<Spoken>, Voice)>,
    more: More,
    loud: Arc<Mutex<Loud>>,
}

const TRACKS: [Track; 2] = [Track::Microphone, Track::System];

impl Sounds {
    /// `spoken` is the cleaned microphone. Without it, it sounds as it was
    /// recorded. A3: `quieter` is for the music, if `Quieter::is_wanted`.
    pub fn new(movie: &Movie, edit: &Edit, cuts: &Cuts, spoken: Option<Arc<Spoken>>, quieter: Option<Arc<Quieter>>) -> Self {
        let voice = spoken.filter(|s| edit.sound.voice != Voice::Off && s.speaks()).map(|s| (s, edit.sound.voice));
        let loud = Loud { tracks: [edit.sound.microphone, edit.sound.system], clips: cuts.clips().iter().map(|c| c.volume).collect(), more: [edit.music.as_ref().map_or(0.0, |m| m.volume), edit.click.volume] };
        let music = edit.music.as_ref().filter(|_| !edit.rows.music.hidden).map(|m| (movie.project.music().join(&m.file), Course::of(m, cuts, quieter)));
        let clicks = if edit.click.sound == ClickSound::None { vec![] } else { clicks(movie, cuts) };
        let more = More { music: music.filter(|m| !m.1.place.is_empty()), click: edit.click.sound, clicks };
        Self { rows: edit.rows, voice, more, loud: Arc::new(Mutex::new(loud)) }
    }

    /// Takes over how loud everything is in `new`, also while it plays. The segments
    /// must still be the same. False if other sounds are to be heard there: then a
    /// mixer has to go over to them.
    pub fn follow(&self, new: &Self) -> bool {
        let voices = |s: &Self| s.voice.as_ref().map(|(s, v)| (Arc::as_ptr(s), *v));
        let hidden = |s: &Self| TRACKS.map(|t| s.rows.sound(t).hidden);
        if (voices(self), hidden(self)) != (voices(new), hidden(new)) || !self.more.is_same(&new.more) {
            return false;
        }
        if !Arc::ptr_eq(&self.loud, &new.loud) {
            let to = new.loud().clone();
            *self.loud() = to;
        }
        true
    }

    fn loud(&self) -> MutexGuard<'_, Loud> {
        self.loud.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether there is anything to hear.
    pub(crate) fn any(movie: &Movie, edit: &Edit) -> bool {
        let own = edit.music.is_some() && !edit.rows.music.hidden || edit.click.sound != ClickSound::None && !movie.clicks().is_empty();
        own || TRACKS.into_iter().any(|t| !edit.rows.sound(t).hidden && movie.has_sound(t))
    }
}

/// What is faster could not be understood, and a title card is silent.
pub(crate) fn is_heard(c: &Clip) -> bool {
    !c.is_card() && c.speed <= FASTEST
}

/// C9. The samples of the video at which someone clicked.
fn clicks(movie: &Movie, cuts: &Cuts) -> Vec<u64> {
    let mut all: Vec<u64> = movie.clicks().iter().filter_map(|t| cuts.video(*t)).filter(|t| is_heard(&cuts.clips()[cuts.at(*t)])).map(sample).collect();
    all.sort_unstable();
    all
}

/// The mixed sound of all sections, in recording time.
struct Tape {
    parts: Vec<Part>,
    /// What was heard until now, if that has just changed.
    before: Option<Vec<Part>>,
    /// How loud each track was at the end of the last piece.
    loud: Option<[f32; 2]>,
}

struct Part {
    from: u64,
    to: u64,
    /// With the number of their track.
    sources: Vec<(usize, Source)>,
}

fn sample(t: i64) -> u64 {
    (i128::from(t.max(0)) * i128::from(RATE) / 1_000_000_000) as u64
}

/// Adds the sound of these parts from sample `at` on. Each track is as loud as in
/// `was` at first, and as in `loud` at the end.
fn add(parts: &mut [Part], at: u64, out: &mut [[f32; 2]], was: [f32; 2], loud: [f32; 2]) -> anyhow::Result<()> {
    let end = at + out.len() as u64;
    for p in parts.iter_mut().filter(|p| p.from < end && at < p.to) {
        let (a, b) = (at.max(p.from), end.min(p.to));
        for block in (a..b).step_by(BLOCK) {
            let to = b.min(block + BLOCK as u64);
            let here = (block - at) as usize..(to - at) as usize;
            for (n, s) in &mut p.sources {
                let more = (loud[*n] - was[*n]) / out.len() as f32;
                let first = was[*n] + more * here.start as f32;
                s.add((block - p.from) as f64 / f64::from(RATE), &mut out[here.clone()], (first, more))?;
            }
        }
    }
    Ok(())
}

impl Tape {
    fn open(movie: &Movie, sounds: &Sounds) -> anyhow::Result<Self> {
        let mut parts = vec![];
        let voice = sounds.voice.as_ref().map(|(s, v)| (&**s, *v));
        for (index, span) in movie.spans.iter().enumerate() {
            let mut sources = vec![];
            for (n, track) in TRACKS.into_iter().enumerate().filter(|t| !sounds.rows.sound(t.1).hidden) {
                sources.extend(Source::of(movie, index, track, voice)?.map(|s| (n, s)));
            }
            // Count from the start of the video, so rounding never adds up.
            parts.push(Part { from: sample(span.start), to: sample(span.start + span.length), sources });
        }
        Ok(Self { parts, before: None, loud: None })
    }

    fn is_empty(&self) -> bool {
        self.parts.iter().all(|p| p.sources.is_empty())
    }

    /// Fills `out` with the sound from sample `at` on. Silence outside. `loud` is
    /// how loud each track is at its end.
    fn read(&mut self, at: u64, out: &mut [[f32; 2]], loud: [f32; 2]) -> anyhow::Result<()> {
        out.fill([0.0; 2]);
        // Someone may just be moving the slider. A sudden step would crackle.
        let was = self.loud.replace(loud).unwrap_or(loud);
        add(&mut self.parts, at, out, was, loud)?;
        let Some(mut before) = self.before.take() else { return Ok(()) };
        let mut old = vec![[0.0; 2]; out.len()];
        add(&mut before, at, &mut old, was, loud)?;
        let step = 1.0 / out.len() as f32;
        for (i, (new, old)) in out.iter_mut().zip(old).enumerate() {
            let part = (i as f32 + 0.5) * step;
            *new = [0, 1].map(|c| old[c] + (new[c] - old[c]) * part);
        }
        Ok(())
    }
}

/// A1, A2. Lets a mixer go over to other sounds, while something else reads it.
#[derive(Clone, Default)]
pub struct Switch(Arc<Mutex<Option<(Tape, Extra, Sounds)>>>);

impl Switch {
    /// What is muted, and what happens to the voice, counts from the next samples
    /// on. It goes over within a tenth of a second.
    pub fn to(&self, movie: &Movie, sounds: &Sounds) -> anyhow::Result<()> {
        let new = (Tape::open(movie, sounds)?, sounds.more.open(), sounds.clone());
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(new);
        Ok(())
    }

    fn take(&self) -> Option<(Tape, Extra, Sounds)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Sound that is faster than this could not be understood.
const FASTEST: f32 = 4.0;
/// Where something was cut out, the sound fades out and in for 4 ms. A sudden
/// step would be heard as a click.
const SOFT: u64 = 192;
/// Where a segment is louder than the one before, or while someone changes that,
/// silence becomes the usual loudness within 10 ms.
const SLOWLY: f32 = 1.0 / 480.0;

/// The sound of the video, from any moment on.
pub struct Mixer {
    tape: Tape,
    extra: Extra,
    /// How loud the music and the clicks were at the last sample.
    more: Option<[f32; 2]>,
    clips: Vec<Piece>,
    /// The next sample, counted from the start of the video.
    at: u64,
    stretcher: Option<(usize, Stretcher)>,
    block: Vec<[f32; 2]>,
    sounds: Sounds,
    switch: Switch,
    /// How loud the segment was at the last sample.
    loud: Option<f32>,
    limiter: Limiter,
}

/// One part of the video, in samples.
struct Piece {
    from: u64,
    to: u64,
    /// The part of the recording it plays.
    start: u64,
    end: u64,
    speed: f32,
    soft_start: bool,
    soft_end: bool,
}

impl Mixer {
    /// None when nothing was recorded but pictures, or all of it is muted.
    pub fn open(movie: &Movie, cuts: &Cuts, sounds: &Sounds, from: i64) -> anyhow::Result<Option<Self>> {
        let tape = Tape::open(movie, sounds)?;
        let extra = sounds.more.open();
        if tape.is_empty() && extra.is_empty() {
            return Ok(None);
        }
        let clips = cuts.clips().iter().enumerate().map(|(i, c)| {
            let place = cuts.place(i);
            Piece {
                from: sample(place.start),
                to: sample(place.end),
                start: sample(c.start),
                end: sample(c.end),
                // E20. A title card has no sound.
                speed: if c.is_card() { f32::INFINITY } else { c.speed },
                soft_start: i > 0 && !cuts.is_smooth(i),
                soft_end: i + 1 < cuts.clips().len() && !cuts.is_smooth(i + 1),
            }
        });
        Ok(Some(Self { tape, extra, more: None, clips: clips.collect(), at: sample(from), stretcher: None, block: vec![], sounds: sounds.clone(), switch: Switch::default(), loud: None, limiter: Limiter::default() }))
    }

    /// For changes while it is being read.
    pub fn switch(&self) -> Switch {
        self.switch.clone()
    }

    /// Fills `out` with stereo samples. Returns how many were written, which
    /// is less only at the end.
    pub fn read(&mut self, out: &mut [i16]) -> anyhow::Result<usize> {
        let mut done = 0;
        while done + 1 < out.len() {
            let n = self.limiter.take(&mut out[done..]);
            done += n;
            if n == 0 {
                if self.limiter.is_over() {
                    break;
                }
                match self.next()? {
                    true => self.limiter.give(&self.block),
                    false => self.limiter.end(),
                }
            }
        }
        Ok(done)
    }

    /// Puts what comes next into `block`. False at the end.
    fn next(&mut self) -> anyhow::Result<bool> {
        let Some(i) = self.clips.iter().position(|p| self.at < p.to) else { return Ok(false) };
        let mut old = None;
        if let Some((tape, extra, sounds)) = self.switch.take() {
            self.tape.before = Some(std::mem::replace(&mut self.tape.parts, tape.parts));
            old = Some(std::mem::replace(&mut self.extra, extra));
            self.sounds = sounds;
        }
        let p = &self.clips[i];
        let n = BLOCK.min((p.to - self.at) as usize);
        let (tracks, loud, more) = {
            let l = self.sounds.loud();
            (l.tracks, l.clips.get(i).copied().unwrap_or(1.0), l.more)
        };
        self.block.clear();
        self.block.resize(n, [0.0; 2]);
        let on = self.at - p.from;
        if p.speed == 1.0 {
            self.tape.read(p.start + on, &mut self.block, tracks)?;
        } else if p.speed <= FASTEST {
            let speed = f64::from(p.speed);
            if self.stretcher.as_ref().is_none_or(|s| s.0 != i) {
                self.stretcher = Some((i, Stretcher::new(p.start as f64 + on as f64 * speed, speed)));
            }
            let (tape, s) = (&mut self.tape, self.stretcher.as_mut().expect("made above"));
            // Nothing that was cut out may be heard, not even a trace.
            s.1.read(&mut self.block, &mut |at, to| {
                to.fill([0.0; 2]);
                let len = to.len() as i64;
                let (a, b) = ((p.start as i64 - at).clamp(0, len), (p.end as i64 - at).clamp(0, len));
                if a < b { tape.read((at + a) as u64, &mut to[a as usize..b as usize], tracks) } else { Ok(()) }
            })?;
        }
        // Out of silence, it can begin at once.
        let mut now = self.loud.filter(|_| on > 0 || !p.soft_start).unwrap_or(loud);
        for v in &mut self.block {
            now += (loud - now).clamp(-SLOWLY, SLOWLY);
            *v = v.map(|v| v * now);
        }
        self.loud = Some(now);
        for (k, v) in self.block.iter_mut().enumerate() {
            let (after, left) = (on + k as u64, p.to - self.at - k as u64 - 1);
            let near = if p.soft_start { after } else { SOFT }.min(if p.soft_end { left } else { SOFT });
            if near < SOFT {
                let part = near as f32 / SOFT as f32;
                *v = v.map(|v| v * part);
            }
        }
        // A3, C9. No cut and no title card stops these.
        let was = self.more.replace(more).unwrap_or(more);
        match old {
            None => self.extra.add(self.at, &mut self.block, was, more)?,
            Some(mut old) => {
                let (mut a, mut b) = (vec![[0.0; 2]; n], vec![[0.0; 2]; n]);
                old.add(self.at, &mut a, was, was)?;
                self.extra.add(self.at, &mut b, more, more)?;
                for (i, v) in self.block.iter_mut().enumerate() {
                    let part = (i as f32 + 0.5) / n as f32;
                    *v = [0, 1].map(|c| v[c] + a[i][c] + (b[i][c] - a[i][c]) * part);
                }
            }
        }
        self.at += n as u64;
        Ok(true)
    }
}

/// Writes the sound of the whole video. Returns false when there is none.
pub fn mix(movie: &Movie, cuts: &Cuts, sounds: &Sounds, out: &Path) -> anyhow::Result<bool> {
    let Some(mut mixer) = Mixer::open(movie, cuts, sounds, 0)? else { return Ok(false) };
    let mut file = WavWriter::create(out, 2, RATE)?;
    let mut block = vec![0; BLOCK * 2];
    loop {
        let n = mixer.read(&mut block)?;
        if n == 0 {
            break;
        }
        file.write(&block[..n])?;
    }
    file.finish()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_is_measured_over_long_recordings_only() {
        let rate = 48_000.0 * 1.0002;
        // Readings are off by up to 4 ms, like the real ones.
        let noisy = |n: i32, step: f64| -> Vec<(f64, f64)> {
            (0..n).map(|i| {
                let t = f64::from(i) * step;
                (t, t * rate + f64::from(i * 7919 % 13 - 6) * 32.0)
            }).collect()
        };
        let long = fit(&noisy(1800, 1.0));
        assert_eq!(long.len(), 1);
        assert!((long[0].rate / rate - 1.0).abs() < 2e-6, "{}", long[0].rate);
        // Half an hour in, the error stays under a millisecond.
        assert!((long[0].at(1800.0) - 1800.0 * rate).abs() < 48.0);
        let short = fit(&noisy(20, 1.0));
        assert_eq!(short[0].rate, 48_000.0);
        assert!((short[0].at(10.0) - 10.0 * rate).abs() < 240.0);
    }

    #[test]
    fn a_stalled_device_does_not_shift_the_rest() {
        // Half a second of samples never came, 10 s into the recording.
        let r: Vec<(f64, f64)> = (0..30).map(|i| {
            let t = f64::from(i);
            (t, t * 48_000.0 - if i >= 10 { 24_000.0 } else { 0.0 })
        }).collect();
        let l = fit(&r);
        assert_eq!(l.len(), 2, "{l:?}");
        assert!((l[0].at(5.0) - 240_000.0).abs() < 1.0 && (l[1].at(20.0) - 936_000.0).abs() < 1.0);
        // One bad reading is ignored, also at either end.
        for bad in [0, 7, 29] {
            let mut r: Vec<(f64, f64)> = (0..30).map(|i| (f64::from(i), f64::from(i) * 48_000.0)).collect();
            r[bad].1 += 9_000.0;
            let l = fit(&r);
            assert_eq!(l.len(), 1, "{bad}: {l:?}");
            assert!((l[0].at(7.0) - 336_000.0).abs() < 1.0);
        }
    }

    #[test]
    fn sound_can_start_anywhere() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let mut w = WavWriter::create(&path, 1, RATE).unwrap();
        w.write(&(0..96_000).map(|n| (n % 30_000) as i16).collect::<Vec<_>>()).unwrap();
        w.finish().unwrap();
        let mut s = Source::open(&path, &[]).unwrap();
        for at in [70_000usize, 100, 40_000, 40_010, 0] {
            let mut out = vec![[0f32; 2]; 50];
            s.add(at as f64 / 48_000.0, &mut out, (1.0, 0.0)).unwrap();
            assert!((out[40][0] - ((at + 40) % 30_000) as f32).abs() < 1.0, "{at}: {}", out[40][0]);
        }
    }

    #[test]
    fn resampling_keeps_a_tone_clean() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let tone = |t: f64| (t * 1000.0 * std::f64::consts::TAU).sin() * 10_000.0;
        let rate = 48_000.0 * 1.0002;
        let mut w = WavWriter::create(&path, 1, RATE).unwrap();
        let samples: Vec<i16> = (0..rate as usize * 70).map(|n| tone(n as f64 / rate) as i16).collect();
        w.write(&samples).unwrap();
        w.finish().unwrap();
        let readings: Vec<(f64, f64)> = (0..70).map(|t| (f64::from(t), f64::from(t) * rate)).collect();
        let mut s = Source::open(&path, &readings).unwrap();
        let mut worst = 0f64;
        for block in 0..680 {
            let t = f64::from(block) * 0.1;
            let mut out = vec![[0f32; 2]; 4800];
            s.add(t, &mut out, (1.0, 0.0)).unwrap();
            for (i, v) in out.iter().enumerate().skip(if block == 0 { 100 } else { 0 }) {
                assert_eq!(v[0], v[1]);
                worst = worst.max((f64::from(v[0]) - tone(t + i as f64 / 48_000.0)).abs());
            }
        }
        println!("worst error {worst:.1} of 10000");
        assert!(worst < 25.0, "{worst}");
    }
}
