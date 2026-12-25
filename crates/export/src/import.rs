//! R17. Makes a project from a video that another program made. The video goes
//! into the project as it is, so nobody waits for a conversion, and nothing looks
//! worse. FFmpeg only lists the times of its pictures, and writes its sound into a
//! WAV file.

use crate::ffmpeg;
use crate::small::{FREE, free};
use anyhow::{Context, bail, ensure};
use rustix::fs::{FlockOperation, flock};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use swoomo_media::{Foreign, FrameAt, Head, complaint, look_at};
use swoomo_project::{Backend, Colors, CursorSource, EXTENSION, Edit, Import, LEAST, Project, Recording, Section, Sound, Source, SourceKind, State};

/// Nobody can export more than this, so larger pictures would only be slower.
const MOST: f64 = 4096.0 * 2304.0;
/// Below this many lines, a video without a word about its colours has those of
/// old television.
const LARGE: u32 = 720;

/// How many sounds are tried. Films can have several, mostly one for each language.
const SOUNDS: usize = 8;

const DAMAGED: &str = "this is not a video, or it is damaged";
const NO_ROOM: &str = "there is not enough room on the disk for this video";

/// A file in a project that is not finished. The lock on it ends together with
/// the program, also after a crash.
const MARK: &str = "importing";

/// What came of it.
pub struct Imported {
    pub project: Project,
    /// In nanoseconds.
    pub length: i64,
    /// What is missing, in English.
    pub note: Option<&'static str>,
}

/// Makes a project beside the recordings in `folder`. `progress` gets numbers up
/// to 1.0, and returns false to stop.
pub fn import(file: &Path, folder: &Path, progress: &mut dyn FnMut(f64) -> bool) -> anyhow::Result<Imported> {
    let ffmpeg = ffmpeg()?;
    // Not only a link to it.
    let file = file.canonicalize().with_context(|| format!("cannot open {}", file.display()))?;
    // Opening something else, such as a pipe, could take for ever.
    ensure!(file.is_file(), DAMAGED);
    let bytes = File::open(&file).and_then(|f| f.metadata()).with_context(|| format!("cannot open {}", file.display()))?.len();
    let head = look_at(&ffmpeg, &file, &mut || progress(0.0)).map_err(|e| anyhow::anyhow!(reason(&format!("{e:#}"))))?;
    let (width, height) = size(&head);
    ensure!(width >= 16 && height >= 16, "this video is too small");

    tidy(folder);
    let project = Project::create(folder, &name(&file))?;
    let mut unfinished = Unfinished(Some(project.dir().to_owned()));
    let mark = project.dir().join(MARK);
    let lock = File::create_new(&mark).with_context(|| format!("cannot create {}", mark.display()))?;
    // Where locks do not work, nothing is ever deleted either.
    let _ = flock(&lock, FlockOperation::LockExclusive);
    let ending = file.extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    let (video, times, sound) = (format!("video-0001.{}", ending.unwrap_or("video").to_lowercase()), "video-0001.times", "sound-0001.wav");
    let work = Work { ffmpeg: &ffmpeg, file: &file, bytes, stop: AtomicBool::new(false), listed: AtomicU64::new(0), copied: AtomicU64::new(0), end: AtomicI64::new(0), lister: Mutex::new(None) };
    let (list, heard) = work.run(&project.media(&video)?, &project.media(sound)?, progress)?;

    let (has_sound, sound_ends) = match heard {
        Heard::All(end) => (true, end),
        Heard::Nothing | Heard::Unreadable => (false, 0),
    };
    if !has_sound {
        let _ = fs::remove_file(project.media(sound)?);
    }
    let length = list.end.max(sound_ends).max(LEAST);
    fs::write(project.media(times)?, write_times(&list.frames)).with_context(|| format!("cannot write {}", project.dir().display()))?;
    // Nobody recorded a pointer.
    project.event_writer()?.sync()?;
    project.save_shapes(&Default::default())?;
    // No zooms by themselves, and the sound as it is.
    project.save_edit(&Edit { auto_zoom: false, sound: Sound::plain(), ..Edit::default() })?;

    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    let start_ns = now.tv_sec * 1_000_000_000 + now.tv_nsec;
    let source = Source { kind: SourceKind::File, name: file.file_name().unwrap_or_default().to_string_lossy().into_owned(), crop: None };
    let mut r = Recording::new(Backend::File, source, start_ns);
    (r.state, r.cursor) = (State::Finished, CursorSource::InPicture);
    r.import = Some(Import { times: times.into(), colors: colors(&head), interlaced: head.interlaced });
    let microphone = has_sound.then(|| sound.to_owned());
    r.sections.push(Section { start_ns, end_ns: Some(start_ns + length), width, height, screen: video, microphone, system: None, camera: None });
    project.save(&r)?;
    unfinished.0 = None;
    let _ = fs::remove_file(&mark);
    progress(1.0);
    let note = (heard == Heard::Unreadable).then_some("the sound of this video cannot be read");
    Ok(Imported { project, length, note })
}

/// How to read the pictures of an import.
pub(crate) fn foreign(project: &Project, s: &Section, i: &Import) -> anyhow::Result<Foreign> {
    let colors = match i.colors {
        Colors::Said => swoomo_media::Colors::Said,
        Colors::Bt601 => swoomo_media::Colors::Bt601,
        Colors::Bt709 => swoomo_media::Colors::Bt709,
        Colors::Hlg => swoomo_media::Colors::Hlg,
        Colors::Pq => swoomo_media::Colors::Pq,
    };
    Ok(Foreign { ffmpeg: ffmpeg()?, path: project.media(&s.screen)?, width: s.width, height: s.height, colors, interlaced: i.interlaced })
}

/// The size of the pictures here: with square pixels, in even numbers, and not
/// larger than is any use.
fn size(head: &Head) -> (u32, u32) {
    let (w, h) = (f64::from(head.width) * if head.pixel.is_finite() { head.pixel.clamp(0.1, 10.0) } else { 1.0 }, f64::from(head.height));
    let k = (MOST / (w * h)).sqrt().min(8192.0 / w.max(h)).min(1.0);
    // Dropping a line keeps the others sharp.
    let even = |v: f64| (v * k + 0.01) as u32 / 2 * 2;
    (even(w), even(h))
}

fn colors(head: &Head) -> Colors {
    match (head.transfer, head.matrix) {
        (18, _) => Colors::Hlg,
        (16, _) => Colors::Pq,
        (_, 2) if head.width.min(head.height) < LARGE => Colors::Bt601,
        (_, 2) => Colors::Bt709,
        _ => Colors::Said,
    }
}

/// The project is called like the video.
fn name(file: &Path) -> String {
    let all = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut name: String = all.trim().trim_start_matches('.').chars().filter(|c| !c.is_control()).collect();
    // A file name can have 255 bytes, and this one gets an ending and a number.
    while name.len() > 200 {
        name.pop();
    }
    if name.trim().is_empty() { "Video".into() } else { name.trim().into() }
}

/// What went wrong, for people. FFmpeg says it for those who know FFmpeg.
fn reason(said: &str) -> &'static str {
    let has = |parts: &[&str]| parts.iter().any(|p| said.contains(p));
    if said == "cancelled" {
        "cancelled"
    } else if has(&["matches no streams"]) {
        "this file has no pictures"
    } else if has(&["no decoder found", "Decoder not found"]) {
        "Swoomo cannot read this kind of video"
    } else {
        DAMAGED
    }
}

/// Deletes what a crash has left behind. Half a copy of a large video would take
/// up its room for ever, and nobody would know.
fn tidy(folder: &Path) {
    for e in fs::read_dir(folder).into_iter().flatten().flatten() {
        let dir = e.path();
        // Only folders that `Project::create` has made.
        if dir.extension().is_none_or(|e| e != EXTENSION) {
            continue;
        }
        let Ok(mark) = File::open(dir.join(MARK)) else { continue };
        if Project::open(&dir).is_err() && flock(&mark, FlockOperation::NonBlockingLockExclusive).is_ok() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Deletes the new project, unless everything went well.
struct Unfinished(Option<PathBuf>);

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(d) = &self.0 {
            let _ = fs::remove_dir_all(d);
        }
    }
}

/// The pictures of a file.
#[derive(Default)]
struct List {
    frames: Vec<FrameAt>,
    /// When the last one ends.
    end: i64,
}

/// What became of the sound of a file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Heard {
    /// It has none.
    Nothing,
    /// It has some, but nobody here can read it.
    Unreadable,
    /// It is written, and ends then.
    All(i64),
}

/// Three things take a while: listing the pictures, copying the video if that is
/// needed, and writing the sound. They run side by side.
struct Work<'a> {
    ffmpeg: &'a Path,
    file: &'a Path,
    bytes: u64,
    stop: AtomicBool,
    listed: AtomicU64,
    copied: AtomicU64,
    /// When the pictures end. 0 until that is known.
    end: AtomicI64,
    /// The program that lists them. Whoever takes it away ends it.
    lister: Mutex<Option<Running>>,
}

/// Waits until something is done. Fails if nobody wants it any more.
type Wait<'a> = &'a mut dyn FnMut(&mut dyn FnMut() -> anyhow::Result<bool>) -> anyhow::Result<()>;

impl Work<'_> {
    fn run(&self, video: &Path, sound: &Path, progress: &mut dyn FnMut(f64) -> bool) -> anyhow::Result<(List, Heard)> {
        // On the same disk, one file can stand in two places. That takes no time and
        // no room, and it stays here if someone deletes the video.
        let linked = fs::hard_link(self.file, video).is_ok();
        let folder = video.parent().context("path has no folder")?;
        std::thread::scope(|scope| {
            let list = scope.spawn(|| self.list());
            let copy = (!linked).then(|| scope.spawn(|| self.copy(folder, video)));
            let (listed, copied) = (|| list.is_finished(), || copy.as_ref().is_none_or(|c| c.is_finished()));
            let part = |done: f64, all: f64| if all > 0.0 { (done / all).min(1.0) } else { 0.0 };
            let mut wait = |done: &mut dyn FnMut() -> anyhow::Result<bool>| {
                while !done()? {
                    let far = [
                        if listed() { 1.0 } else { part(self.listed.load(Relaxed) as f64, self.bytes as f64) },
                        if copied() { 1.0 } else { part(self.copied.load(Relaxed) as f64, self.bytes as f64) },
                        part(length(sound) as f64, self.end.load(Relaxed) as f64),
                    ];
                    ensure!(progress(far.iter().sum::<f64>() / 3.0), "cancelled");
                    // A full disk is a problem for everything else on it.
                    ensure!(free(folder) > FREE / 10, NO_ROOM);
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(())
            };
            let heard = self.write_sound(sound, &mut wait).and_then(|heard| {
                wait(&mut || Ok(listed() && copied()))?;
                Ok(heard)
            });
            // Whoever still works after an error can stop, and whoever waits for a disk.
            if heard.is_err() {
                self.stop.store(true, Relaxed);
                self.watch_lister(None);
            }
            let crashed = |_| anyhow::anyhow!("a thread crashed while opening the video");
            let copied = copy.map_or(Ok(Ok(())), |c| c.join().map_err(crashed));
            let list = list.join().map_err(crashed);
            let heard = heard?;
            copied??;
            Ok((list??, heard))
        })
    }

    fn command(&self) -> Command {
        let mut c = Command::new(self.ffmpeg);
        c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-copyts", "-start_at_zero", "-i"]).arg(self.file);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        c
    }

    /// Writes the first sound that can be read, with silence where some is missing.
    /// New phones add one that only their own programs understand.
    fn write_sound(&self, to: &Path, wait: Wait) -> anyhow::Result<Heard> {
        let mut found = Heard::Nothing;
        for n in 0..SOUNDS {
            let mut c = self.command();
            c.args(["-map", &format!("0:a:{n}"), "-af", "aresample=48000:async=1:first_pts=0,aformat=channel_layouts=stereo|mono"]);
            c.args(["-c:a", "pcm_s16le", "-bitexact", "-f", "wav"]).arg(to).stderr(Stdio::piped());
            let mut wav = Running(c.spawn().context("cannot start FFmpeg")?);
            let err = wav.0.stderr.take().context("no pipe")?;
            let said = std::thread::spawn(|| complaint(err));
            let mut went_well = false;
            wait(&mut || {
                let end = wav.0.try_wait()?;
                went_well = end.is_some_and(|e| e.success());
                Ok(end.is_some())
            })?;
            // Also if it broke off: what was heard until then is better than nothing.
            match length(to) {
                0 if said.join().is_ok_and(|s| s.contains("matches no streams")) => break,
                0 if went_well => {}
                0 => found = Heard::Unreadable,
                end => return Ok(Heard::All(end)),
            }
        }
        Ok(found)
    }

    fn watch_lister(&self, new: Option<Running>) {
        *self.lister.lock().unwrap_or_else(PoisonError::into_inner) = new;
    }

    /// Lists all pictures, without looking into them.
    fn list(&self) -> anyhow::Result<List> {
        let mut c = self.command();
        c.args(["-map", "0:V:0", "-c", "copy", "-f", "framecrc", "pipe:1"]).stdout(Stdio::piped());
        let mut child = Running(c.spawn().context("cannot start FFmpeg")?);
        let out = BufReader::new(child.0.stdout.take().context("no pipe")?);
        self.watch_lister(Some(child));
        ensure!(!self.stop.load(Relaxed), "cancelled");
        let list = read_list(out, &mut |bytes| {
            self.listed.fetch_add(bytes, Relaxed);
            !self.stop.load(Relaxed)
        })?;
        self.watch_lister(None);
        self.end.store(list.end, Relaxed);
        Ok(list)
    }

    fn copy(&self, folder: &Path, to: &Path) -> anyhow::Result<()> {
        ensure!(free(folder) > self.bytes + FREE, NO_ROOM);
        let (mut from, mut to) = (File::open(self.file)?, File::create_new(to)?);
        let mut block = vec![0; 1 << 20];
        while !self.stop.load(Relaxed) {
            let n = from.read(&mut block)?;
            if n == 0 {
                break;
            }
            to.write_all(&block[..n])?;
            self.copied.fetch_add(n as u64, Relaxed);
        }
        Ok(())
    }
}

/// How long a WAV file is until now, in nanoseconds. 0 if there is nothing in it.
fn length(wav: &Path) -> i64 {
    swoomo_audio::WavReader::open(wav).map_or(0, |w| w.samples as i64 * 1_000_000_000 / i64::from(w.rate))
}

/// Reads FFmpeg's list. It has one line for each picture: when it is decoded and
/// shown, how long, and how large. `go_on` gets the sizes.
fn read_list(from: impl BufRead, go_on: &mut dyn FnMut(u64) -> bool) -> anyhow::Result<List> {
    let (mut list, mut tick) = (List::default(), (1, 1000));
    for line in from.lines() {
        let line = line?;
        if let Some(value) = line.strip_prefix("#tb 0: ") {
            tick = value.split_once('/').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok().filter(|b| *b > 0)?))).context(DAMAGED)?;
        }
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        let ["0", dts, pts, long, size, ..] = parts[..] else { continue };
        ensure!(go_on(size.parse().unwrap_or(0)), "cancelled");
        let ns = |v: i64| i64::try_from(i128::from(v) * i128::from(tick.0) * 1_000_000_000 / i128::from(tick.1)).ok();
        let Some(t) = pts.parse().or(dts.parse()).ok().and_then(ns) else { continue };
        // Without a word about it, a packet is a whole picture and shows.
        let flags = parts.iter().find_map(|p| u32::from_str_radix(p.strip_prefix("F=0x")?, 16).ok()).unwrap_or(1);
        let long = long.parse().ok().and_then(ns).unwrap_or(0).max(0);
        // Some are only there for others: someone has cut the video.
        if flags & 4 == 0 && t >= 0 {
            list.frames.push(FrameAt::elsewhere(t, flags & 1 != 0));
            list.end = list.end.max(t.saturating_add(long));
        }
    }
    list.frames.sort_by_key(|f| (f.t, !f.key));
    list.frames.dedup_by_key(|f| f.t);
    let (Some(first), Some(last)) = (list.frames.first(), list.frames.last()) else { bail!("this file has no pictures") };
    if list.end <= last.t {
        // The last one shows about as long as the others.
        list.end = last.t + (last.t - first.t).checked_div(list.frames.len() as i64 - 1).unwrap_or(LEAST);
    }
    list.frames[0].key = true;
    Ok(list)
}

/// One line for each picture: its time, and a "k" if it is whole.
fn write_times(frames: &[FrameAt]) -> String {
    frames.iter().map(|f| format!("{}{}\n", f.t, if f.key { " k" } else { "" })).collect()
}

pub(crate) fn read_times(path: &Path) -> anyhow::Result<Vec<FrameAt>> {
    let text = fs::read_to_string(path).with_context(|| format!("cannot open {}", path.display()))?;
    let mut last = 0;
    let line = |l: &str| {
        let (t, key) = l.strip_suffix(" k").map_or((l, false), |t| (t, true));
        let t = t.parse().ok().filter(|t| *t >= last)?;
        last = t;
        Some(FrameAt::elsewhere(t, key))
    };
    text.lines().map(line).collect::<Option<_>>().with_context(|| format!("{} is damaged", path.display()))
}

/// A program that ends together with this.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(width: u32, height: u32, pixel: f64, transfer: u64, matrix: u64) -> Head {
        Head { width, height, pixel, interlaced: false, matrix, transfer, primaries: 2 }
    }

    #[test]
    fn r17_pictures_get_even_sizes_and_square_pixels() {
        for (given, wanted) in [
            ((1920, 1080, 1.0), (1920, 1080)),
            ((853, 479, 1.0), (852, 478)),
            // Television: 16:9 in 720 columns. And what a file says can be nonsense.
            ((720, 576, 64.0 / 45.0), (1024, 576)),
            ((640, 480, f64::NAN), (640, 480)),
            ((7680, 4320, 1.0), (4096, 2304)),
            ((1080, 19200, 1.0), (460, 8192)),
        ] {
            assert_eq!(size(&head(given.0, given.1, given.2, 2, 2)), wanted, "{given:?}");
        }
    }

    #[test]
    fn r17_colours_are_guessed_only_where_nothing_is_said() {
        assert_eq!(colors(&head(1920, 1080, 1.0, 1, 1)), Colors::Said);
        assert_eq!(colors(&head(1920, 1080, 1.0, 2, 2)), Colors::Bt709);
        assert_eq!(colors(&head(640, 480, 1.0, 2, 2)), Colors::Bt601);
        assert_eq!(colors(&head(640, 480, 1.0, 6, 6)), Colors::Said);
        assert_eq!(colors(&head(1920, 1080, 1.0, 18, 9)), Colors::Hlg);
        assert_eq!(colors(&head(3840, 2160, 1.0, 16, 2)), Colors::Pq);
    }

    #[test]
    fn r17_the_project_is_called_like_the_video() {
        assert_eq!(name(Path::new("/a/Holiday 2026.final.mp4")), "Holiday 2026.final");
        assert_eq!(name(Path::new("/a/.hidden.mkv")), "hidden");
        assert_eq!(name(Path::new("/a/\n .mov")), "Video");
        assert!(name(Path::new(&format!("/a/{}.mov", "ä".repeat(120)))).len() <= 200);
    }

    #[test]
    fn r17_only_what_a_crash_has_left_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let new = |name: &str, mark: bool| {
            let p = Project::create(dir.path(), name).unwrap();
            mark.then(|| File::create(p.dir().join(MARK)).unwrap())
        };
        let source = Source { kind: SourceKind::File, name: String::new(), crop: None };
        // One is left over, one is being made, one is finished, one was recorded, and
        // one is no project at all.
        let (_, held) = (new("left", true), new("busy", true).unwrap());
        flock(&held, FlockOperation::LockExclusive).unwrap();
        new("done", true);
        new("own", false);
        let other = dir.path().join("Holiday");
        fs::create_dir(&other).unwrap();
        File::create(other.join(MARK)).unwrap();
        let done = dir.path().join("done.swoomo");
        fs::write(done.join("recording.json"), serde_json::to_vec(&Recording::new(Backend::File, source, 1)).unwrap()).unwrap();
        tidy(dir.path());
        let mut names: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["Holiday", "busy.swoomo", "done.swoomo", "own.swoomo"]);
    }

    #[test]
    fn r17_the_list_of_pictures_is_sorted_and_whole() {
        // Pictures are stored in the order in which they are decoded.
        let text = "#software: Lavf\n#tb 0: 1/1000\n#media_type 0: video\n#codec_id 0: h264\n#dimensions 0: 320x180\n#sar 0: 1/1\n\
            0,       -40,        -40,       40,     100, 0x1, F=0x5\n\
            0,         0,          0,       40,     900, 0x1\n\
            0,        40,        120,       40,      50, 0x1, F=0x0\n\
            0,        80,         40,       40,      50, 0x1, F=0x0, S=1,       16, 0x2\n\
            0,       120,         80,       40,      50, 0x1, F=0x0\n\
            0,       160,        160,       40,     700, 0x1\n";
        let mut bytes = 0;
        let list = read_list(text.as_bytes(), &mut |n| {
            bytes += n;
            true
        })
        .unwrap();
        let ms = |t: i64| t * 1_000_000;
        let wanted: Vec<FrameAt> = [(0, true), (40, false), (80, false), (120, false), (160, true)].map(|(t, key)| FrameAt::elsewhere(ms(t), key)).into();
        assert_eq!((list.frames, list.end, bytes), (wanted.clone(), ms(200), 1850));

        // Without lengths, the last picture shows as long as the others.
        let without = |l: &str| match l.split(',').collect::<Vec<_>>()[..] {
            [stream, dts, pts, _, size, ..] => format!("{stream},{dts},{pts},0,{size}\n"),
            _ => format!("{l}\n"),
        };
        let short: String = text.lines().map(without).collect();
        assert_eq!(read_list(short.as_bytes(), &mut |_| true).unwrap().end, ms(200));
        assert!(read_list(text.as_bytes(), &mut |_| false).is_err_and(|e| e.to_string() == "cancelled"));
        assert!(read_list("#tb 0: 1/1000\n".as_bytes(), &mut |_| true).is_err());

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.times");
        fs::write(&path, write_times(&wanted)).unwrap();
        assert_eq!(read_times(&path).unwrap(), wanted);
        for bad in ["5 k\n3\n", "x\n", "-4\n", "5  k\n"] {
            fs::write(&path, bad).unwrap();
            assert!(read_times(&path).is_err(), "{bad:?}");
        }
    }
}
