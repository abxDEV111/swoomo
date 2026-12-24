//! Places both sound tracks on the timeline, corrects their drift against the
//! recording clock, and mixes them.

use crate::Movie;
use crate::stretch::Stretcher;
use std::path::Path;
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_project::{Cuts, Event, Rows, Track};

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
    /// One sound of one section, if there is one.
    pub fn of(movie: &Movie, index: usize, track: Track) -> anyhow::Result<Option<Self>> {
        let s = &movie.spans[index].section;
        let Some(name) = (if track == Track::Microphone { &s.microphone } else { &s.system }) else { return Ok(None) };
        let readings: Vec<(f64, f64)> = movie
            .events
            .iter()
            .filter_map(|e| match *e {
                Event::Clock { t, track: k, section, sample } if k == track && section as usize == index => {
                    Some(((t - s.start_ns) as f64 / 1e9, sample as f64))
                }
                _ => None,
            })
            .collect();
        Self::open(&movie.project.media(name)?, &readings).map(Some)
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
        Ok(Self { file, channels, lines: fit(readings), kept: vec![], start: 0, filter: filter() })
    }

    /// Loads the file up to sample `end` and forgets what lies before `begin`.
    fn load(&mut self, begin: i64, end: i64) -> anyhow::Result<()> {
        let begin = begin.max(0);
        if begin < self.start || begin > self.start + (self.kept.len() / self.channels) as i64 {
            self.kept.clear();
            self.start = begin;
            self.file.seek(begin as u64)?;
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
        }
        Ok(())
    }

    /// Adds the sound heard from `t` on, in stereo.
    fn add(&mut self, t: f64, out: &mut [[f32; 2]]) -> anyhow::Result<()> {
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
                for (c, o) in o.iter_mut().enumerate() {
                    let c = c.min(self.channels - 1);
                    *o += f.iter().zip(first..).filter(|(_, i)| (0..have).contains(i)).map(|(f, i)| {
                        f * f32::from(self.kept[i as usize * self.channels + c])
                    }).sum::<f32>();
                }
            }
            done += n;
        }
        Ok(())
    }
}

/// The mixed sound of all sections, in recording time.
struct Tape {
    parts: Vec<Part>,
}

struct Part {
    from: u64,
    to: u64,
    sources: Vec<Source>,
}

fn sample(t: i64) -> u64 {
    (i128::from(t.max(0)) * i128::from(RATE) / 1_000_000_000) as u64
}

impl Tape {
    /// None if there is nothing to hear.
    fn open(movie: &Movie, rows: &Rows) -> anyhow::Result<Option<Self>> {
        let mut parts = vec![];
        for (index, span) in movie.spans.iter().enumerate() {
            let mut sources = vec![];
            for track in [Track::Microphone, Track::System].into_iter().filter(|t| !rows.sound(*t).hidden) {
                sources.extend(Source::of(movie, index, track)?);
            }
            // Count from the start of the video, so rounding never adds up.
            parts.push(Part { from: sample(span.start), to: sample(span.start + span.length), sources });
        }
        Ok(parts.iter().any(|p| !p.sources.is_empty()).then_some(Self { parts }))
    }

    /// Fills `out` with the sound from sample `at` on. Silence outside.
    fn read(&mut self, at: u64, out: &mut [[f32; 2]]) -> anyhow::Result<()> {
        out.fill([0.0; 2]);
        let end = at + out.len() as u64;
        for p in self.parts.iter_mut().filter(|p| p.from < end && at < p.to) {
            let (a, b) = (at.max(p.from), end.min(p.to));
            for block in (a..b).step_by(BLOCK) {
                let to = b.min(block + BLOCK as u64);
                for s in &mut p.sources {
                    s.add((block - p.from) as f64 / f64::from(RATE), &mut out[(block - at) as usize..(to - at) as usize])?;
                }
            }
        }
        Ok(())
    }
}

/// Sound that is faster than this could not be understood.
const FASTEST: f32 = 4.0;
/// Where something was cut out, the sound fades out and in for 4 ms. A sudden
/// step would be heard as a click.
const SOFT: u64 = 192;

/// The sound of the video, from any moment on.
pub struct Mixer {
    tape: Tape,
    clips: Vec<Piece>,
    /// The next sample, counted from the start of the video.
    at: u64,
    stretcher: Option<(usize, Stretcher)>,
    block: Vec<[f32; 2]>,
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
    pub fn open(movie: &Movie, cuts: &Cuts, rows: &Rows, from: i64) -> anyhow::Result<Option<Self>> {
        let Some(tape) = Tape::open(movie, rows)? else { return Ok(None) };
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
        Ok(Some(Self { tape, clips: clips.collect(), at: sample(from), stretcher: None, block: vec![] }))
    }

    /// Fills `out` with stereo samples. Returns how many were written, which
    /// is less only at the end.
    pub fn read(&mut self, out: &mut [i16]) -> anyhow::Result<usize> {
        let mut done = 0;
        while done + 1 < out.len() {
            let Some(i) = self.clips.iter().position(|p| self.at < p.to) else { break };
            let p = &self.clips[i];
            let n = BLOCK.min((out.len() - done) / 2).min((p.to - self.at) as usize);
            self.block.clear();
            self.block.resize(n, [0.0; 2]);
            let on = self.at - p.from;
            if p.speed == 1.0 {
                self.tape.read(p.start + on, &mut self.block)?;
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
                    if a < b { tape.read((at + a) as u64, &mut to[a as usize..b as usize]) } else { Ok(()) }
                })?;
            }
            for (k, v) in self.block.iter_mut().enumerate() {
                let (after, left) = (on + k as u64, p.to - self.at - k as u64 - 1);
                let near = if p.soft_start { after } else { SOFT }.min(if p.soft_end { left } else { SOFT });
                if near < SOFT {
                    let part = near as f32 / SOFT as f32;
                    *v = v.map(|v| v * part);
                }
            }
            // Two loud tracks together can go over: `as` limits them.
            for (o, v) in out[done..].iter_mut().zip(self.block.iter().flatten()) {
                *o = v.round() as i16;
            }
            self.at += n as u64;
            done += n * 2;
        }
        Ok(done)
    }
}

/// Writes the sound of the whole video. Returns false when there is none.
pub fn mix(movie: &Movie, cuts: &Cuts, rows: &Rows, out: &Path) -> anyhow::Result<bool> {
    let Some(mut mixer) = Mixer::open(movie, cuts, rows, 0)? else { return Ok(false) };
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
            s.add(at as f64 / 48_000.0, &mut out).unwrap();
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
            s.add(t, &mut out).unwrap();
            for (i, v) in out.iter().enumerate().skip(if block == 0 { 100 } else { 0 }) {
                assert_eq!(v[0], v[1]);
                worst = worst.max((f64::from(v[0]) - tone(t + i as f64 / 48_000.0)).abs());
            }
        }
        println!("worst error {worst:.1} of 10000");
        assert!(worst < 25.0, "{worst}");
    }
}
