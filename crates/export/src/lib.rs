//! Turns a project into a finished MP4.

mod movie;
mod picture;
mod sound;

pub use movie::{Look, Movie, Player};
pub use sound::Mixer;

use anyhow::{Context, bail, ensure};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;
use swoomo_media::{Codec, H264Encoder, H264Settings, MkvReader, MkvWriter, Packet, Yuv};
use swoomo_project::{Edit, Project};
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
    fn qp(self) -> i32 {
        match self {
            Self::High => 21,
            Self::Medium => 25,
            Self::Small => 30,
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
    let ffmpeg = ffmpeg()?;
    let cut = part_to_keep(&movie, edit)?;

    // Everything is prepared beside the result, then moved in place, so a
    // cancelled export never leaves half a video.
    let work = Work::new(project)?;
    let (video, sound, done) = (work.0.join("video.mkv"), work.0.join("sound.wav"), work.0.join("done.mp4"));
    let has_sound = sound::mix(&movie, cut, &sound)?;
    let job = Job { movie: &movie, look: &look, settings, cut, size: movie.size(settings.lines), path: &video };
    let renderer = job.renderer()?;
    let on_card = matches!(renderer, Renderer::Gpu(_));
    let finished = match job.run(renderer, &mut progress) {
        // A driver can fail at any time. The processor always works.
        Err(e) if on_card => {
            eprintln!("the graphics card failed, continuing without it: {e:#}");
            let _ = std::fs::remove_file(&video);
            job.run(job.cpu()?, &mut progress)?
        }
        r => r?,
    };
    if !finished {
        bail!("cancelled");
    }

    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
    // The file stores times in 0.1 ms steps. This makes them exact.
    c.args(["-r", &settings.fps.to_string(), "-i"]).arg(&video);
    if has_sound {
        c.arg("-i").arg(&sound).args(["-c:a", "aac", "-b:a", "192k"]);
    }
    c.args(["-c:v", "copy", "-movflags", "+faststart"]).arg(&done);
    let o = c.stdin(Stdio::null()).output().context("cannot start FFmpeg")?;
    ensure!(o.status.success(), "FFmpeg failed: {}", String::from_utf8_lossy(&o.stderr).trim());
    move_file(&done, out).with_context(|| format!("cannot write {}", out.display()))?;
    progress(1.0);
    Ok(())
}

/// What an export will take, judged by short samples of it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Estimate {
    pub bytes: u64,
    pub seconds: f64,
}

/// Saves a few short parts and measures them. Returns None when `go_on` says no.
pub fn estimate(movie: &Movie, edit: &Edit, settings: &Settings, go_on: &dyn Fn() -> bool) -> anyhow::Result<Option<Estimate>> {
    const SAMPLE: i64 = 700_000_000;
    let look = Look::new(movie, edit)?;
    let cut = part_to_keep(movie, edit)?;
    let (length, size) = (cut.1 - cut.0, movie.size(settings.lines));
    // Short videos are measured whole.
    let parts: Vec<(i64, i64)> = if length <= 3 * SAMPLE {
        vec![cut]
    } else {
        [1, 3, 5].map(|n| cut.0 + (length - SAMPLE) * n / 6).map(|a| (a, a + SAMPLE)).into()
    };
    let work = Work::new(&movie.project)?;
    let (mut keys, mut rest, mut time, mut frames) = ((0, 0), 0, 0.0, 0);
    for (i, cut) in parts.into_iter().enumerate() {
        let path = work.0.join(format!("{i}.mkv"));
        let job = Job { movie, look: &look, settings, cut, size, path: &path };
        let renderer = job.renderer()?;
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
    let sound = if Mixer::open(movie, 0)?.is_some() { length as f64 / 1e9 * 24_000.0 } else { 0.0 };
    Ok(Some(Estimate { bytes: (video + sound) as u64, seconds: time * all / f64::from(frames.max(1)) }))
}

fn part_to_keep(movie: &Movie, edit: &Edit) -> anyhow::Result<(i64, i64)> {
    let length = movie.length();
    let cut = edit.trim.map_or((0, length), |(a, b)| (a.clamp(0, length), b.clamp(0, length)));
    ensure!(cut.0 < cut.1, "nothing is left after trimming");
    Ok(cut)
}

struct Job<'a> {
    movie: &'a Movie,
    look: &'a Look,
    settings: &'a Settings,
    /// The part to keep.
    cut: (i64, i64),
    size: (u32, u32),
    path: &'a Path,
}

impl Job<'_> {
    fn renderer(&self) -> anyhow::Result<Renderer> {
        if std::env::var_os("SWOOMO_NO_GPU").is_some() {
            return self.cpu();
        }
        Renderer::new(self.size.0, self.size.1, Format::Yuv, self.look.cursors(self.size))
    }

    fn cpu(&self) -> anyhow::Result<Renderer> {
        Ok(Renderer::Cpu(Cpu::new(self.size.0, self.size.1, Format::Yuv, self.look.cursors(self.size))?))
    }

    /// Time of an output frame, from the start of the output.
    fn time(&self, n: i64) -> i64 {
        n * 1_000_000_000 / i64::from(self.settings.fps)
    }

    /// Draws and encodes every frame. Returns false when cancelled.
    fn run(&self, mut renderer: Renderer, progress: &mut impl FnMut(f64) -> bool) -> anyhow::Result<bool> {
        let (width, height) = self.size;
        let frames = ((self.cut.1 - self.cut.0) * i64::from(self.settings.fps) / 1_000_000_000).max(1);
        // Reading, drawing and encoding side by side. Empty pictures travel
        // back for reuse.
        let (ready, to_encode) = sync_channel::<Yuv>(3);
        let (used, spare) = sync_channel::<Yuv>(8);
        std::thread::scope(|scope| {
            let encoder = scope.spawn(move || self.encode(to_encode.iter(), &|p| drop(used.try_send(p))));
            let mut draw = || -> anyhow::Result<bool> {
                let mut player = self.movie.player();
                for n in 0..frames {
                    if n % 15 == 0 && !progress(n as f64 / frames as f64) {
                        return Ok(false);
                    }
                    let t = self.cut.0 + self.time(n);
                    let (picture, new) = player.show(t)?;
                    renderer.draw(&self.look.scene(t, self.size), picture, new)?;
                    while renderer.is_full() || (n + 1 == frames && renderer.waiting() > 0) {
                        let mut out = spare.try_recv().unwrap_or_default();
                        renderer.take(&mut out.data)?;
                        (out.width, out.height) = (width, height);
                        if ready.send(out).is_err() {
                            return Ok(true); // the encoder failed and says why
                        }
                    }
                }
                Ok(true)
            };
            let drawn = draw();
            drop(draw);
            drop(ready);
            let encoded = encoder.join().map_err(|_| anyhow::anyhow!("the encoder crashed"))?;
            let finished = drawn?;
            if finished {
                encoded?;
            }
            Ok(finished)
        })
    }

    fn encode(&self, pictures: impl Iterator<Item = Yuv>, used: &dyn Fn(Yuv)) -> anyhow::Result<()> {
        let (width, height) = self.size;
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8) as u16;
        let settings = H264Settings { width, height, fps: self.settings.fps as f32, qp: self.settings.quality.qp(), threads, careful: true };
        let mut encoder = H264Encoder::new(settings)?;
        let mut file: Option<MkvWriter> = None;
        let mut frames = 0;
        for picture in pictures {
            let t = self.time(frames);
            let (data, key) = encoder.encode_yuv(&picture, t)?;
            used(picture);
            let f = match &mut file {
                Some(f) => f,
                None => file.insert(MkvWriter::create(self.path, Codec::H264, encoder.private(), width, height)?),
            };
            f.write(&Packet { t, key, data })?;
            frames += 1;
        }
        file.context("nothing was drawn")?.finish(self.time(frames))?;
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
