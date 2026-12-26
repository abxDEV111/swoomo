//! A2. The microphone without its noise. To make it takes about a second for each
//! minute and a half, so it is done once, and the result lies in files of its own.
//! What the modes do with it is quick, and happens while it plays.
//!
//! ```text
//! voice-0.wav     the sound of the first section, with the same times
//! voice-0.talk    how likely each 10 ms of it are a voice, from 0 to 255
//! ```

use crate::Movie;
use crate::small::free;
use anyhow::{Context, bail, ensure};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use swoomo_audio::{WavReader, WavWriter};
use swoomo_project::Voice;
use swoomo_voice::{CLEAN, Cleaned, LOUD, Listener, PODCAST, RATE, STEP, Shaper, Sound, clean, curve, seconds};

/// Each thread cleans this many steps at once: half a minute.
const PART: u64 = 3000;
/// Who says less than this in a whole recording, in seconds, does not speak.
const LEAST: f64 = 0.5;
/// Samples read at once.
const BLOCK: usize = 9600;

/// The cleaned microphone of a whole recording.
pub struct Spoken {
    /// For each section its file, and its first step in all of them together.
    files: Vec<Option<(PathBuf, usize)>>,
    /// Of all sections, one after the other.
    talk: Vec<u8>,
    /// How loud each moment has to be, for each mode.
    curves: [OnceLock<Arc<[f32]>>; 3],
}

fn mode(voice: Voice) -> Option<(usize, Sound)> {
    match voice {
        Voice::Off => None,
        Voice::Clean => Some((0, CLEAN)),
        Voice::Podcast => Some((1, PODCAST)),
        Voice::Loud => Some((2, LOUD)),
    }
}

impl Spoken {
    /// Makes what is missing in this folder. `spare` is how much room the disk must
    /// keep. Calls `go_on` a few times a second with 0.0 to 1.0, and returns None
    /// once that says no.
    pub fn make(movie: &Movie, dir: &Path, spare: u64, threads: usize, go_on: &mut dyn FnMut(f32) -> bool) -> anyhow::Result<Option<Self>> {
        let mut all = vec![];
        for (i, span) in movie.spans.iter().enumerate() {
            let Some(name) = &span.section.microphone else {
                all.push(None);
                continue;
            };
            let from = movie.project.media(name)?;
            let steps = WavReader::open(&from)?.samples.div_ceil(STEP as u64);
            all.push(Some((from, dir.join(format!("voice-{i}.wav")), steps)));
        }
        let whole: u64 = all.iter().flatten().map(|a| a.2).sum();
        let (done, mut files, mut talk) = (AtomicU64::new(0), vec![], vec![]);
        for file in all {
            let Some((from, to, steps)) = file else {
                files.push(None);
                continue;
            };
            let new = match there(&to, steps) {
                Some(t) => {
                    done.fetch_add(steps, Relaxed);
                    t
                }
                None => {
                    ensure!(free(dir) > steps * STEP as u64 * 2 + spare, "there is not enough room on the disk");
                    let go_on = &mut || go_on(done.load(Relaxed) as f32 / whole.max(1) as f32);
                    let Some(t) = clean_file(&from, &to, steps, threads.max(1), &done, go_on)? else { return Ok(None) };
                    t
                }
            };
            files.push(Some((to, talk.len())));
            talk.extend(new);
        }
        Ok(Some(Self { files, talk, curves: Default::default() }))
    }

    /// Whether anybody speaks. If not, the microphone stays as it was recorded.
    /// Whoever wants to hear it wants just that noise.
    pub fn speaks(&self) -> bool {
        seconds(&self.talk) >= LEAST
    }

    /// Its files are there. Somebody may have deleted all copies.
    pub fn is_there(&self) -> bool {
        self.files.iter().flatten().all(|f| f.0.is_file())
    }

    /// Whether this mode can be heard at once.
    pub fn is_ready(&self, voice: Voice) -> bool {
        mode(voice).is_none_or(|m| self.curves[m.0].get().is_some())
    }

    /// Finds out how loud each moment has to be. For an hour, that takes about four
    /// seconds. False if `go_on` said no.
    pub fn listen(&self, voice: Voice, go_on: &dyn Fn() -> bool) -> anyhow::Result<bool> {
        let Some((n, sound)) = mode(voice).filter(|m| self.curves[m.0].get().is_none()) else { return Ok(true) };
        let mut l = Listener::new(sound);
        let mut block = vec![0; BLOCK];
        for (path, _) in self.files.iter().flatten() {
            let mut file = WavReader::open(path)?;
            l.section();
            loop {
                let n = file.read(&mut block)?;
                if n == 0 {
                    break;
                }
                if !go_on() {
                    return Ok(false);
                }
                l.listen(&block[..n]);
            }
        }
        let _ = self.curves[n].set(curve(&l.finish(), &self.talk, &sound).into());
        Ok(true)
    }

    /// A3. How likely each 10 ms of the microphone's file of a section are a voice.
    pub(crate) fn talk(&self, section: usize) -> Option<&[u8]> {
        let first = self.files.get(section)?.as_ref()?.1;
        let end = self.files[section + 1..].iter().flatten().next().map_or(self.talk.len(), |f| f.1);
        Some(&self.talk[first..end])
    }

    /// The file for a section, and what has to happen to its samples.
    pub(crate) fn part(&self, section: usize, voice: Voice) -> Option<(&Path, Shaper)> {
        let ((path, first), (n, sound)) = (self.files.get(section)?.as_ref()?, mode(voice)?);
        const TICKS: usize = STEP / Shaper::TICK;
        Some((path, Shaper::new(sound, self.curves[n].get()?.clone(), first * TICKS)))
    }
}

/// What is known about a file that was made before, if all of it is there.
fn there(wav: &Path, steps: u64) -> Option<Vec<u8>> {
    let talk = fs::read(wav.with_extension("talk")).ok().filter(|t| t.len() as u64 == steps)?;
    WavReader::open(wav).ok().filter(|r| (r.channels, r.rate, r.samples) == (1, RATE, steps * STEP as u64)).map(|_| talk)
}

/// Deletes the file, unless it got its real name.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Cleans one file with several threads. Counts the steps in `done`. None if
/// `go_on` said no.
fn clean_file(from: &Path, to: &Path, steps: u64, threads: usize, done: &AtomicU64, go_on: &mut dyn FnMut() -> bool) -> anyhow::Result<Option<Vec<u8>>> {
    let new = Unfinished(to.with_extension(format!("{}.part", std::process::id())));
    let _ = fs::remove_file(&new.0);
    let mut file = WavWriter::create(&new.0, 1, RATE)?;
    let (parts, next, stop) = (steps.div_ceil(PART), AtomicU64::new(0), AtomicBool::new(false));
    let talk = std::thread::scope(|scope| {
        let (give, take) = sync_channel(threads);
        for _ in 0..threads.min(parts as usize) {
            let (give, next, stop) = (give.clone(), &next, &stop);
            scope.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Relaxed);
                    if i >= parts || stop.load(Relaxed) || give.send((i, clean_part(from, i, steps, stop, done))).is_err() {
                        return;
                    }
                }
            });
        }
        drop(give);
        // They may come in another order.
        let (mut early, mut n, mut talk, mut rest) = (BTreeMap::<u64, Cleaned>::new(), 0, vec![], vec![]);
        let mut write = || -> anyhow::Result<Option<Vec<u8>>> {
            while n < parts {
                match take.recv_timeout(Duration::from_millis(100)) {
                    Ok((i, part)) => drop(early.insert(i, part?)),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => bail!("the voice threads stopped"),
                }
                while let Some(mut part) = early.remove(&n) {
                    n += 1;
                    // The part before goes over into this one.
                    for (k, (s, r)) in part.samples.iter_mut().zip(&rest).enumerate() {
                        let v = (k as f32 + 0.5) / STEP as f32;
                        *s = (f32::from(*r) * (1.0 - v) + f32::from(*s) * v).round() as i16;
                    }
                    let own = if n < parts { PART as usize } else { part.talk.len() };
                    rest = part.samples.split_off(own * STEP);
                    file.write(&part.samples)?;
                    talk.extend_from_slice(&part.talk[..own]);
                }
                if !go_on() {
                    return Ok(None);
                }
            }
            Ok(Some(std::mem::take(&mut talk)))
        };
        let written = write();
        // Threads that still work have to end.
        stop.store(true, Relaxed);
        drop(take);
        written
    })?;
    let Some(talk) = talk else { return Ok(None) };
    file.finish()?;
    // This one first: once the sound is there, everything is.
    fs::write(to.with_extension("talk"), &talk).with_context(|| format!("cannot write {}", to.display()))?;
    fs::rename(&new.0, to)?;
    Ok(Some(talk))
}

/// Part `i`, and one step more for going over into the next one.
fn clean_part(from: &Path, i: u64, steps: u64, stop: &AtomicBool, done: &AtomicU64) -> anyhow::Result<Cleaned> {
    let mut file = WavReader::open(from)?;
    let channels = usize::from(file.channels);
    let (mut at, mut raw) = (0, vec![0; STEP * channels]);
    let range = i * PART..((i + 1) * PART + 1).min(steps);
    let end = (i + 1) * PART;
    clean(range.clone(), &mut |place, out| {
        if stop.load(Relaxed) {
            bail!("cancelled");
        }
        if place != at {
            file.seek(place)?;
        }
        at = place + out.len() as u64;
        let n = file.read(&mut raw)?;
        raw[n..].fill(0);
        for (o, s) in out.iter_mut().zip(raw.chunks(channels)) {
            *o = (s.iter().map(|v| i32::from(*v)).sum::<i32>() / channels as i32) as i16;
        }
        if (range.start..end.min(steps)).contains(&(place / STEP as u64)) {
            done.fetch_add(1, Relaxed);
        }
        Ok(())
    })
}
