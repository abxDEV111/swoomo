//! A plain MP4: the recording at its true speed, with the pointer drawn where
//! it really was. No zooms and no smoothing.

mod cursor;
mod picture;
mod sound;

use anyhow::{Context, bail, ensure};
use cursor::Cursor;
use picture::{Canvas, SectionVideo};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::sync_channel;
use swoomo_media::{Codec, H264Encoder, H264Settings, Image, MkvWriter, Packet};
use swoomo_project::{Event, Project, Rect, Recording, Section, State};

pub const FPS: i64 = 60;
const QP: i32 = 21;

/// Time of an output frame.
fn frame_ns(n: i64) -> i64 {
    n * 1_000_000_000 / FPS
}

/// A section and where it starts in the result. Pauses are gone.
struct Span {
    section: Section,
    start: i64,
    length: i64,
}

fn spans(r: &Recording) -> anyhow::Result<Vec<Span>> {
    let mut start = 0;
    let mut out = vec![];
    for s in &r.sections {
        let length = s.end_ns.context("this recording was not finished. Run `swoomo recover` first")? - s.start_ns;
        // A day is far more than anyone records at once.
        ensure!((1..86_400_000_000_000).contains(&length), "a section has a wrong length");
        out.push(Span { section: s.clone(), start, length });
        start += length;
    }
    ensure!(!out.is_empty(), "this recording is empty");
    Ok(out)
}

/// Writes `out`. Calls `progress` with 0.0 to 1.0; return false there to cancel.
pub fn export(project: &Project, out: &Path, mut progress: impl FnMut(f64) -> bool) -> anyhow::Result<()> {
    let r = project.load()?;
    if r.state == State::Recording {
        bail!("this recording was not finished. Run `swoomo recover` first");
    }
    let ffmpeg = ffmpeg()?;
    let spans = spans(&r)?;
    let events: Vec<Event> = project.events()?.collect();

    // Everything is prepared beside the result, then moved in place, so a
    // cancelled export never leaves half a video.
    let work = Work::new(project)?;
    let (video, sound, done) = (work.0.join("video.mkv"), work.0.join("sound.wav"), work.0.join("done.mp4"));
    let has_sound = sound::mix(project, &spans, &events, &sound)?;
    if !pictures(project, &spans, &events, r.source.crop, &video, &mut progress)? {
        bail!("cancelled");
    }

    let mut c = Command::new(ffmpeg);
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
    // The file stores times in 0.1 ms steps. This makes them exactly 60 fps.
    c.args(["-r", &FPS.to_string(), "-i"]).arg(&video);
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

/// Draws and encodes every frame. Returns false when cancelled.
fn pictures(
    project: &Project,
    spans: &[Span],
    events: &[Event],
    crop: Option<Rect>,
    path: &Path,
    progress: &mut impl FnMut(f64) -> bool,
) -> anyhow::Result<bool> {
    let first = &spans[0].section;
    let (width, height) = crop.map_or((first.width, first.height), |c| (c.width, c.height));
    let canvas = Canvas::new(width, height, crop);
    let (width, height) = (canvas.width, canvas.height);
    let total = spans.iter().map(|s| s.length).sum::<i64>();
    let frames = (total * FPS / 1_000_000_000).max(1);

    // Drawing and encoding side by side. Empty pictures travel back for reuse.
    let (ready, encoder_in) = sync_channel::<Image>(3);
    let (used, spare) = sync_channel::<Image>(4);
    std::thread::scope(|scope| {
        let encoder = scope.spawn(move || -> anyhow::Result<()> {
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).min(8) as u16;
            let mut e = H264Encoder::new(H264Settings { width, height, fps: FPS as f32, qp: QP, threads, careful: true })?;
            let mut file: Option<MkvWriter> = None;
            for (n, img) in (0..).zip(encoder_in) {
                let t = frame_ns(n);
                let (data, key) = e.encode(&img.as_picture(), t)?;
                let _ = used.try_send(img);
                let f = match &mut file {
                    Some(f) => f,
                    None => file.insert(MkvWriter::create(path, Codec::H264, e.private(), width, height)?),
                };
                f.write(&Packet { t, key, data })?;
            }
            file.context("nothing was drawn")?.finish(frame_ns(frames))?;
            Ok(())
        });
        let mut draw = || -> anyhow::Result<bool> {
            let mut cursor = Cursor::new(project, events)?;
            let mut index = 0;
            let mut video = SectionVideo::open(project, &spans[0].section)?;
            for n in 0..frames {
                if n % 15 == 0 && !progress(n as f64 / frames as f64) {
                    return Ok(false);
                }
                let t = frame_ns(n);
                while index + 1 < spans.len() && t >= spans[index + 1].start {
                    index += 1;
                    video = SectionVideo::open(project, &spans[index].section)?;
                }
                let inside = t - spans[index].start;
                video.advance(inside)?;
                let mut img = spare.try_recv().unwrap_or_default();
                let place = canvas.draw(video.current(), &mut img)?;
                cursor.draw(spans[index].section.start_ns + inside, &place, &mut img);
                if ready.send(img).is_err() {
                    break; // the encoder failed and says why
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

/// A folder for unfinished files, removed when done.
struct Work(PathBuf);

impl Work {
    fn new(project: &Project) -> anyhow::Result<Self> {
        let dir = project.dir().join("cache").join(format!("export-{}", std::process::id()));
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
