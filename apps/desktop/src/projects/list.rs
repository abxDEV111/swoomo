//! U8. What there is: one thread reads all projects and looks again every other
//! second, and another one makes their pictures. The window never waits for a disk.

use crate::editor::{Recorder, be_nice};
use crate::engine::lock;
use crate::settings::Order;
use crate::words::bar as w;
use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use swoomo_control::{cache_folder, recordings_folders};
use swoomo_project::{Cuts, EXTENSION, Project, State as Recorded};

/// The shorter side of a picture: enough for the largest cards on a sharp screen.
const LINES: u32 = 240;
/// So many pictures stay on the graphics card. Each one takes about 400 kB.
const MOST: usize = 96;
/// How often it looks for changes that other windows have made.
const AGAIN: Duration = Duration::from_secs(2);
/// While someone edits, a new picture waits for this long without a change.
const STILL: Duration = Duration::from_secs(3);

/// Says whether a file is still the same: when it was changed, and its size.
type Stamp = Option<(SystemTime, u64)>;

#[derive(Debug, Clone, PartialEq)]
pub struct One {
    pub path: PathBuf,
    pub name: String,
    /// Without what was cut out.
    pub seconds: f64,
    /// When it was recorded.
    pub made: SystemTime,
    /// None until it is known.
    pub size: Option<u64>,
    /// R17. Another program made the video.
    pub import: bool,
    recording: Stamp,
    edit: Stamp,
}

impl One {
    /// "Today, 14:02", in the language of now.
    pub fn when(&self) -> String {
        when(self.made, SystemTime::now())
    }
}

fn stamp(file: &Path) -> Stamp {
    let m = file.metadata().ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// None if it is no project, or still being recorded.
fn read(path: PathBuf) -> Option<One> {
    let project = Project::open(&path).ok()?;
    // Before they are read, so that no later change is missed.
    let (recording, edit) = stamps(&path);
    let r = project.load().ok().filter(|r| r.state != Recorded::Recording)?;
    let clips = project.load_edit().map(|e| e.clips).unwrap_or_default();
    let length = Cuts::new(&clips, r.duration_ns(r.start_ns)).length();
    Some(One {
        name: swoomo_export::name_of(&path),
        seconds: length as f64 / 1e9,
        made: recording.map_or(UNIX_EPOCH, |s| s.0),
        size: None,
        import: r.import.is_some(),
        recording,
        edit,
        path,
    })
}

fn stamps(path: &Path) -> (Stamp, Stamp) {
    (stamp(&path.join("recording.json")), stamp(&path.join("project.json")))
}

/// All projects in these folders. What has not changed since `before` is not read
/// again.
fn look(folders: &[PathBuf], before: &[One]) -> Vec<One> {
    let known: HashMap<&Path, &One> = before.iter().map(|o| (o.path.as_path(), o)).collect();
    let all = folders.iter().filter_map(|f| f.read_dir().ok()).flat_map(Iterator::flatten).map(|e| e.path());
    all.filter(|p| p.extension().is_some_and(|x| x == EXTENSION))
        .filter_map(|p| match known.get(p.as_path()) {
            Some(o) if (o.recording, o.edit) == stamps(&p) => Some((*o).clone()),
            _ => read(p),
        })
        .collect()
}

/// In this order, and only those with all of these words in their names.
pub fn sorted(all: &[One], order: Order, wanted: &str) -> Vec<One> {
    let words: Vec<String> = wanted.split_whitespace().map(str::to_lowercase).collect();
    let fits = |o: &&One| { let name = o.name.to_lowercase(); words.iter().all(|w| name.contains(w)) };
    let mut out: Vec<One> = all.iter().filter(fits).cloned().collect();
    // The name also decides between two that are the same.
    out.sort_by_cached_key(|o| (o.name.to_lowercase(), o.path.clone()));
    match order {
        Order::Newest => out.sort_by_key(|o| std::cmp::Reverse(o.made)),
        Order::Name => {}
        Order::Longest => out.sort_by(|a, b| b.seconds.total_cmp(&a.seconds)),
        Order::Largest => out.sort_by_key(|o| std::cmp::Reverse(o.size)),
    }
    out
}

#[derive(Default)]
struct State {
    quit: bool,
    /// Look again at once.
    ask: bool,
    /// None until the folders have been read.
    all: Option<Arc<Vec<One>>>,
    /// Counts the changes of this window. What was read before one is old.
    turn: u64,
    /// The projects whose pictures show now.
    wanted: Vec<One>,
    pictures: HashMap<PathBuf, Picture>,
    shown: u64,
}

struct Picture {
    /// None if there cannot be one.
    texture: Option<TextureHandle>,
    /// What it was made from.
    of: (Stamp, Stamp),
    /// When it last showed, counted in `State::shown`.
    used: u64,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct List(Shared);

impl List {
    pub fn start(ctx: &Context) -> Self {
        let shared = Shared::default();
        for (name, run) in [("projects", follow as fn(&Shared, &Context)), ("pictures", draw)] {
            let (s, ctx) = (shared.clone(), ctx.clone());
            let _ = std::thread::Builder::new().name(name.into()).spawn(move || run(&s, &ctx));
        }
        Self(shared)
    }

    pub fn all(&self) -> Option<Arc<Vec<One>>> {
        lock(&self.0.0).all.clone()
    }

    pub fn look_again(&self) {
        lock(&self.0.0).ask = true;
        self.0.1.notify_all();
    }

    /// Shows at once what this window has done. The files say the same soon.
    fn change(&self, f: impl FnOnce(&mut Vec<One>, &mut HashMap<PathBuf, Picture>)) {
        {
            let mut s = lock(&self.0.0);
            let s = &mut *s;
            s.turn += 1;
            if let Some(all) = &mut s.all {
                f(Arc::make_mut(all), &mut s.pictures);
            }
        }
        self.look_again();
    }

    pub fn gone(&self, path: &Path) {
        self.change(|all, _| all.retain(|o| o.path != path));
    }

    pub fn renamed(&self, from: &Path, to: &Path) {
        self.change(|all, pictures| {
            if let Some(o) = all.iter_mut().find(|o| o.path == from) {
                (o.name, o.path) = (swoomo_export::name_of(to), to.to_owned());
            }
            if let Some(p) = pictures.remove(from) {
                pictures.insert(to.to_owned(), p);
            }
        });
    }

    /// The last picture of this project, also while a newer one is made.
    pub fn picture(&self, path: &Path) -> Option<TextureHandle> {
        lock(&self.0.0).pictures.get(path).and_then(|p| p.texture.clone())
    }

    /// Once in every turn: these can be seen now.
    pub fn show(&self, wanted: Vec<One>) {
        let mut s = lock(&self.0.0);
        if s.wanted == wanted {
            return;
        }
        s.shown += 1;
        let now = s.shown;
        for o in &wanted {
            if let Some(p) = s.pictures.get_mut(&o.path) {
                p.used = now;
            }
        }
        s.wanted = wanted;
        self.0.1.notify_all();
    }
}

impl Drop for List {
    fn drop(&mut self) {
        lock(&self.0.0).quit = true;
        self.0.1.notify_all();
    }
}

fn follow(shared: &Shared, ctx: &Context) {
    loop {
        let (before, turn) = {
            let mut s = lock(&shared.0);
            s.ask = false;
            (s.all.clone(), s.turn)
        };
        let now = look(&recordings_folders(), before.as_deref().map_or(&[], Vec::as_slice));
        // Something has changed meanwhile, so what was read may be older.
        let put = |now: &[One]| {
            let mut s = lock(&shared.0);
            if s.turn != turn {
                return false;
            }
            if s.all.as_ref().is_none_or(|a| a.as_slice() != now) {
                s.all = Some(Arc::new(now.to_vec()));
                ctx.request_repaint();
            }
            true
        };
        // Counting all files takes longer, so the first list shows before that.
        if before.is_none() && !put(&now) {
            continue;
        }
        if now.iter().any(|o| o.size.is_none()) {
            let sized: Vec<One> = now.into_iter().map(|o| One { size: o.size.or_else(|| Some(swoomo_export::size_of(&o.path))), ..o }).collect();
            if !put(&sized) {
                continue;
            }
        } else if !put(&now) {
            continue;
        }
        let s = lock(&shared.0);
        let (s, _) = shared.1.wait_timeout_while(s, AGAIN, |s| !s.quit && !s.ask).unwrap_or_else(PoisonError::into_inner);
        if s.quit {
            return;
        }
    }
}

impl State {
    /// The next one that needs a picture, and otherwise whether one will later.
    fn next(&self) -> Result<One, bool> {
        let mut later = false;
        for o in &self.wanted {
            let had = self.pictures.get(&o.path);
            if had.is_some_and(|p| p.of == (o.recording, o.edit)) {
                continue;
            }
            // The first one shows at once.
            let busy = had.is_some() && o.edit.is_some_and(|e| e.0.elapsed().is_ok_and(|t| t < STILL));
            if !busy {
                return Ok(o.clone());
            }
            later = true;
        }
        Err(later)
    }
}

fn draw(shared: &Shared, ctx: &Context) {
    be_nice(5);
    let (cache, recorder) = (cache_folder().ok(), Recorder::default());
    loop {
        let one = {
            let mut s = lock(&shared.0);
            loop {
                if s.quit {
                    return;
                }
                // A recording must not lose pictures to this.
                match s.next().and_then(|o| if recorder.runs() { Err(true) } else { Ok(o) }) {
                    Ok(o) => break o,
                    Err(later) => {
                        let rest = if later { Duration::from_secs(1) } else { Duration::from_secs(3600) };
                        s = shared.1.wait_timeout(s, rest).unwrap_or_else(PoisonError::into_inner).0;
                    }
                }
            }
        };
        let made = Project::open(&one.path).and_then(|p| swoomo_export::cover(&p, LINES, cache.as_deref()));
        let texture = made.map_err(|e| eprintln!("{} has no picture: {e:#}", one.path.display())).ok().map(|c| {
            let pixels = c.pixels.as_chunks::<3>().0.iter().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect();
            ctx.load_texture("project", ColorImage::new([c.width as usize, c.height as usize], pixels), TextureOptions::LINEAR)
        });
        let mut s = lock(&shared.0);
        let used = s.shown;
        // It was renamed meanwhile, and keeps the picture that it had.
        if !s.wanted.iter().any(|o| o.path == one.path) && !one.path.is_dir() {
            continue;
        }
        s.pictures.insert(one.path, Picture { texture, of: (one.recording, one.edit), used });
        while s.pictures.len() > MOST {
            let Some(old) = s.pictures.iter().min_by_key(|p| p.1.used).map(|p| p.0.clone()) else { break };
            s.pictures.remove(&old);
        }
        drop(s);
        ctx.request_repaint();
    }
}

/// In local time.
pub fn time_parts(t: SystemTime) -> libc::tm {
    let s = t.duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_secs() as libc::time_t;
    // SAFETY: a plain C call that fills a local value.
    unsafe {
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&s, &mut out);
        out
    }
}

/// "Today, 14:02", for a time in seconds since 1970.
pub fn when_was(seconds: u64) -> String {
    when(UNIX_EPOCH + Duration::from_secs(seconds), SystemTime::now())
}

fn when(t: SystemTime, now: SystemTime) -> String {
    let (then, today) = (time_parts(t), time_parts(now));
    let yesterday = time_parts(now - Duration::from_secs(86400));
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
    use std::fs;
    use swoomo_project::{Backend, Edit, Recording, Source, SourceKind};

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

    fn project(folder: &Path, name: &str, state: Recorded) -> Project {
        let p = Project::create(folder, name).unwrap();
        p.save(&Recording { state, ..Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: "Test".into(), crop: None }, 1000) }).unwrap();
        p
    }

    #[test]
    fn u8_it_finds_all_projects_and_reads_only_what_is_new() {
        let t = tempfile::tempdir().unwrap();
        let folders = [t.path().to_owned(), t.path().join("not there")];
        let first = project(t.path(), "First", Recorded::Finished);
        project(t.path(), "Second", Recorded::Recovered);
        project(t.path(), "Now", Recorded::Recording);
        fs::create_dir(t.path().join("Empty.swoomo")).unwrap();
        fs::write(t.path().join("Video.mp4"), "").unwrap();
        let mut all = look(&folders, &[]);
        all.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!(all.iter().map(|o| o.name.as_str()).collect::<Vec<_>>(), ["First", "Second"]);

        // What is known stays, also its size.
        all.iter_mut().for_each(|o| o.size = Some(7));
        assert!(look(&folders, &all).iter().all(|o| o.size == Some(7)));
        first.save_edit(&Edit { auto_zoom: false, ..Edit::default() }).unwrap();
        let again = look(&folders, &all);
        assert_eq!(again.iter().filter(|o| o.size.is_none()).map(|o| o.name.as_str()).collect::<Vec<_>>(), ["First"]);
    }

    #[test]
    fn u8_projects_can_be_sorted_and_found() {
        let one = |name: &str, seconds, made, size| One {
            path: format!("/{name}").into(),
            name: name.into(),
            seconds,
            made: UNIX_EPOCH + Duration::from_secs(made),
            size: Some(size),
            import: false,
            recording: None,
            edit: None,
        };
        let all = [one("Welcome tour", 60.0, 30, 5), one("für Köln", 90.0, 10, 9), one("Tour of the shop", 30.0, 20, 1), one("anna", 30.0, 20, 1)];
        let names = |order, wanted: &str| sorted(&all, order, wanted).into_iter().map(|o| o.name).collect::<Vec<_>>();
        assert_eq!(names(Order::Newest, ""), ["Welcome tour", "anna", "Tour of the shop", "für Köln"]);
        assert_eq!(names(Order::Name, ""), ["anna", "für Köln", "Tour of the shop", "Welcome tour"]);
        assert_eq!(names(Order::Longest, "")[..2], ["für Köln", "Welcome tour"]);
        assert_eq!(names(Order::Largest, "")[..2], ["für Köln", "Welcome tour"]);
        assert_eq!(names(Order::Name, " TOUR "), ["Tour of the shop", "Welcome tour"]);
        assert_eq!(names(Order::Name, "tour wel"), ["Welcome tour"]);
        assert_eq!(names(Order::Name, "köln"), ["für Köln"]);
        assert!(names(Order::Name, "nothing").is_empty());
    }
}
