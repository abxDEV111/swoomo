//! E21. The small copy of a recording, only for editing. A recording has a
//! whole picture only every two seconds, so a jump has to read all pictures in
//! between. The copy is about half as large each way, and at least every
//! third picture is whole, so a jump needs only a few milliseconds.
//!
//! It is made in short pieces, and each one is a file of its own. So the work
//! can stop at any moment and go on at any place. Exports never look at it.
//!
//! ```text
//! ~/.cache/swoomo/1-<number of the recording>/
//!   of          where the recording is; its time says when it was last used
//!   0-12.mkv    pictures of piece 12 of the first section
//!   system.wave how loud a sound is (`Wave`)
//!   voice-0.wav the microphone without its noise (`Spoken`)
//! ```

use crate::Movie;
use crate::picture::{SectionVideo, at};
use anyhow::{Context, ensure};
use std::ffi::OsStr;
use std::fs;
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, SystemTime};
use swoomo_media::{Codec, Decoder, Frame, FrameAt, H264Encoder, H264Settings, MkvReader, MkvWriter, Packet};
use swoomo_project::Project;

/// Raise this when the files change. Older ones are then deleted.
const VERSION: u32 = 1;
/// Every third picture is whole. With this quality, text can still be read well.
/// Measured with `examples/fast-editing.rs`: with more details or fewer whole
/// pictures, jumps in scrolling text and full-screen video take too long.
const WHOLE: u32 = 3;
/// In noisy pictures, like films, the ones in between are nearly as large as
/// whole ones and take as long to read. If one has more than this part of a whole
/// one's size, all others in its piece are whole. That costs little room there.
const HARD: usize = 4;
const QUALITY: i32 = 32;
/// About as many pixels as a picture of the copy has at most.
const PIXELS: f32 = 1280.0 * 720.0;
/// A piece is at least this long, and ends before a whole picture.
const PIECE_NS: i64 = 1_900_000_000;
/// All copies together. The oldest go first.
pub const LIMIT: u64 = 2_000_000_000;
/// The disk keeps at least this much.
pub const FREE: u64 = 1_000_000_000;

const MISSING: u8 = 0;
const MADE: u8 = 1;
/// It could not be made, so nobody tries again.
const GIVEN_UP: u8 = 2;

/// One section of the recording.
pub(crate) struct Part {
    /// Its start in recording time.
    pub start: i64,
    pub frames: Vec<FrameAt>,
    /// How many times smaller the copy is each way.
    k: usize,
    pieces: Vec<(Range<usize>, AtomicU8)>,
}

pub struct Small {
    /// None if this computer has no place for it. Then only the original is read.
    dir: Option<PathBuf>,
    pub(crate) parts: Vec<Part>,
}

/// Pictures that are written together. Each piece can be read from the
/// recording without the one before. Other programs often have a whole picture
/// only every ten seconds. There, `anywhere` lets a piece begin at every picture:
/// mostly one piece is read after the other anyway.
fn pieces(frames: &[FrameAt], anywhere: bool) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = vec![];
    for (i, f) in frames.iter().enumerate() {
        match out.last_mut() {
            Some(r) if !(f.key || anywhere) || f.t - frames[r.start].t < PIECE_NS => r.end = i + 1,
            _ => out.push(i..i + 1),
        }
    }
    out
}

/// How many times smaller each way: 1, 2, 4, 8 or 16. So 1080p and 4K get the
/// same size, and are equally fast.
fn factor(width: u32, height: u32) -> usize {
    ((width as f32 * height as f32 / PIXELS).sqrt().ceil() as usize).next_power_of_two().clamp(1, 16)
}

/// The recording's own number. It stays the same when the project is renamed.
pub(crate) fn number(project: &Project) -> anyhow::Result<String> {
    let r = project.load()?;
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut add = |v: u64| v.to_le_bytes().iter().for_each(|b| hash = (hash ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3));
    add(r.start_ns as u64);
    for s in &r.sections {
        add(s.start_ns as u64);
        add(u64::from(s.width) << 32 | u64::from(s.height));
        for name in [Some(&s.screen), s.microphone.as_ref(), s.system.as_ref()] {
            add(name.and_then(|n| fs::metadata(project.media(n).ok()?).ok()).map_or(0, |m| m.len()));
        }
    }
    Ok(format!("{VERSION}-{hash:016x}"))
}

/// Only folders that this file has made.
fn ours(cache: &Path) -> Vec<PathBuf> {
    let is = |name: &str| name.split_once('-').is_some_and(|(v, n)| v.parse::<u32>().is_ok() && n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit()));
    let all = fs::read_dir(cache).into_iter().flatten().flatten();
    all.filter(|e| e.file_name().to_str().is_some_and(is) && e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect()
}

fn bytes(dir: &Path) -> u64 {
    fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum()
}

/// How much room is left on the disk of this folder.
pub(crate) fn free(dir: &Path) -> u64 {
    rustix::fs::statvfs(dir).map_or(0, |v| v.f_bavail * v.f_frsize)
}

/// U3. How much room all copies take.
pub fn copies_size(cache: &Path) -> u64 {
    ours(cache).iter().map(|d| bytes(d)).sum()
}

/// U3. They are made again when a recording is opened.
pub fn delete_copies(cache: &Path) -> anyhow::Result<()> {
    ours(cache).iter().try_for_each(fs::remove_dir_all).context("cannot delete the small copies")
}

/// Call this before a recording is deleted. Nothing of it may stay.
pub fn forget(project: &Project, cache: &Path) {
    if let Ok(n) = number(project) {
        let _ = fs::remove_dir_all(cache.join(n));
    }
}

/// Deletes copies of recordings that are gone, those of older versions, and
/// the oldest ones until the rest has room.
pub fn clean(cache: &Path, limit: u64, keep: Option<&Path>) {
    let mut all: Vec<(SystemTime, PathBuf, u64)> = vec![];
    for d in ours(cache).into_iter().filter(|d| Some(d.as_path()) != keep) {
        let old = d.file_name().and_then(OsStr::to_str).is_none_or(|n| !n.starts_with(&format!("{VERSION}-")));
        let of = d.join("of");
        let there = fs::read(&of).is_ok_and(|p| Path::new(OsStr::from_bytes(&p)).is_dir());
        if old || !there {
            let _ = fs::remove_dir_all(&d);
        } else {
            let used = of.metadata().and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            let size = bytes(&d);
            all.push((used, d, size));
        }
    }
    all.sort_by_key(|d| std::cmp::Reverse(d.0));
    let mut sum = keep.map_or(0, bytes);
    for (_, d, size) in all {
        sum += size;
        if sum > limit {
            let _ = fs::remove_dir_all(d);
        }
    }
}

/// The folder for all that can be made again from this recording. `cache` is the
/// one for all recordings. None if nothing can be written there.
pub fn folder(movie: &Movie, cache: &Path) -> Option<PathBuf> {
    let project = &movie.project;
    let dir = cache.join(number(project).ok()?);
    fs::create_dir_all(&dir).ok()?;
    place_of(project, &dir).ok()?;
    Some(dir)
}

/// Writes down in `dir`, which belongs to this project, where the project is.
pub(crate) fn place_of(project: &Project, dir: &Path) -> std::io::Result<()> {
    fs::write(dir.join("of"), project.dir().canonicalize()?.as_os_str().as_bytes())
}

impl Small {
    /// Looks at what is there already. `cache` is the folder for all copies.
    pub fn open(movie: &Movie, cache: Option<&Path>) -> anyhow::Result<Self> {
        let dir = cache.and_then(|c| folder(movie, c));
        let mut parts = vec![];
        for (i, span) in movie.spans.iter().enumerate() {
            let s = &span.section;
            let frames = movie.frames(i)?;
            let is_made = |n: usize| dir.as_ref().is_some_and(|d| d.join(name(i, n)).is_file());
            let pieces = pieces(&frames, movie.is_import()).into_iter().enumerate().map(|(n, r)| (r, AtomicU8::new(if is_made(n) { MADE } else { MISSING }))).collect();
            parts.push(Part { start: span.start, frames, k: factor(s.width, s.height), pieces });
        }
        let this = Self { dir, parts };
        this.sweep();
        Ok(this)
    }

    /// Its folder.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Files that were being written when an app was closed.
    fn sweep(&self) {
        let Some(d) = &self.dir else { return };
        for e in fs::read_dir(d).into_iter().flatten().flatten() {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(60)));
            if old && e.path().extension().is_some_and(|x| x == "part") {
                let _ = fs::remove_file(e.path());
            }
        }
    }

    /// From 0.0 to 1.0.
    pub fn done(&self) -> f32 {
        let all = || self.parts.iter().flat_map(|p| &p.pieces);
        all().filter(|p| p.1.load(Relaxed) != MISSING).count() as f32 / all().count().max(1) as f32
    }

    /// This moment of the recording can be read from the copy.
    pub fn has(&self, t: i64) -> bool {
        let section = self.parts.partition_point(|p| p.start <= t).max(1) - 1;
        self.picture(section, t - self.parts[section].start, i64::MAX).is_some()
    }

    /// The number of the picture at a moment of a section, if it is made. Those
    /// from `stop` on were cut out.
    fn picture(&self, section: usize, t: i64, stop: i64) -> Option<usize> {
        let part = self.parts.get(section)?;
        let i = at(&part.frames, t, stop);
        let piece = part.pieces.get(part.pieces.partition_point(|p| p.0.end <= i))?;
        (piece.1.load(Relaxed) == MADE).then_some(i)
    }

    /// The missing piece nearest to a moment of the recording. What comes after
    /// it is wanted more often than what comes before.
    fn next(&self, near: i64) -> Option<(usize, usize)> {
        let all = self.parts.iter().enumerate().flat_map(|(s, p)| p.pieces.iter().enumerate().map(move |(n, v)| (s, n, p, v)));
        let missing = all.filter(|v| v.3.1.load(Relaxed) == MISSING);
        let far = |(_, _, part, piece): &(usize, usize, &Part, &(Range<usize>, AtomicU8))| {
            let t = |i: usize| part.start + part.frames[i].t;
            let (a, b) = (t(piece.0.start), t(piece.0.end - 1));
            if near > b { (near - b) * 2 } else { (a - near).max(0) }
        };
        missing.min_by_key(far).map(|v| (v.0, v.1))
    }

    /// Makes all that is missing, first around the moment that `near` gives.
    /// Asks `go_on` before every picture, which may wait there; false ends it.
    pub fn make(&self, movie: &Movie, near: impl Fn() -> i64, go_on: impl Fn() -> bool) {
        let Some(dir) = &self.dir else { return };
        let mut video = None;
        for turn in 0_u32.. {
            let Some((s, n)) = self.next(near()) else { return };
            if turn % 16 == 0 && !self.has_room(dir) {
                return;
            }
            let state = match self.piece(movie, &mut video, dir, (s, n), &go_on) {
                Ok(true) => MADE,
                // Someone has deleted all copies, to have more room.
                _ if !dir.is_dir() => return,
                Ok(false) => return,
                Err(e) => {
                    eprintln!("a part of the small copy is missing: {e:#}");
                    GIVEN_UP
                }
            };
            self.parts[s].pieces[n].1.store(state, Relaxed);
        }
    }

    fn has_room(&self, dir: &Path) -> bool {
        let Some(cache) = dir.parent() else { return false };
        clean(cache, LIMIT, Some(dir));
        bytes(dir) < LIMIT && free(dir) > FREE
    }

    /// Returns false if it was told to stop. `video` stays open for the next piece.
    fn piece(&self, movie: &Movie, video: &mut Option<(usize, SectionVideo)>, dir: &Path, (s, n): (usize, usize), go_on: &impl Fn() -> bool) -> anyhow::Result<bool> {
        let part = &self.parts[s];
        let range = part.pieces[n].0.clone();
        let mut whole = match video.take_if(|v| v.0 == s) {
            Some(v) => v.1,
            // One thread, so that most of the computer stays free.
            None => SectionVideo::open(movie, s, 1)?,
        };
        let unfinished = Unfinished(dir.join(format!("{s}-{n}.{}.part", std::process::id())));
        let _ = fs::remove_file(&unfinished.0);
        let mut small = Frame::default();
        let mut work: Option<(H264Encoder, Option<MkvWriter>)> = None;
        let mut size = (0, 0);
        let (mut last_whole, mut hard) = (0, false);
        for i in range.clone() {
            if !go_on() {
                return Ok(false);
            }
            whole.approach(i, None)?;
            whole.picture().smaller(part.k, &mut small)?;
            if work.is_none() {
                size = small.size();
                let settings = H264Settings { width: size.0, height: size.1, fps: 60.0, qp: QUALITY, threads: 1, careful: false };
                work = Some((H264Encoder::for_jumps(settings, WHOLE)?, None));
            }
            let (encoder, writer) = work.as_mut().expect("made above");
            let t = part.frames[i].t - part.frames[range.start].t;
            if hard {
                encoder.whole_next()?;
            }
            let (data, key) = match &small {
                Frame::Yuv(p) => encoder.encode_yuv(p, t)?,
                Frame::Bgrx(p) => encoder.encode(&p.as_picture(), t)?,
            };
            if key {
                last_whole = data.len();
            } else {
                hard |= data.len() * HARD > last_whole;
            }
            if writer.is_none() {
                *writer = Some(MkvWriter::create(&unfinished.0, Codec::H264, encoder.private(), size.0, size.1)?);
            }
            writer.as_mut().expect("made above").write(&Packet { t, key, data })?;
        }
        // In one step, so another program finds all of it or nothing. It does
        // not wait for the disk: `Reader` finds out if a power cut left less.
        fs::rename(&unfinished.0, dir.join(name(s, n)))?;
        *video = Some((s, whole));
        Ok(true)
    }
}

fn name(section: usize, piece: usize) -> String {
    format!("{section}-{piece}.mkv")
}

/// Deletes the file, unless it got its real name.
struct Unfinished(PathBuf);

impl Drop for Unfinished {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// An open piece of the copy.
struct Piece {
    section: usize,
    number: usize,
    file: MkvReader,
    frames: Vec<FrameAt>,
    /// The picture that the file gives next.
    next: usize,
}

/// Reads pictures of the copy.
pub(crate) struct Reader {
    small: Arc<Small>,
    piece: Option<Piece>,
    decoder: Option<(Vec<u8>, Decoder)>,
    /// The section and the number of `picture`.
    shown: Option<(usize, usize)>,
    picture: Frame,
}

impl Reader {
    pub fn new(small: Arc<Small>) -> Self {
        Self { small, piece: None, decoder: None, shown: None, picture: Frame::default() }
    }

    pub fn has(&self, section: usize, t: i64, stop: i64) -> Option<usize> {
        self.small.picture(section, t, stop)
    }

    /// The number of the picture that is read now.
    pub fn shown(&self) -> Option<(usize, usize)> {
        self.shown
    }

    /// Picture `i` of a section, and how many times smaller it is. None while
    /// it is not made.
    pub fn show(&mut self, section: usize, i: usize) -> Option<(&Frame, usize)> {
        let k = self.small.parts.get(section)?.k;
        if self.shown != Some((section, i)) {
            self.read(section, i)?;
        }
        Some((&self.picture, k))
    }

    /// The last whole picture up to `i`. That is one step only.
    pub fn whole(&mut self, section: usize, i: usize) -> Option<usize> {
        let first = self.open(section, i)?;
        let frames = &self.piece.as_ref()?.frames;
        Some(first + frames[..=i - first].iter().rposition(|p| p.key)?)
    }

    /// Reads the piece with this picture. Returns the number of its first one.
    fn open(&mut self, section: usize, i: usize) -> Option<usize> {
        let part = self.small.parts.get(section)?;
        let n = part.pieces.partition_point(|p| p.0.end <= i);
        let (range, state) = part.pieces.get(n)?;
        if self.piece.as_ref().is_none_or(|p| (p.section, p.number) != (section, n)) {
            if state.load(Relaxed) != MADE {
                return None;
            }
            let path = self.small.dir.as_ref()?.join(name(section, n));
            match open(&path, range.len()) {
                Ok((file, frames)) => {
                    let private = file.private.clone();
                    if self.decoder.as_ref().is_none_or(|d| d.0 != private) {
                        self.decoder = Some((private.clone(), Decoder::new(Codec::H264, &private).ok()?));
                    }
                    self.piece = Some(Piece { section, number: n, file, frames, next: 0 });
                    self.shown = None;
                }
                Err(_) => {
                    // Damaged, or deleted by someone. The original is still there.
                    let _ = fs::remove_file(path);
                    state.store(GIVEN_UP, Relaxed);
                    return None;
                }
            }
        }
        Some(range.start)
    }

    fn read(&mut self, section: usize, i: usize) -> Option<()> {
        let first = self.open(section, i)?;
        let (piece, decoder) = (self.piece.as_mut()?, &mut self.decoder.as_mut()?.1);
        let want = i - first;
        let key = piece.frames[..=want].iter().rposition(|p| p.key)?;
        let next = self.shown.filter(|s| s.0 == section && s.1 >= first).map(|s| s.1 - first + 1);
        let start = next.filter(|n| *n <= want && key <= *n).unwrap_or(key);
        self.shown = None;
        if piece.next != start {
            piece.file.jump(&piece.frames[start]).ok()?;
        }
        for i in start..=want {
            piece.next = usize::MAX;
            let p = piece.file.next_packet().ok()??;
            piece.next = i + 1;
            decoder.decode_frame(&p.data, &mut self.picture).ok()?;
        }
        self.shown = Some((section, i));
        Some(())
    }
}

/// Fails if there are not exactly as many pictures as there should be.
fn open(path: &Path, count: usize) -> anyhow::Result<(MkvReader, Vec<FrameAt>)> {
    let frames = MkvReader::frames(path)?;
    ensure!(frames.len() == count && frames.first().is_some_and(|f| f.key), "a piece is not complete");
    let mut file = MkvReader::open(path)?;
    file.jump(&frames[0])?;
    Ok((file, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e21_the_copy_has_about_the_same_size_for_every_screen() {
        for (size, k) in [((1920, 1080), 2), ((2560, 1440), 2), ((3840, 2160), 4), ((1080, 1920), 2), ((1280, 720), 1), ((300, 200), 1), ((16384, 16384), 16)] {
            assert_eq!(factor(size.0, size.1), k, "{size:?}");
        }
    }

    #[test]
    fn e21_only_our_own_folders_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str, of: &str, size: usize, age: u64| {
            let d = dir.path().join(name);
            fs::create_dir(&d).unwrap();
            fs::write(d.join("0-0.mkv"), vec![0; size]).unwrap();
            fs::write(d.join("of"), of).unwrap();
            fs::File::open(d.join("of")).unwrap().set_modified(SystemTime::now() - Duration::from_secs(age)).unwrap();
        };
        let there = dir.path().to_str().unwrap();
        make("1-0000000000000001", there, 1000, 50);
        make("1-0000000000000002", there, 1000, 10);
        make("1-0000000000000003", there, 1000, 99);
        make("1-0000000000000004", "/nowhere/gone.swoomo", 1000, 1);
        make("0-0000000000000005", there, 1000, 1);
        make("holiday-photos", there, 1000, 1);
        let left = || {
            let mut v: Vec<String> = fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
            v.sort();
            v
        };
        clean(dir.path(), 2500, None);
        assert_eq!(left(), ["1-0000000000000001", "1-0000000000000002", "holiday-photos"], "the oldest, the lost and the outdated are gone");
        // The one in use counts, but stays.
        clean(dir.path(), 1100, Some(&dir.path().join("1-0000000000000001")));
        assert_eq!(left(), ["1-0000000000000001", "holiday-photos"]);
        assert!(copies_size(dir.path()) > 1000);
        delete_copies(dir.path()).unwrap();
        assert_eq!((left(), copies_size(dir.path())), (vec!["holiday-photos".to_owned()], 0));
    }
}
