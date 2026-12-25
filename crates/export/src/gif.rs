//! X2. A short video as a GIF, for places that show nothing else. It has no
//! sound and only 256 colours a picture, and gets large. `gifski` finds the best
//! colours for each picture: measured beside FFmpeg, its files are smaller and
//! come closer to the original.

use crate::{Estimate, Film, Look, Movie, Work, move_file, note, samples};
use anyhow::{Context, anyhow, bail, ensure};
use gifski::progress::ProgressReporter;
use gifski::{Error, Repeat};
use imgref::ImgVec;
use rgb::RGBA8;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use swoomo_project::{Edit, Project};
use swoomo_render::{Format, Renderer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GifSettings {
    /// Pixels on the shorter side.
    pub lines: u32,
    pub fps: u32,
    pub quality: GifQuality,
    /// How often it plays. None is for ever.
    pub plays: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GifQuality {
    High,
    /// About half as large. Texts stay as sharp, but soft runs of colour get
    /// very fine stripes.
    Balanced,
}

impl Default for GifSettings {
    fn default() -> Self {
        Self { lines: 720, fps: 15, quality: GifQuality::Balanced, plays: None }
    }
}

impl GifSettings {
    /// More than this, and programs show it more slowly than it is.
    pub const MOST_FPS: u32 = 50;

    fn ski(&self, (width, height): (u32, u32)) -> gifski::Settings {
        gifski::Settings {
            // Without a size, it would make large pictures smaller.
            width: Some(width),
            height: Some(height),
            quality: match self.quality {
                GifQuality::High => 100,
                GifQuality::Balanced => 70,
            },
            fast: false,
            // The file says how often it starts again.
            repeat: self.plays.map_or(Repeat::Infinite, |n| Repeat::Finite(n.saturating_sub(1))),
        }
    }
}

/// Counts what is written, and can stop it.
struct Report<'a> {
    stop: &'a AtomicBool,
    /// How large the file is with its first picture.
    first: u64,
    bytes: u64,
}

impl ProgressReporter for Report<'_> {
    fn increase(&mut self) -> bool {
        !self.stop.load(Relaxed)
    }

    fn written_bytes(&mut self, now: u64) {
        if self.bytes == 0 {
            self.first = now;
        }
        self.bytes = now;
    }
}

/// Writes a film to a file. Returns how large it is with its first picture, and
/// all of it. None when cancelled.
fn write(film: &Film, settings: &GifSettings, renderer: Renderer, path: &Path, progress: &mut dyn FnMut(f64) -> bool) -> anyhow::Result<Option<(u64, u64)>> {
    let (collector, writer) = gifski::new(settings.ski(film.size))?;
    let file = BufWriter::new(File::create(path)?);
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let written = scope.spawn(|| {
            let mut report = Report { stop: &stop, first: 0, bytes: 0 };
            writer.write(file, &mut report).map(|()| (report.first, report.bytes))
        });
        let (mut n, mut data) = (0, vec![]);
        let drawn = film.draw(renderer, progress, &mut |renderer| {
            renderer.take(&mut data)?;
            let pixels = data.as_chunks::<4>().0.iter().map(|p| RGBA8::new(p[2], p[1], p[0], 255)).collect();
            let picture = ImgVec::new(pixels, film.size.0 as usize, film.size.1 as usize);
            n += 1;
            // If it cannot write any more, it says why below.
            Ok(collector.add_frame_rgba(n - 1, picture, film.time(n as i64 - 1) as f64 / 1e9).is_ok())
        });
        if !matches!(drawn, Ok(true)) {
            stop.store(true, Relaxed);
        }
        drop(collector);
        let written = written.join().map_err(|_| anyhow!("the encoder crashed"))?;
        if !drawn? {
            return Ok(None);
        }
        match written {
            Ok(v) => Ok(Some(v)),
            // Most often there is no room on the disk.
            Err(Error::Io(e)) => Err(e).context("the GIF could not be written"),
            Err(e) => Err(anyhow!("{e}")).context("the GIF could not be written"),
        }
    })
}

/// Writes `out`. Calls `progress` with 0.0 to 1.0; return false there to cancel.
pub fn export_gif(project: &Project, edit: &Edit, settings: &GifSettings, out: &Path, mut progress: impl FnMut(f64) -> bool) -> anyhow::Result<()> {
    ensure!((1..=GifSettings::MOST_FPS).contains(&settings.fps), "this frame rate is not possible");
    let movie = Movie::open(project)?;
    let look = Look::new(&movie, edit)?;
    note::say_missing(&movie, edit);
    let work = Work::new(project)?;
    let done = work.0.join("done.gif");
    let film = Film { movie: &movie, look: &look, part: (0, look.cuts().length()), size: movie.size(edit, Some(settings.lines)), fps: settings.fps };
    if !film.make(Format::Bgrx, &done, &mut |r| Ok(write(&film, settings, r, &done, &mut progress)?.is_some()))? {
        bail!("cancelled");
    }
    move_file(&done, out).with_context(|| format!("cannot write {}", out.display()))?;
    progress(1.0);
    Ok(())
}

/// Saves a few short parts and measures them. Returns None when `go_on` says no.
pub fn estimate_gif(movie: &Movie, edit: &Edit, settings: &GifSettings, go_on: &dyn Fn() -> bool) -> anyhow::Result<Option<Estimate>> {
    let look = Look::new(movie, edit)?;
    let (length, size) = (look.cuts().length(), movie.size(edit, Some(settings.lines)));
    let work = Work::new(&movie.project)?;
    let (mut first, mut rest, mut time, mut count) = (0, 0, 0.0, (0, 0));
    for (i, part) in samples(length, 1_000_000_000).into_iter().enumerate() {
        let film = Film { movie, look: &look, part, size, fps: settings.fps };
        let renderer = film.renderer(Format::Bgrx)?;
        let start = std::time::Instant::now();
        let Some((one, all)) = write(&film, settings, renderer, &work.0.join(format!("{i}.gif")), &mut |_| go_on())? else { return Ok(None) };
        time += start.elapsed().as_secs_f64();
        (first, rest) = (first + one, rest + all - one);
        count = (count.0 + 1, count.1 + film.count());
    }
    // Only the first picture is whole. The others hold what has changed.
    let all = length as f64 / 1e9 * f64::from(settings.fps);
    let bytes = first as f64 / f64::from(count.0) + rest as f64 / (count.1 - i64::from(count.0)).max(1) as f64 * (all - 1.0).max(0.0);
    Ok(Some(Estimate { bytes: bytes as u64, seconds: time * all / count.1 as f64 }))
}
