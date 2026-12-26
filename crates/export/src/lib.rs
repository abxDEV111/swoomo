//! Turns a project into a finished video: an MP4, or a GIF.

mod clicks;
mod foreign;
mod gif;
mod glance;
mod import;
mod item;
mod keys;
mod limit;
mod manage;
mod movie;
mod music;
mod note;
mod picture;
mod small;
mod sound;
mod stage;
mod stretch;
mod title;
mod voice;
mod wall;
mod wave;

pub use clicks::click_alone;
pub use gif::{GifQuality, GifSettings, estimate_gif, export_gif};
pub use glance::{Glance, Little};
pub use import::{Imported, import};
pub use item::{COMES, in_video_between, item_in_video};
pub use keys::{Press, Shortcut, shortcuts};
pub use manage::{Cover, Hold, No, Trashed, cover, has_trash, hold, in_use, name_of, rename, size_of, throw_away};
pub use movie::{Ground, Held, Look, Movie, Player, Shot, Within, in_video};
pub use music::{AddedMusic, Course, Quieter, add_music, clear_music};
pub use note::{Missing, Notes};
/// The font of the texts, and of the window.
pub use swoomo_keys::sign;
pub use swoomo_notes::{Added, INTER, clean as clean_picture, clear as clear_pictures, keep as keep_picture};
pub use small::{FREE, LIMIT, Small, clean, copies_size, delete_copies, folder, forget};
pub use sound::{Mixer, Sounds, Switch};
pub use stage::SmallBox;
pub use title::title_whole;
pub use voice::Spoken;
pub use wall::{PAPERS, look_behind, pack, paper, paper_colors, picture_behind, unpack};
pub use wave::Wave;

use anyhow::{Context, bail, ensure};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use swoomo_media::{Codec, H264Encoder, H264Settings, MkvReader, MkvWriter, Packet, X264, X264Settings, Yuv};
use swoomo_project::{Cuts, Edit, Project, Track, Voice};
use swoomo_render::{Cpu, Format, Renderer};

/// X1. How to save the video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// Pixels on the shorter side. None keeps the recording's own size.
    pub lines: Option<u32>,
    pub fps: u32,
    pub quality: Quality,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    High,
    Medium,
    Small,
}

impl Quality {
    /// The same quality for each encoder: x264's number, and OpenH264's.
    fn numbers(self) -> (u8, i32) {
        match self {
            Self::High => (15, 21),
            Self::Medium => (19, 25),
            Self::Small => (24, 30),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self { lines: Some(1080), fps: 60, quality: Quality::High }
    }
}

impl Settings {
    /// For the recording as it is.
    pub fn plain() -> Self {
        Self { lines: None, ..Self::default() }
    }
}

/// Writes `out`. Calls `progress` with 0.0 to 1.0; return false there to cancel.
pub fn export(project: &Project, edit: &Edit, settings: &Settings, out: &Path, mut progress: impl FnMut(f64) -> bool) -> anyhow::Result<()> {
    ensure!((1..=120).contains(&settings.fps), "this frame rate is not possible");
    let movie = Movie::open(project)?;
    let look = Look::new(&movie, edit)?;
    note::say_missing(&movie, edit);
    let ffmpeg = ffmpeg()?;

    // Everything is prepared beside the result, then moved in place, so a
    // cancelled export never leaves half a video.
    let work = Work::new(project)?;
    let (video, sound, done) = (work.0.join("video.mkv"), work.0.join("sound.wav"), work.0.join("done.mp4"));
    let sounds = sounds(&movie, edit, look.cuts(), &work.0, &mut || progress(0.0))?;
    let has_sound = sound::mix(&movie, look.cuts(), &sounds, &sound)?;
    let sound = has_sound.then_some(sound.as_path());
    let film = Film { movie: &movie, look: &look, part: (0, look.cuts().length()), size: movie.size(edit, settings.lines), fps: settings.fps };
    let mut job = Job { film, quality: settings.quality, x264: x264_works(&ffmpeg), ffmpeg: &ffmpeg, sound, path: &done };
    if !job.x264 {
        job.path = &video;
    }
    if !job.film.make(Format::Yuv, job.path, &mut |r| job.run(r, &mut progress))? {
        bail!("cancelled");
    }
    if !job.x264 {
        join(&ffmpeg, &video, sound, settings.fps, &done)?;
    }
    move_file(&done, out).with_context(|| format!("cannot write {}", out.display()))?;
    progress(1.0);
    Ok(())
}

/// A1, A2. How this video sounds. The microphone is cleaned anew for every export:
/// that is quick beside the rest, and it is always right.
fn sounds(movie: &Movie, edit: &Edit, cuts: &Cuts, dir: &Path, go_on: &mut dyn FnMut() -> bool) -> anyhow::Result<Sounds> {
    let voice = edit.sound.voice;
    let quieter = Quieter::is_wanted(edit);
    if voice == Voice::Off && edit.sound.heard && !quieter || edit.rows.microphone.hidden || !movie.has_sound(Track::Microphone) {
        return Ok(Sounds::new(movie, edit, cuts, None, None));
    }
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
    let Some(spoken) = Spoken::make(movie, dir, 0, threads, &mut |_| go_on())? else { bail!("cancelled") };
    if !edit.sound.heard && !spoken.speaks() {
        // The editor would have muted it, but nobody has opened that yet.
        let mut edit = edit.clone();
        edit.rows.microphone.hidden = true;
        return Ok(Sounds::new(movie, &edit, cuts, None, None));
    }
    spoken.listen(voice, &|| true)?;
    let quieter = quieter.then(|| Arc::new(Quieter::new(movie, cuts, &spoken)));
    Ok(Sounds::new(movie, edit, cuts, Some(Arc::new(spoken)), quieter))
}

/// Whether this FFmpeg has x264 and it runs on this processor. If not,
/// OpenH264 inside this program does the work.
fn x264_works(ffmpeg: &Path) -> bool {
    if std::env::var_os("SWOOMO_NO_X264").is_some() {
        return false;
    }
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s", "64x64", "-i", "pipe:0"]);
    c.args(["-c:v", "libx264", "-f", "null", "-"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let works = c.spawn().and_then(|mut c| {
        let sent = c.stdin.take().map_or(Ok(()), |mut i| i.write_all(&[128; 64 * 64 * 3 / 2]));
        Ok(c.wait()?.success() && sent.is_ok())
    });
    works.unwrap_or(false)
}

/// Puts OpenH264's video and the sound into an MP4.
fn join(ffmpeg: &Path, video: &Path, sound: Option<&Path>, fps: u32, done: &Path) -> anyhow::Result<()> {
    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
    // The file stores times in 0.1 ms steps. This makes them exact.
    c.args(["-r", &fps.to_string(), "-i"]).arg(video);
    if let Some(sound) = sound {
        c.arg("-i").arg(sound).args(["-c:a", "aac", "-b:a", "192k"]);
    }
    c.args(["-c:v", "copy", "-movflags", "+faststart"]).arg(done);
    let o = c.stdin(Stdio::null()).output().context("cannot start FFmpeg")?;
    ensure!(o.status.success(), "FFmpeg failed: {}", String::from_utf8_lossy(&o.stderr).trim());
    Ok(())
}

/// What an export will take, judged by short samples of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub bytes: u64,
    pub seconds: f64,
}

/// Three parts of a video, this long each. Short videos are measured whole.
fn samples(length: i64, each: i64) -> Vec<(i64, i64)> {
    if length <= 3 * each { vec![(0, length)] } else { [1, 3, 5].map(|n| (length - each) * n / 6).map(|a| (a, a + each)).into() }
}

/// Saves a few short parts and measures them. Returns None when `go_on` says no.
pub fn estimate(movie: &Movie, edit: &Edit, settings: &Settings, go_on: &dyn Fn() -> bool) -> anyhow::Result<Option<Estimate>> {
    let look = Look::new(movie, edit)?;
    let (length, size) = (look.cuts().length(), movie.size(edit, settings.lines));
    let work = Work::new(&movie.project)?;
    let ffmpeg = ffmpeg()?;
    let x264 = x264_works(&ffmpeg);
    let (mut keys, mut rest, mut time, mut frames) = ((0, 0), 0, 0.0, 0);
    for (i, part) in samples(length, 700_000_000).into_iter().enumerate() {
        let path = work.0.join(format!("{i}.mkv"));
        let film = Film { movie, look: &look, part, size, fps: settings.fps };
        let job = Job { film, quality: settings.quality, ffmpeg: &ffmpeg, x264, sound: None, path: &path };
        let renderer = job.film.renderer(Format::Yuv)?;
        let start = std::time::Instant::now();
        if !job.run(renderer, &mut |_| go_on())? {
            return Ok(None);
        }
        time += start.elapsed().as_secs_f64();
        let mut video = MkvReader::open(&path)?;
        while let Some(p) = video.next_packet()? {
            if p.key {
                keys = (keys.0 + p.data.len(), keys.1 + 1);
            } else {
                rest += p.data.len();
            }
            frames += 1;
        }
    }
    let all = length as f64 / 1e9 * f64::from(settings.fps);
    // A whole picture is much larger than a change, and comes every 2 seconds.
    let whole = (all / f64::from(settings.fps * 2)).ceil();
    let video = keys.0 as f64 / f64::from(keys.1.max(1)) * whole + rest as f64 / f64::from((frames - keys.1).max(1)) * (all - whole).max(0.0);
    let sound = if Sounds::any(movie, edit) { length as f64 / 1e9 * 24_000.0 } else { 0.0 };
    Ok(Some(Estimate { bytes: (video + sound) as u64, seconds: time * all / f64::from(frames.max(1)) }))
}

/// The pictures of a video.
struct Film<'a> {
    movie: &'a Movie,
    look: &'a Look,
    /// The part of the video to draw.
    part: (i64, i64),
    size: (u32, u32),
    fps: u32,
}

impl Film<'_> {
    fn renderer(&self, format: Format) -> anyhow::Result<Renderer> {
        if std::env::var_os("SWOOMO_NO_GPU").is_some() {
            return self.cpu(format);
        }
        Renderer::new(self.size.0, self.size.1, format, self.look.cursors(self.size))
    }

    fn cpu(&self, format: Format) -> anyhow::Result<Renderer> {
        Ok(Renderer::Cpu(Cpu::new(self.size.0, self.size.1, format, self.look.cursors(self.size))?))
    }

    /// Time of a picture, from the start of the part.
    fn time(&self, n: i64) -> i64 {
        n * 1_000_000_000 / i64::from(self.fps)
    }

    fn count(&self) -> i64 {
        ((self.part.1 - self.part.0) * i64::from(self.fps) / 1_000_000_000).max(1)
    }

    /// Writes a file with the graphics card. If that fails, once more without it.
    fn make(&self, format: Format, path: &Path, run: &mut dyn FnMut(Renderer) -> anyhow::Result<bool>) -> anyhow::Result<bool> {
        let renderer = self.renderer(format)?;
        let on_card = matches!(renderer, Renderer::Gpu(_));
        match run(renderer) {
            // A driver can fail at any time. The processor always works.
            Err(e) if on_card => {
                eprintln!("the graphics card failed, continuing without it: {e:#}");
                let _ = std::fs::remove_file(path);
                run(self.cpu(format)?)
            }
            r => r,
        }
    }

    /// Draws every picture, and calls `take` for each one that is ready, in their
    /// order. That may return false when nobody needs more. False when cancelled.
    fn draw(&self, mut renderer: Renderer, progress: &mut dyn FnMut(f64) -> bool, take: &mut dyn FnMut(&mut Renderer) -> anyhow::Result<bool>) -> anyhow::Result<bool> {
        let (count, mut player) = (self.count(), self.movie.player());
        for n in 0..count {
            if n % 15 == 0 && !progress(n as f64 / count as f64) {
                return Ok(false);
            }
            let t = self.part.0 + self.time(n);
            let scene = self.look.scene(t, self.size);
            let shot = player.show(self.look, t, &scene)?;
            renderer.draw(&scene, shot.screen, shot.new, shot.film)?;
            while renderer.is_full() || (n + 1 == count && renderer.waiting() > 0) {
                if !take(&mut renderer)? {
                    return Ok(true);
                }
            }
        }
        Ok(true)
    }
}

/// A film that becomes an MP4.
struct Job<'a> {
    film: Film<'a>,
    quality: Quality,
    ffmpeg: &'a Path,
    /// Or else OpenH264, which only writes MKV, and no sound.
    x264: bool,
    sound: Option<&'a Path>,
    path: &'a Path,
}

impl Job<'_> {
    /// Draws and encodes every frame. Returns false when cancelled.
    fn run(&self, renderer: Renderer, progress: &mut dyn FnMut(f64) -> bool) -> anyhow::Result<bool> {
        let ((width, height), frames) = (self.film.size, self.film.count());
        // Reading, drawing and encoding side by side. Empty pictures travel
        // back for reuse.
        let (ready, to_encode) = sync_channel::<Yuv>(3);
        let (used, spare) = sync_channel::<Yuv>(8);
        std::thread::scope(|scope| {
            let encoder = scope.spawn(move || {
                let used = |p| drop(used.try_send(p));
                if self.x264 { self.encode_x264(to_encode.iter(), frames, &used) } else { self.encode(to_encode.iter(), &used) }
            });
            let drawn = self.film.draw(renderer, progress, &mut |renderer| {
                let mut out = spare.try_recv().unwrap_or_default();
                renderer.take(&mut out.data)?;
                (out.width, out.height) = (width, height);
                // If the encoder failed, it says why.
                Ok(ready.send(out).is_ok())
            });
            drop(ready);
            let encoded = encoder.join().map_err(|_| anyhow::anyhow!("the encoder crashed"))?;
            let finished = drawn?;
            if finished {
                encoded?;
            }
            Ok(finished)
        })
    }

    fn encode_x264(&self, pictures: impl Iterator<Item = Yuv>, all: i64, used: &dyn Fn(Yuv)) -> anyhow::Result<()> {
        let ((width, height), (crf, _)) = (self.film.size, self.quality.numbers());
        let s = X264Settings { ffmpeg: self.ffmpeg, width, height, fps: self.film.fps, crf, sound: self.sound };
        let mut encoder = X264::new(&s, self.path)?;
        let mut frames = 0;
        for picture in pictures {
            encoder.encode(&picture)?;
            used(picture);
            frames += 1;
        }
        // Cancelled or failed otherwise. Dropping it stops FFmpeg.
        if frames == all { encoder.finish() } else { Ok(()) }
    }

    fn encode(&self, pictures: impl Iterator<Item = Yuv>, used: &dyn Fn(Yuv)) -> anyhow::Result<()> {
        let (width, height) = self.film.size;
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8) as u16;
        let settings = H264Settings { width, height, fps: self.film.fps as f32, qp: self.quality.numbers().1, threads, careful: true };
        let mut encoder = H264Encoder::new(settings)?;
        let mut file: Option<MkvWriter> = None;
        let mut frames = 0;
        for picture in pictures {
            let t = self.film.time(frames);
            let (data, key) = encoder.encode_yuv(&picture, t)?;
            used(picture);
            let f = match &mut file {
                Some(f) => f,
                None => file.insert(MkvWriter::create(self.path, Codec::H264, encoder.private(), width, height)?),
            };
            f.write(&Packet { t, key, data })?;
            frames += 1;
        }
        file.context("nothing was drawn")?.finish(self.film.time(frames))?;
        Ok(())
    }
}

/// A folder for unfinished files, removed when done.
struct Work(PathBuf);

impl Work {
    fn new(project: &Project) -> anyhow::Result<Self> {
        // Hidden, so that the desktop's file search leaves it alone. A number,
        // because one app can export twice at once.
        static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = project.dir().join(".cache").join(format!("export-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot write in {}", project.dir().display()))?;
        Ok(Self(dir))
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    // Another disk: copy beside the target first, then rename in one step.
    let mut name = to.file_name().unwrap_or_default().to_owned();
    name.push(".part");
    let part = to.with_file_name(name);
    let done = std::fs::copy(from, &part).and_then(|_| std::fs::rename(&part, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    done
}

/// Our own FFmpeg build. The system's may lack AAC, or be too old.
fn ffmpeg() -> anyhow::Result<PathBuf> {
    if let Some(p) = std::env::var_os("SWOOMO_FFMPEG") {
        return Ok(p.into());
    }
    let beside = std::env::current_exe()?.with_file_name("swoomo-ffmpeg");
    if beside.is_file() {
        return Ok(beside);
    }
    // In a source tree, after scripts/build-ffmpeg.sh.
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.deps/sw/bin/ffmpeg");
    ensure!(cfg!(debug_assertions) && dev.is_file() || dev.is_file(), "swoomo-ffmpeg is missing beside the program");
    Ok(dev)
}
