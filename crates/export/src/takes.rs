//! A8. Voices that were recorded afterwards: how they get into the project, where
//! they are heard, and where the recorded voice is silent because of them.
//!
//! In the project lies plain sound (`voice/<number>.wav`), whose first sample belongs
//! to the first moment of the part that was spoken. Which moment of the video that is
//! now, `voiced` in the project knows.

use crate::small::free;
use crate::sound::{Source, sample};
use crate::stretch::Stretcher;
use crate::{FREE, Movie};
use anyhow::{Context, ensure};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_project::{Cuts, Edit, Take, Voiced, voiced};

/// The ends of a voice are never a sudden step: 4 ms.
const SOFT: u64 = 192;
/// So long the recorded voice takes to go, and to come back: 10 ms.
const OVER: u64 = 480;
/// What is slower or faster could not be understood.
const SPEEDS: std::ops::RangeInclusive<f64> = 0.25..=4.0;
/// Samples handled at once.
const BLOCK: usize = 4800;

/// A part of the recording in which its voice is silent, in samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cover {
    from: u64,
    to: u64,
    /// The old voice goes and comes back softly there. Otherwise a cut is there.
    soft_from: bool,
    soft_to: bool,
}

impl Cover {
    /// Whether some of these samples lie in it.
    pub fn touches(&self, at: &Range<u64>) -> bool {
        self.from < at.end && at.start < self.to
    }

    /// How loud the recorded voice still is, from 0.0 to 1.0.
    pub fn left(&self, at: u64) -> f32 {
        if at < self.from || at >= self.to {
            return 1.0;
        }
        let near = if self.soft_from { at - self.from } else { OVER }.min(if self.soft_to { self.to - 1 - at } else { OVER });
        1.0 - near.min(OVER) as f32 / OVER as f32
    }
}

/// One place where a voice is heard.
#[derive(Debug, Clone, PartialEq)]
struct Stay {
    from: u64,
    to: u64,
    /// Which moment of the video its first moment is, in seconds, and which one of
    /// the file.
    start: f64,
    file: f64,
    speed: f64,
    soft_start: bool,
    soft_end: bool,
}

/// What is heard of one take.
#[derive(Clone)]
pub(crate) struct Speech {
    path: PathBuf,
    stays: Vec<Stay>,
}

impl Speech {
    pub fn is_same(&self, other: &Self) -> bool {
        self.path == other.path && self.stays == other.stays
    }

    /// Silent if its file cannot be read.
    pub fn open(&self) -> Said {
        let source = Source::open(&self.path, &[]);
        Said { source: source.inspect_err(|e| eprintln!("a voice is not heard: {e:#}")).ok(), stays: self.stays.clone(), stretcher: None, block: vec![] }
    }
}

/// The takes whose files are there. The others are as if they had never been.
pub fn takes_there(movie: &Movie, edit: &Edit) -> Vec<Take> {
    let there = |t: &&Take| WavReader::open(&movie.project.voice().join(&t.file)).is_ok_and(|w| w.rate == RATE && w.samples > 0);
    edit.takes.iter().filter(there).cloned().collect()
}

/// Where all of them are heard in the video, and where the recorded voice is not.
pub(crate) fn speeches(movie: &Movie, takes: &[Take], cuts: &Cuts) -> (Vec<Speech>, Vec<Cover>) {
    let all = voiced(takes, cuts);
    let speeches = takes.iter().enumerate().map(|(i, t)| {
        let mut stays: Vec<Stay> = vec![];
        for v in all.iter().filter(|v| v.take == i && SPEEDS.contains(&v.speed)) {
            let to = sample(v.place.end);
            match stays.last_mut().filter(|_| v.smooth) {
                Some(s) => s.to = to,
                None => stays.push(Stay { from: sample(v.place.start), to, start: v.place.start as f64 / 1e9, file: v.from as f64 / 1e9, speed: v.speed, soft_start: true, soft_end: true }),
            }
        }
        Speech { path: movie.project.voice().join(&t.file), stays }
    });
    (speeches.collect(), covers(&all, cuts))
}

fn covers(all: &[Voiced], cuts: &Cuts) -> Vec<Cover> {
    /// Rounding.
    const NEAR: i64 = 1000;
    let one = |(i, v): (usize, &Voiced)| {
        let r = v.recording.as_ref()?;
        let clip = &cuts.clips()[cuts.at(v.place.start + (v.place.end - v.place.start) / 2)];
        let soft_from = !v.follows && r.start - clip.start > NEAR;
        let soft_to = !all.get(i + 1).is_some_and(|n| n.follows) && clip.end - r.end > NEAR;
        // Beside a cut, no single sample of the old voice may be left.
        Some(Cover { from: sample(r.start) - u64::from(!soft_from && r.start > 0), to: sample(r.end) + u64::from(!soft_to), soft_from, soft_to })
    };
    let mut covers: Vec<Cover> = all.iter().enumerate().filter_map(one).collect();
    covers.sort_by_key(|c| c.from);
    covers
}

/// Whether the recorded voice is silent at a moment of the recording.
pub(crate) fn is_covered(covers: &[Cover], t: i64) -> bool {
    let at = sample(t);
    covers.iter().any(|c| (c.from..c.to).contains(&at))
}

/// Reads one take from any moment of the video on.
pub(crate) struct Said {
    source: Option<Source>,
    stays: Vec<Stay>,
    stretcher: Option<(usize, u64, Stretcher)>,
    block: Vec<[f32; 2]>,
}

impl Said {
    pub fn is_empty(&self) -> bool {
        self.source.is_none() || self.stays.is_empty()
    }

    /// Adds the voice from this sample of the video on. `loud` is how loud at first,
    /// and how much more with every sample.
    pub fn add(&mut self, at: u64, out: &mut [[f32; 2]], loud: (f32, f32)) -> anyhow::Result<()> {
        let Some(source) = &mut self.source else { return Ok(()) };
        let end = at + out.len() as u64;
        for (i, s) in self.stays.iter().enumerate().filter(|(_, s)| s.from < end && at < s.to) {
            let (a, b) = (at.max(s.from), end.min(s.to));
            self.block.clear();
            self.block.resize((b - a) as usize, [0.0; 2]);
            let second = |k: u64| s.file + (k as f64 / f64::from(RATE) - s.start) * s.speed;
            if s.speed == 1.0 {
                source.add(second(a), &mut self.block, (1.0, 0.0))?;
            } else {
                if self.stretcher.as_ref().is_none_or(|t| (t.0, t.1) != (i, a)) {
                    self.stretcher = Some((i, a, Stretcher::new(second(a) * f64::from(RATE), s.speed)));
                }
                let t = self.stretcher.as_mut().expect("made above");
                t.1 = b;
                // Nothing that belongs to another part may be heard.
                let own = (s.file * f64::from(RATE)) as i64..(second(s.to) * f64::from(RATE)) as i64;
                t.2.read(&mut self.block, &mut |from, to| {
                    to.fill([0.0; 2]);
                    let len = to.len() as i64;
                    let (x, y) = ((own.start - from).clamp(0, len), (own.end - from).clamp(0, len));
                    if x < y { source.add((from + x) as f64 / f64::from(RATE), &mut to[x as usize..y as usize], (1.0, 0.0)) } else { Ok(()) }
                })?;
            }
            for (k, v) in (a..b).zip(&self.block) {
                let near = if s.soft_start { k - s.from } else { SOFT }.min(if s.soft_end { s.to - 1 - k } else { SOFT }).min(SOFT);
                let n = (k - at) as usize;
                let how = near as f32 / SOFT as f32 * (loud.0 + loud.1 * n as f32);
                out[n] = [out[n][0] + v[0] * how, out[n][1] + v[1] * how];
            }
        }
        Ok(())
    }
}

/// Two at the same moment must not get the same name.
static ONE_BY_ONE: Mutex<()> = Mutex::new(());

/// Puts a voice into the project's folder for them. `raw` is what the microphone gave,
/// and `readings` say which of its samples was heard when, in seconds of the part
/// that was spoken. What comes out is exactly as long as `length`, and goes as fast
/// as the video, whatever the clock of the microphone does. Returns the name of the
/// file, which has never been there before: what is known about a file is found by it.
pub fn save_take(raw: &Path, readings: &[(f64, f64)], length: i64, folder: &Path) -> anyhow::Result<String> {
    ensure!(!readings.is_empty() && length > 0, "nothing was recorded");
    let samples = sample(length);
    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    ensure!(free(folder) > samples * 2 + FREE / 10, "there is not enough room on the disk");
    let mut source = Source::open(raw, readings)?;
    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let mut n = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_millis());
    while folder.join(format!("{n}.wav")).exists() || folder.join(format!("{n}.part")).exists() {
        n += 1;
    }
    let (part, file) = (folder.join(format!("{n}.part")), format!("{n}.wav"));
    let write = || -> anyhow::Result<()> {
        let mut w = WavWriter::create(&part, 1, RATE)?;
        let mut block = vec![[0f32; 2]; BLOCK];
        for at in (0..samples).step_by(BLOCK) {
            let block = &mut block[..BLOCK.min((samples - at) as usize)];
            block.fill([0.0; 2]);
            source.add(at as f64 / f64::from(RATE), block, (1.0, 0.0))?;
            w.write(&block.iter().map(|v| v[0].round() as i16).collect::<Vec<_>>())?;
        }
        // It cannot be recorded again like this, so it has to be on the disk.
        w.finish()?.sync_all()?;
        fs::rename(&part, folder.join(&file))?;
        Ok(())
    };
    let mut write = write;
    if let Err(e) = write() {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    Ok(file)
}

/// Deletes voices that a project does not use any more, and in `cache` the
/// cleaned copies of voices that older versions of Swoomo made. Call it before anybody can undo something. New files stay, because someone
/// may be about to use them.
pub fn clear_takes(folder: &Path, cache: Option<&Path>, used: &[Take]) {
    const NEW: Duration = Duration::from_secs(60);
    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let used: Vec<&str> = used.iter().filter_map(|t| t.file.strip_suffix(".wav")).collect();
    let clear = |folder: &Path, begin: &str, ends: &[&str], used: &[&str]| {
        for e in fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = e.file_name();
            let Some(own) = name.to_str().and_then(|n| n.strip_prefix(begin)).and_then(|n| ends.iter().find_map(|e| n.strip_suffix(e))) else { continue };
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > NEW));
            // Only names that we give.
            if old && !own.is_empty() && own.bytes().all(|b| b.is_ascii_digit()) && !used.contains(&own) {
                let _ = fs::remove_file(e.path());
            }
        }
    };
    clear(folder, "", &[".wav", ".part"], &used);
    if let Some(c) = cache {
        clear(c, "voice-", &[".wav", ".talk"], &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a8_the_old_voice_goes_and_comes_back_softly() {
        let c = Cover { from: 1000, to: 5000, soft_from: true, soft_to: false };
        assert_eq!([c.left(999), c.left(1000), c.left(1240), c.left(1480), c.left(4999), c.left(5000)], [1.0, 1.0, 0.5, 0.0, 0.0, 1.0]);
        let c = Cover { soft_to: true, ..c };
        assert_eq!([c.left(4000), c.left(4759), c.left(4999)], [0.0, 0.5, 1.0]);
        assert!(c.touches(&(4999..9000)) && !c.touches(&(5000..9000)) && !c.touches(&(0..1000)));
    }

    #[test]
    fn a8_what_nobody_uses_goes() {
        let t = tempfile::tempdir().unwrap();
        let (voice, cache) = (t.path().join("voice"), t.path().join("cache"));
        fs::create_dir_all(&voice).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let old = |p: PathBuf| {
            fs::write(&p, "x").unwrap();
            fs::File::options().write(true).open(p).unwrap().set_modified(SystemTime::now() - Duration::from_secs(99)).unwrap();
        };
        for f in ["1.wav", "2.wav", "3.part", "mine.wav"] {
            old(voice.join(f));
        }
        for f in ["voice-1.wav", "voice-1.talk", "0-1.mkv", "microphone.wave"] {
            old(cache.join(f));
        }
        fs::write(voice.join("4.wav"), "new").unwrap();
        let take = Take::new("1.wav".into(), &(0..1_000_000_000), &Cuts::new(&[], 9_000_000_000));
        clear_takes(&voice, Some(&cache), &[take]);
        let names = |p: &Path| {
            let mut all: Vec<String> = fs::read_dir(p).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            all.sort();
            all
        };
        assert_eq!(names(&voice), ["1.wav", "4.wav", "mine.wav"]);
        assert_eq!(names(&cache), ["0-1.mkv", "microphone.wave"]);
    }
}
