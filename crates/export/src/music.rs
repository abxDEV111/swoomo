//! A3. The user's own music: how it gets into the project, when it gets quieter,
//! and how it begins again.
//!
//! FFmpeg reads the file once, when it is added. In the project lies plain sound
//! (`music/1.wav`), so that the preview and the export only have to read samples.

use crate::small::{FREE, free};
use crate::takes::{is_covered, speeches, takes_there};
use crate::voice::Talks;
use crate::{Movie, ffmpeg};
use anyhow::{Context, bail, ensure};
use std::fs;
use std::io::Read;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use swoomo_audio::{RATE, WavReader};
use swoomo_project::{Cuts, Edit, Music, voiced};

/// No video needs more, and an hour already takes 700 MB.
const MOST: u32 = 3600;
/// Shorter things are no music.
const LEAST: u64 = RATE as u64 / 2;
/// Where it begins again, the end and the start sound together for 30 ms.
const JOIN: u64 = RATE as u64 * 30 / 1000;
/// It fades out over this much time.
const FADE: i64 = 3_000_000_000;
/// Without that, its end is no sudden step either.
const SOFT: i64 = 10_000_000;

/// A3. Music that is in the project now.
#[derive(Debug, Clone, PartialEq)]
pub struct AddedMusic {
    /// For `Music::file`.
    pub file: String,
    /// For `Music::name`.
    pub name: String,
}

/// Two at the same moment must not get the same name.
static ONE_BY_ONE: Mutex<()> = Mutex::new(());

fn numbered(folder: &Path) -> Vec<(u32, String)> {
    let names = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    names.filter_map(|n| Some((n.strip_suffix(".wav")?.parse().ok()?, n))).collect()
}

/// Deletes the file, unless it got its real name.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Puts a piece of music into this folder of a project. `go_on` is asked all the
/// time, and stops it with false.
pub fn add_music(from: &Path, folder: &Path, go_on: &mut dyn FnMut() -> bool) -> anyhow::Result<AddedMusic> {
    // FFmpeg takes a short one like "10:30.mp3" for an address.
    let from = &std::path::absolute(from)?;
    fs::File::open(from).with_context(|| format!("cannot read {}", from.display()))?;
    fs::create_dir_all(folder).with_context(|| format!("cannot create {}", folder.display()))?;
    static TIMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = TIMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let new = Unfinished(folder.join(format!("{}-{n}.part", std::process::id())));
    let mut c = Command::new(ffmpeg()?);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"]).arg(from);
    // Nothing else that is in the file comes along, such as a picture.
    c.args(["-map", "0:a:0", "-map_metadata", "-1", "-af", "aresample=48000,aformat=channel_layouts=stereo|mono", "-t", &MOST.to_string()]);
    c.args(["-c:a", "pcm_s16le", "-bitexact", "-f", "wav"]).arg(&new.0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = c.spawn().context("cannot start FFmpeg")?;
    let why = loop {
        if child.try_wait()?.is_some() {
            break None;
        }
        if !go_on() {
            break Some("cancelled");
        }
        // A full disk is a problem for everything else on it.
        if free(folder) < FREE / 10 {
            break Some("there is not enough room on the disk");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    if let Some(why) = why {
        let _ = child.kill();
        let _ = child.wait();
        bail!(why);
    }
    // If it broke off, what came until then is better than nothing.
    let good = WavReader::open(&new.0).is_ok_and(|w| w.samples >= LEAST);
    ensure!(good, "there is no music in this file that can be read");

    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let all = numbered(folder);
    let same = all.iter().find(|(_, f)| same(&folder.join(f), &new.0));
    let file = match same {
        Some((_, f)) => f.clone(),
        None => {
            // Never a name from before: an open window remembers its wave by it.
            let f = format!("{}.wav", all.iter().map(|a| a.0).max().unwrap_or(0).wrapping_add(1));
            fs::rename(&new.0, folder.join(&f))?;
            f
        }
    };
    let name = from.file_name().unwrap_or_default().to_string_lossy().into_owned();
    Ok(AddedMusic { file, name })
}

/// Whether two files are the same, byte by byte.
fn same(a: &Path, b: &Path) -> bool {
    let long = |p: &Path| fs::metadata(p).map(|m| m.len()).ok();
    if long(a).is_none() || long(a) != long(b) {
        return false;
    }
    let (Ok(mut a), Ok(mut b)) = (fs::File::open(a), fs::File::open(b)) else { return false };
    let (mut x, mut y) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let Ok(n) = a.read(&mut x) else { return false };
        if n == 0 {
            return true;
        }
        if b.read_exact(&mut y[..n]).is_err() || x[..n] != y[..n] {
            return false;
        }
    }
}

/// Deletes music that a project does not use any more. It is large. Call it
/// before anybody can undo something. New files stay, because someone may be about
/// to use them.
pub fn clear_music(folder: &Path, used: Option<&str>) {
    const NEW: Duration = Duration::from_secs(60);
    let _one = ONE_BY_ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let names = fs::read_dir(folder).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    for file in names.filter(|f| (f.ends_with(".wav") || f.ends_with(".part")) && Some(&**f) != used) {
        let path = folder.join(file);
        let changed = path.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::now());
        if changed.elapsed().is_ok_and(|e| e > NEW) {
            let _ = fs::remove_file(path);
        }
    }
}

/// How often something is asked about the voice in a second.
const STEPS: i64 = 100;
const STEP: i64 = 1_000_000_000 / STEPS;
/// How quiet the music gets under a voice: 12 dB less.
const UNDER: f32 = 0.251;
/// It gets there in this many steps, and just when the voice begins.
const DOWN: usize = 30;
/// It waits so long whether the voice goes on, and then takes this many steps to
/// come back.
const WAIT: usize = 60;
const UP: usize = 100;

/// A3. How loud the music is at every moment of the video, because of someone who
/// speaks.
#[derive(Debug, Clone, PartialEq)]
pub struct Quieter(Vec<f32>);

impl Quieter {
    /// Whether these settings need it.
    pub fn is_wanted(edit: &Edit) -> bool {
        edit.music.as_ref().is_some_and(|m| m.quieter) && !edit.rows.music.hidden && !edit.rows.microphone.hidden && edit.sound.microphone > 0.0
    }

    /// Nobody hears a voice in a title card, in a silent segment, or in one that is
    /// too fast.
    pub fn new(movie: &Movie, edit: &Edit, cuts: &Cuts, talks: &Talks) -> Self {
        let takes = takes_there(movie, edit);
        let covers = speeches(movie, &takes, cuts).1;
        let said = talks.recorded.as_ref().filter(|_| edit.sound.recorded);
        let mut talk = vec![false; (cuts.length() / STEP + 1) as usize];
        for (i, c) in cuts.clips().iter().enumerate().filter(|c| crate::sound::is_heard(c.1) && c.1.volume > 0.0) {
            let place = cuts.place(i);
            for v in talk.iter_mut().enumerate().skip((place.start / STEP) as usize).take(((place.end - place.start) / STEP) as usize) {
                let t = c.start + ((v.0 as i64 * STEP + STEP / 2 - place.start) as f64 * f64::from(c.speed)) as i64;
                *v.1 |= said.is_some_and(|s| s.at(t)) && !is_covered(&covers, t);
            }
        }
        // A8. These are heard everywhere.
        for v in voiced(&takes, cuts).iter().filter(|v| takes[v.take].volume > 0.0) {
            let Some(said) = talks.takes.get(&takes[v.take].file) else { continue };
            for n in (v.place.start / STEP)..=(v.place.end / STEP) {
                let t = (n * STEP + STEP / 2).clamp(v.place.start, v.place.end - 1);
                talk[n as usize] |= said.at(v.at(t));
            }
        }
        Self::under(&talk)
    }

    /// `talk` is whether someone speaks in each step.
    fn under(talk: &[bool]) -> Self {
        // 0.0 is as loud as usual, and 1.0 as quiet as under a voice.
        let mut deep = vec![0f32; talk.len()];
        let (mut now, mut wait) = (0f32, 0);
        for (d, t) in deep.iter_mut().zip(talk) {
            if *t {
                (now, wait) = (1.0, WAIT);
            } else if wait > 0 {
                wait -= 1;
            } else {
                now = (now - 1.0 / UP as f32).max(0.0);
            }
            *d = now;
        }
        // And backwards, so that it is already quiet when a voice begins.
        let mut next = 0f32;
        for d in deep.iter_mut().rev() {
            next = (next - 1.0 / DOWN as f32).max(*d);
            *d = next;
        }
        Self(deep.iter().map(|d| UNDER.powf(d * d * (3.0 - 2.0 * d))).collect())
    }

    /// From 0.25 to 1.0, at a moment of the video.
    fn at(&self, t: i64) -> f32 {
        let i = (t.max(0) / STEP) as usize;
        let on = (t.max(0) % STEP) as f32 / STEP as f32;
        let v = |i: usize| self.0.get(i).or(self.0.last()).copied().unwrap_or(1.0);
        v(i) + (v(i + 1) - v(i)) * on
    }
}

/// A3. Where and how the music plays in the video. The timeline draws what it
/// says, and the mixer plays it.
#[derive(Debug, Clone, PartialEq)]
pub struct Course {
    pub place: Range<i64>,
    pub fades: bool,
    pub quieter: Option<Arc<Quieter>>,
}

impl Course {
    pub fn of(music: &Music, cuts: &Cuts, quieter: Option<Arc<Quieter>>) -> Self {
        Self { place: music.place(cuts), fades: music.fades, quieter: quieter.filter(|_| music.quieter) }
    }

    /// How loud it is at a moment of the video, besides its volume.
    pub fn loud(&self, t: i64) -> f32 {
        if !self.place.contains(&t) {
            return 0.0;
        }
        let long = if self.fades { FADE.min((self.place.end - self.place.start) / 2) } else { SOFT };
        let left = ((self.place.end - t) as f32 / long.max(1) as f32).min(1.0);
        // Ears take that for even.
        left * left * self.quieter.as_ref().map_or(1.0, |q| q.at(t))
    }
}

/// How long it takes from one start of the music to the next, in samples.
fn round(samples: u64) -> u64 {
    samples - JOIN.min(samples / 4)
}

/// The same in nanoseconds, for a file. None if it cannot be read.
pub(crate) fn round_of(path: &Path) -> Option<i64> {
    let w = open(path).ok()?;
    Some((round(w.samples) as i128 * 1_000_000_000 / i128::from(RATE)) as i64)
}

fn open(path: &Path) -> anyhow::Result<WavReader> {
    let w = WavReader::open(path)?;
    ensure!(matches!(w.channels, 1 | 2) && w.rate == RATE && w.samples > 0, "{} is damaged", path.display());
    Ok(w)
}

/// Reads the music from any moment on.
pub(crate) struct Tune {
    file: WavReader,
    /// The next sample that comes out of the file.
    next: u64,
    course: Course,
    /// Where the music begins in the video.
    from: u64,
    raw: Vec<i16>,
}

impl Tune {
    pub fn open(path: &Path, course: Course, from: u64) -> anyhow::Result<Self> {
        Ok(Self { file: open(path)?, next: 0, course, from, raw: vec![] })
    }

    /// Adds samples from `at` of the file on. `how` says how loud each one is.
    fn piece(&mut self, at: u64, out: &mut [[f32; 2]], how: impl Fn(usize) -> f32) -> anyhow::Result<()> {
        if self.next != at {
            self.file.seek(at)?;
        }
        let channels = usize::from(self.file.channels);
        self.raw.resize(out.len() * channels, 0);
        let n = self.file.read(&mut self.raw)?;
        self.next = at + (n / channels) as u64;
        for (i, (o, s)) in out.iter_mut().zip(self.raw[..n].chunks_exact(channels)).enumerate() {
            let k = how(i);
            *o = [o[0] + f32::from(s[0]) * k, o[1] + f32::from(s[channels - 1]) * k];
        }
        Ok(())
    }

    /// Adds the music from this sample of the video on. `loud` is how loud at
    /// first, and how much more with every sample.
    pub fn add(&mut self, at: u64, out: &mut [[f32; 2]], loud: (f32, f32)) -> anyhow::Result<()> {
        let skip = (self.from.saturating_sub(at) as usize).min(out.len());
        let whole = round(self.file.samples);
        let join = self.file.samples - whole;
        let mut done = skip;
        let ns = |s: u64| (i128::from(s) * 1_000_000_000 / i128::from(RATE)) as i64;
        let mut tune = vec![[0f32; 2]; out.len()];
        while done < out.len() {
            let on = at + done as u64 - self.from;
            if ns(at + done as u64) >= self.course.place.end {
                break;
            }
            let (times, q) = (on / whole, on % whole);
            let joins = times > 0 && q < join;
            let n = ((if joins { join } else { whole }) - q).min((out.len() - done) as u64) as usize;
            let part = |i: usize| (q as f32 + i as f32 + 0.5) / join as f32 * std::f32::consts::FRAC_PI_2;
            let here = &mut tune[done..done + n];
            if joins {
                // Both are the same loud together as each one alone.
                self.piece(whole + q, here, |i| part(i).cos())?;
                self.piece(q, here, |i| part(i).sin())?;
            } else {
                self.piece(q, here, |_| 1.0)?;
            }
            done += n;
        }
        for (i, (o, v)) in out.iter_mut().zip(tune).enumerate().skip(skip) {
            let k = (loud.0 + loud.1 * i as f32) * self.course.loud(ns(at + i as u64));
            *o = [o[0] + v[0] * k, o[1] + v[1] * k];
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_audio::WavWriter;

    #[test]
    fn a3_it_is_quiet_before_a_voice_begins_and_comes_back_softly() {
        // Two sentences with a short breath, and a word much later.
        let talk: Vec<bool> = (0..1500).map(|i| matches!(i, 200..400 | 450..600 | 1200..1230)).collect();
        let q = Quieter::under(&talk);
        let at = |i: i64| q.at(i * STEP);
        assert_eq!([at(0), at(165), at(900)], [1.0, 1.0, 1.0]);
        for i in (200..600).chain(1200..1230) {
            assert!((at(i) - UNDER).abs() < 1e-3, "{i} {}", at(i));
        }
        assert!((at(655) - UNDER).abs() < 1e-3 && at(700) > 0.3 && at(700) < 0.8 && at(765) > 0.999);
        // Never a sudden step, in either direction.
        assert!(q.0.windows(2).all(|w| (w[0] / w[1]).max(w[1] / w[0]) < 1.08));
    }

    /// A file in which every sample says its own number.
    fn numbers(path: &Path, samples: i16) {
        let _ = fs::remove_file(path);
        let mut w = WavWriter::create(path, 2, RATE).unwrap();
        w.write(&(0..samples).flat_map(|n| [n, -n]).collect::<Vec<_>>()).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn a3_it_begins_again_and_ends_in_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("1.wav");
        numbers(&path, 30_000);
        let whole = 30_000 - JOIN as usize;
        const MS: i64 = 1_000_000;
        // From one second on, for two seconds.
        let course = Course { place: 1000 * MS..3000 * MS, fades: false, quieter: None };
        let hear = |from: u64, block: usize, len: usize| {
            let mut t = Tune::open(&path, course.clone(), RATE.into()).unwrap();
            let mut all = vec![[0f32; 2]; len];
            for (i, b) in all.chunks_mut(block).enumerate() {
                t.add(from + (i * block) as u64, b, (1.0, 0.0)).unwrap();
            }
            all
        };
        let all = hear(0, 4800, 4 * RATE as usize);
        let at = |i: usize| all[RATE as usize + i];
        assert_eq!((all[47_999], at(0), at(700), at(whole - 1)), ([0.0; 2], [0.0; 2], [700.0, -700.0], [28_559.0, -28_559.0]));
        // The second and the third time.
        assert_eq!((at(whole + 5000), at(2 * whole + 9000)), ([5000.0, -5000.0], [9000.0, -9000.0]));
        // Between them, the end goes over into the start.
        assert!((at(whole)[0] - 28_560.0).abs() < 600.0 && at(whole + 1400)[0] < 7000.0);
        assert_eq!(all[3 * RATE as usize..], vec![[0.0; 2]; RATE as usize]);
        assert!(all[3 * RATE as usize - 1][0].abs() < 1.0);
        // It is the same from anywhere, and in any pieces.
        for (from, block) in [(0, 777), (RATE as u64 + whole as u64 + 500, 1000), (100_000, 4800)] {
            assert_eq!(hear(from, block, 40_000), all[from as usize..from as usize + 40_000], "{from}");
        }
    }

    #[test]
    fn a3_the_end_fades_out() {
        const S: i64 = 1_000_000_000;
        let c = Course { place: 0..20 * S, fades: true, quieter: None };
        assert_eq!([c.loud(0), c.loud(17 * S), c.loud(20 * S), c.loud(30 * S)], [1.0, 1.0, 0.0, 0.0]);
        assert!((c.loud(18 * S + S / 2) - 0.25).abs() < 1e-3);
        // A short one fades in its second half.
        let c = Course { place: 0..2 * S, ..c };
        assert_eq!((c.loud(S), c.loud(3 * S / 2)), (1.0, 0.25));
    }

    #[test]
    fn a3_a_file_is_added_once_and_goes_when_nobody_uses_it() {
        let t = tempfile::tempdir().unwrap();
        let (from, folder) = (t.path().join("10:30 My\u{7}song.wav"), t.path().join("p/music"));
        numbers(&from, 30_000);
        let a = add_music(&from, &folder, &mut || true).unwrap();
        assert_eq!(a, AddedMusic { file: "1.wav".into(), name: "10:30 My\u{7}song.wav".into() });
        assert_eq!(add_music(&from, &folder, &mut || true).unwrap(), a, "the same twice is one file");
        numbers(&from, 29_000);
        assert_eq!(add_music(&from, &folder, &mut || true).unwrap().file, "2.wav");
        assert_eq!(round_of(&folder.join("1.wav")), Some(((30_000 - JOIN) * 1_000_000_000 / u64::from(RATE)) as i64));
        // Not music, too short, not there, or nobody waits for it.
        fs::write(t.path().join("a.mp3"), "words").unwrap();
        numbers(&t.path().join("b.wav"), 100);
        for bad in ["a.mp3", "b.wav", "c.wav", "."] {
            assert!(add_music(&t.path().join(bad), &folder, &mut || true).is_err(), "{bad}");
        }
        assert!(add_music(&from, &folder, &mut || false).is_err());
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "nothing half finished stays");
        // New ones may still be needed.
        clear_music(&folder, None);
        assert_eq!(numbered(&folder).len(), 2);
        for f in ["1.wav", "2.wav"] {
            fs::File::options().write(true).open(folder.join(f)).unwrap().set_modified(SystemTime::now() - 2 * Duration::from_secs(60)).unwrap();
        }
        clear_music(&folder, Some("2.wav"));
        assert_eq!(numbered(&folder), [(2, "2.wav".to_owned())]);
    }
}
