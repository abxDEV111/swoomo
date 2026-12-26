//! A3. Where somebody speaks, so that the music can get quieter there. This only
//! listens: a voice always sounds as it was recorded.
//!
//! Somebody speaks where it is clearly louder than the quiet moments around it. So
//! noise that is always there, such as a fan, is no voice, and neither is a click.

use crate::Movie;
use crate::sound::Source;
use std::collections::BTreeMap;
use std::sync::Arc;
use swoomo_audio::WavReader;
use swoomo_project::Track;

/// There is one answer for each 10 ms.
const STEP: i64 = 10_000_000;
/// The quiet moments are looked for in so many steps at once: 10 s, and those before
/// and after them.
const AROUND: usize = 1000;
/// So much louder than these is a voice: 8 dB.
const OVER: f32 = 2.5;
/// But not what is so much quieter than the loudest words: 28 dB.
const UNDER: f32 = 0.04;
/// And nothing is a voice below this: −66 dB.
const LEAST: f32 = 16.0;
/// A shorter gap belongs to the word, and something shorter than a word is a click or
/// a cough, in steps.
const GAP: usize = 5;
const WORD: usize = 12;

/// Whether someone speaks in each 10 ms of a sound.
pub struct Talk(Vec<bool>);

/// Everybody who speaks in a video. What is not in here yet, nobody has listened to.
#[derive(Clone, Default)]
pub struct Talks {
    /// The microphone, by the time of the recording.
    pub recorded: Option<Arc<Talk>>,
    /// A8. What was spoken afterwards, by the name of its file and by its own time.
    pub takes: BTreeMap<String, Arc<Talk>>,
}

impl Talk {
    /// The microphone of a recording. None if `go_on` said no.
    pub fn of_recording(movie: &Movie, mut go_on: impl FnMut() -> bool) -> anyhow::Result<Option<Self>> {
        let mut all = vec![0.0; (movie.length() / STEP + 1) as usize];
        for (i, span) in movie.spans.iter().enumerate() {
            let Some(mut source) = Source::of(movie, i, Track::Microphone)? else { continue };
            let (first, last) = ((span.start / STEP) as usize, ((span.start + span.length) / STEP) as usize);
            if !listen(&mut source, &mut all[first..=last], &mut go_on)? {
                return Ok(None);
            }
        }
        Ok(Some(Self::new(&all)))
    }

    /// A8. A voice that was spoken afterwards.
    pub fn of_take(movie: &Movie, file: &str, mut go_on: impl FnMut() -> bool) -> anyhow::Result<Option<Self>> {
        let path = movie.project.voice().join(file);
        let mut all = vec![0.0; (WavReader::open(&path)?.length() / STEP + 1) as usize];
        Ok(listen(&mut Source::open(&path, &[])?, &mut all, &mut go_on)?.then(|| Self::new(&all)))
    }

    /// `loud` is how loud each step is.
    fn new(loud: &[f32]) -> Self {
        // A moment without any sound is not quiet: the microphone was off.
        let part = |all: &[f32], part: f32| {
            let mut v: Vec<f32> = all.iter().copied().filter(|v| *v >= 1.0).collect();
            v.sort_by(f32::total_cmp);
            v.get(((v.len() as f32 * part) as usize).min(v.len().saturating_sub(1))).copied().unwrap_or(0.0)
        };
        let least = LEAST.max(part(loud, 0.95) * UNDER);
        let mut talk = Vec::with_capacity(loud.len());
        for (i, here) in loud.chunks(AROUND).enumerate() {
            let around = &loud[(i * AROUND).saturating_sub(AROUND)..((i + 2) * AROUND).min(loud.len())];
            let from = least.max(part(around, 0.1) * OVER);
            talk.extend(here.iter().map(|v| *v > from));
        }
        let silent = |r: &[bool]| !r[0];
        talk.chunk_by_mut(|a, b| a == b).filter(|r| silent(r) && r.len() <= GAP).for_each(|r| r.fill(true));
        talk.chunk_by_mut(|a, b| a == b).filter(|r| !silent(r) && r.len() < WORD).for_each(|r| r.fill(false));
        Self(talk)
    }

    /// Whether someone speaks at this moment.
    pub fn at(&self, t: i64) -> bool {
        self.0.get((t.max(0) / STEP) as usize).copied().unwrap_or(false)
    }
}

/// Finds out how loud each step is. False if `go_on` said no.
fn listen(source: &mut Source, all: &mut [f32], go_on: &mut dyn FnMut() -> bool) -> anyhow::Result<bool> {
    for (n, v) in all.iter_mut().enumerate() {
        if n % 1000 == 0 && !go_on() {
            return Ok(false);
        }
        let t = |n: usize| (n as i64 * STEP) as f64 / 1e9;
        let part = source.part(t(n), t(n + 1))?;
        *v = (part.iter().map(|v| f32::from(*v).powi(2)).sum::<f32>() / part.len().max(1) as f32).sqrt();
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How loud it is, for how many seconds.
    fn talk(parts: &[(f32, f32)]) -> Vec<bool> {
        // Noise is never even.
        let loud: Vec<f32> = parts.iter().flat_map(|(loud, long)| (0..(long * 100.0) as usize).map(move |i| loud * (1.0 + (i * 7919 % 13) as f32 / 40.0))).collect();
        Talk::new(&loud).0
    }

    #[test]
    fn a3_a_voice_is_louder_than_what_is_always_there() {
        let part = |v: &[bool]| v.iter().filter(|v| **v).count();
        for noise in [1.5, 5.0, 60.0, 400.0] {
            // A word, a click, and two words with a short gap between them.
            let t = talk(&[(noise, 5.0), (3000.0, 0.5), (noise, 3.0), (9000.0, 0.04), (noise, 3.0), (3000.0, 0.3), (noise, 0.05), (3000.0, 0.3), (noise, 5.0)]);
            assert_eq!((part(&t[..500]), part(&t[500..550]), part(&t[550..1154]), part(&t[1154..1219]), part(&t[1219..])), (0, 50, 0, 65, 0), "{noise}");
        }
        // Nobody speaks, but a fan runs, and later a louder one.
        assert_eq!(part(&talk(&[(300.0, 60.0)])), 0);
        assert!(part(&talk(&[(100.0, 60.0), (400.0, 60.0)])) < 2500, "it gets used to that");
        assert_eq!((part(&talk(&[(0.0, 9.0)])), talk(&[]).len()), (0, 0));
        let t = Talk::new(&[]);
        assert!(!t.at(-1) && !t.at(9_000_000_000));
    }
}
