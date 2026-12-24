//! The last recordings, each with a small picture as the video would look.

use crate::engine::{Shared, lock};
use crate::words::bar as w;
use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use swoomo_control::recordings_folders;
use swoomo_export::{Look, Movie};
use swoomo_project::{Cuts, Project};
use swoomo_render::{Cpu, Format};

/// The shorter side, twice as large as shown, for sharp screens.
const LINES: u32 = 112;

#[derive(Clone)]
pub struct Old {
    pub path: PathBuf,
    pub name: String,
    pub seconds: f64,
    /// When it was recorded.
    pub made: SystemTime,
    pub picture: Option<TextureHandle>,
}

impl Old {
    /// "Today, 14:02", in the language of now.
    pub fn when(&self) -> String {
        when(self.made, SystemTime::now())
    }
}

/// `None` until the list has been read. The pictures arrive one by one.
pub fn load(ctx: &Context) -> Shared<Option<Vec<Old>>> {
    let list = Shared::default();
    let (out, ctx) = (Shared::clone(&list), ctx.clone());
    std::thread::spawn(move || {
        let found: Vec<Old> = newest().iter().filter_map(|p| read(p)).collect();
        *lock(&out) = Some(found.clone());
        ctx.request_repaint();
        for (i, o) in found.iter().enumerate() {
            // The panel was closed, or opened again.
            if Shared::strong_count(&out) < 2 {
                return;
            }
            let Ok(image) = picture(&o.path) else { continue };
            let t = ctx.load_texture(&o.name, image, TextureOptions::LINEAR);
            if let Some(o) = lock(&out).as_mut().and_then(|l| l.get_mut(i)) {
                o.picture = Some(t);
            }
            ctx.request_repaint();
        }
    });
    list
}

/// The newest projects first, from all folders with recordings.
fn newest() -> Vec<PathBuf> {
    let mut all: Vec<_> = recordings_folders()
        .iter()
        .filter_map(|f| std::fs::read_dir(f).ok())
        .flat_map(Iterator::flatten)
        .filter(|e| e.path().extension().is_some_and(|x| x == "swoomo"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    all.sort_by_key(|i| std::cmp::Reverse(i.0));
    all.into_iter().take(5).map(|e| e.1).collect()
}

fn read(path: &Path) -> Option<Old> {
    let project = Project::open(path).ok()?;
    let r = project.load().ok()?;
    let clips = project.load_edit().map(|e| e.clips).unwrap_or_default();
    let length = Cuts::new(&clips, r.duration_ns(r.start_ns)).length();
    let changed = path.join("recording.json").metadata().and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    Some(Old {
        path: path.to_owned(),
        name: path.file_stem()?.to_string_lossy().into_owned(),
        seconds: length as f64 / 1e9,
        made: changed,
        picture: None,
    })
}

/// A third into the video, where something has usually happened.
fn picture(path: &Path) -> anyhow::Result<ColorImage> {
    let project = Project::open(path)?;
    let edit = project.load_edit()?;
    let movie = Movie::open(&project)?;
    let look = Look::new(&movie, &edit)?;
    let t = look.cuts().length() / 3;
    let size = movie.size(&edit, Some(LINES));
    let mut cpu = Cpu::new(size.0, size.1, Format::Bgrx, look.cursors(size))?;
    let mut player = movie.player();
    // One key frame is near enough, and quick.
    let scene = look.scene(t, size);
    let shot = player.approach(&look, t, &scene, Some(Instant::now()))?;
    cpu.draw(&scene, shot.screen, true, shot.film)?;
    let mut out = vec![];
    cpu.take(&mut out)?;
    let pixels = out.as_chunks::<4>().0.iter().map(|p| Color32::from_rgb(p[2], p[1], p[0])).collect();
    Ok(ColorImage::new([size.0 as usize, size.1 as usize], pixels))
}

/// In local time.
fn parts(t: SystemTime) -> libc::tm {
    let s = t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs() as libc::time_t;
    // SAFETY: a plain C call that fills a local value.
    unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&s, &mut out);
        out
    }
}

fn when(t: SystemTime, now: SystemTime) -> String {
    let (then, today) = (parts(t), parts(now));
    let yesterday = parts(now - Duration::from_secs(86400));
    let day = |a: &libc::tm| (a.tm_year, a.tm_yday);
    let time = format!("{}:{:02}", then.tm_hour, then.tm_min);
    match day(&then) {
        d if d == day(&today) => (w().today)(&time),
        d if d == day(&yesterday) => (w().yesterday)(&time),
        _ => {
            let month = then.tm_mon.clamp(0, 11) as usize;
            if then.tm_year == today.tm_year { (w().this_year)(then.tm_mday, month, &time) } else { (w().long_ago)(then.tm_mday, month, then.tm_year + 1900) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_have_names() {
        let now = SystemTime::now();
        let hours = |h: u64| now - Duration::from_secs(h * 3600);
        assert!(when(now, now).starts_with("Today, "));
        assert!(when(hours(24), now).starts_with("Yesterday, "));
        assert!(!when(hours(72), now).contains("day,"));
        let years_ago = when(hours(3 * 366 * 24), now);
        assert!(years_ago.contains(" 20") && !years_ago.contains(':'), "{years_ago}");
    }
}
