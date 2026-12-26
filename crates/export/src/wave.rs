//! E6. How loud a sound is at every moment of the recording, for the timeline.

use crate::Movie;
use crate::sound::Source;
use anyhow::Context;
use std::fs;
use std::path::Path;
use swoomo_audio::WavReader;
use swoomo_project::Track;

/// One value for this much time.
const STEP: i64 = 5_000_000;
/// Every level has one value for so many of the level below.
const LESS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wave {
    levels: Vec<Vec<u8>>,
}

impl Wave {
    /// As it was recorded. `dir` is a folder to keep it in. None if there is no such
    /// sound. `go_on` returns false to stop.
    pub fn open(movie: &Movie, dir: Option<&Path>, track: Track, go_on: impl Fn() -> bool) -> anyhow::Result<Option<Self>> {
        if !movie.has_sound(track) {
            return Ok(None);
        }
        let saved = dir.map(|d| d.join(if track == Track::Microphone { "microphone.wave" } else { "system.wave" }));
        if let Some(v) = saved.as_ref().and_then(|f| fs::read(f).ok()).filter(|v| v.len() == Self::count(movie)) {
            return Ok(Some(Self::new(v)));
        }
        let Some(all) = Self::read(movie, track, go_on)? else { return Ok(None) };
        if let Some(f) = saved {
            // It is quick to make again, so trouble here does not matter.
            let part = f.with_extension(format!("{}.part", std::process::id()));
            if fs::write(&part, &all).and_then(|()| fs::rename(&part, &f)).is_err() {
                let _ = fs::remove_file(part);
            }
        }
        Ok(Some(Self::new(all)))
    }

    /// A3. A file of music as it is, in its own time. And how long it takes from one
    /// of its starts to the next.
    pub fn of_music(path: &Path, go_on: impl Fn() -> bool) -> anyhow::Result<Option<(Self, i64)>> {
        let round = crate::music::round_of(path).context("the music is damaged")?;
        let mut file = WavReader::open(path)?;
        let each = (i64::from(file.rate) * STEP / 1_000_000_000) as usize * usize::from(file.channels);
        let (mut all, mut block) = (vec![], vec![0; each * 1000]);
        loop {
            let n = file.read(&mut block)?;
            if n == 0 {
                break;
            }
            if !go_on() {
                return Ok(None);
            }
            all.extend(block[..n].chunks(each).map(|c| (c.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0) >> 7).min(255) as u8));
        }
        Ok(Some((Self::new(all), round)))
    }

    /// A8. A voice that was recorded afterwards, in the time of its file.
    pub fn of_take(movie: &Movie, file: &str, go_on: impl Fn() -> bool) -> anyhow::Result<Option<Self>> {
        let path = movie.project.voice().join(file);
        let count = (WavReader::open(&path)?.length() / STEP + 1) as usize;
        let mut source = Source::open(&path, &[])?;
        let mut all = vec![0; count];
        for (n, v) in all.iter_mut().enumerate() {
            if n % 1000 == 0 && !go_on() {
                return Ok(None);
            }
            let t = |n: usize| (n as i64 * STEP) as f64 / 1e9;
            *v = source.loudest(t(n), t(n + 1))?;
        }
        Ok(Some(Self::new(all)))
    }

    fn count(movie: &Movie) -> usize {
        (movie.length() / STEP + 1) as usize
    }

    fn read(movie: &Movie, track: Track, go_on: impl Fn() -> bool) -> anyhow::Result<Option<Vec<u8>>> {
        let count = Self::count(movie);
        let mut all = vec![0; count];
        for i in 0..movie.spans.len() {
            let Some(mut source) = Source::of(movie, i, track)? else { continue };
            let span = &movie.spans[i];
            let first = (span.start / STEP) as usize;
            let last = ((span.start + span.length) / STEP) as usize;
            for (n, v) in all[first..=last.min(count - 1)].iter_mut().enumerate() {
                if n % 1000 == 0 && !go_on() {
                    return Ok(None);
                }
                let t = |n: usize| (n as i64 * STEP) as f64 / 1e9;
                *v = source.loudest(t(n), t(n + 1))?;
            }
        }
        Ok(Some(all))
    }

    fn new(first: Vec<u8>) -> Self {
        let mut levels = vec![first];
        while let Some(l) = levels.last().filter(|l| l.len() > LESS) {
            let next = l.chunks(LESS).map(|c| c.iter().copied().max().unwrap_or(0)).collect();
            levels.push(next);
        }
        Self { levels }
    }

    /// The loudest moment between these two of the recording, from 0.0 to 1.0.
    pub fn loudest(&self, from: i64, to: i64) -> f32 {
        let (mut a, mut b) = ((from.max(0) / STEP) as usize, (to.max(0) as u64).div_ceil(STEP as u64) as usize);
        b = b.max(a + 1).min(self.levels[0].len());
        a = a.min(b.saturating_sub(1));
        let mut most = 0;
        // Single values at both ends, and larger steps in between.
        for level in &self.levels {
            while a < b && !a.is_multiple_of(LESS) {
                most = most.max(level[a]);
                a += 1;
            }
            while a < b && !b.is_multiple_of(LESS) {
                b -= 1;
                most = most.max(level[b]);
            }
            if a >= b {
                break;
            }
            (a, b) = (a / LESS, b / LESS);
        }
        f32::from(most) / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e6_the_loudest_moment_is_found_in_any_part() {
        let mut seed = 3_u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize
        };
        let all: Vec<u8> = (0..5000).map(|_| (next() % 200) as u8).collect();
        let w = Wave::new(all.clone());
        assert!(w.levels.len() > 3);
        for _ in 0..3000 {
            let (a, long) = (next() % 5000, 1 + next() % 1500);
            let b = (a + long).min(5000);
            let most = f32::from(*all[a..b].iter().max().unwrap()) / 255.0;
            assert_eq!(w.loudest(a as i64 * STEP, b as i64 * STEP), most, "{a} to {b}");
        }
        // Outside, and shorter than one value.
        assert_eq!(w.loudest(-9, 1), f32::from(all[0]) / 255.0);
        assert_eq!(w.loudest(i64::MAX / 2, i64::MAX), f32::from(all[4999]) / 255.0);
    }
}
