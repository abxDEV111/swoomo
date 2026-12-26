//! E18, E19. Which texts and shapes there are at each moment, where, and how
//! they come in and go out.

use crate::item::{COMES, in_video_between};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use swoomo_notes::{Added, Caps, Extent, Letters, Painter, Scale};
use swoomo_project::{Cuts, Edit, KeyStyle, Motion, Note, NoteKind, Wall};
use swoomo_render::{Area, NoteAt, NoteImage};

/// Typing takes this long for each letter, and never more than this part of the
/// whole time.
const LETTER: i64 = 45_000_000;
const TYPING: f32 = 0.6;
/// How far it slides, on the canvas.
const WAY: f32 = 40.0;
/// Finished pictures are kept, up to this many bytes.
const MOST: usize = 384 << 20;
/// The closest a picture is drawn for a zoom.
const CLOSEST: f32 = 8.0;

/// Draws texts and shapes, and remembers them. The preview, an export and the
/// editor's handles all ask here.
pub struct Notes {
    folder: PathBuf,
    room: Mutex<Option<Room>>,
    fonts: OnceLock<Arc<Vec<String>>>,
}

struct Room {
    painter: Painter,
    pictures: Vec<Kept>,
    known: Vec<Known>,
    /// C10. The last ones come last.
    caps: Vec<KeptCaps>,
    turn: u64,
}

struct Kept {
    note: Note,
    scale: Scale,
    letters: Option<usize>,
    left: i32,
    top: i32,
    level: f32,
    image: Arc<NoteImage>,
    used: u64,
}

struct KeptCaps {
    keys: Vec<String>,
    look: (KeyStyle, bool),
    size: (f32, f32),
    /// The editor and an export may need it in two sizes.
    drawn: Vec<DrawnCaps>,
}

/// C10. A picture of pressed keys.
#[derive(Clone)]
pub(crate) struct DrawnCaps {
    pub image: Arc<NoteImage>,
    /// Its corner, from that of the keys without their shadow.
    pub left: f32,
    pub top: f32,
    /// The keys on the canvas, and pixels for each one of it.
    pub size: (f32, f32),
    pub pixels: f32,
}

struct Known {
    note: Note,
    unit: (f32, f32),
    extent: Extent,
    letters: Letters,
}

/// Without what does not change its picture.
fn bare(n: &Note) -> Note {
    let still = Note::default();
    Note { start: 0, end: 0, moves: true, x: 0.0, y: 0.0, comes: still.comes, goes: still.goes, ..n.clone() }
}

impl Notes {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder, room: Mutex::new(None), fonts: OnceLock::new() }
    }

    fn with<T>(&self, work: impl FnOnce(&mut Room) -> T) -> T {
        let mut room = self.room.lock().unwrap_or_else(PoisonError::into_inner);
        work(room.get_or_insert_with(|| {
            let painter = Painter::new(self.folder.clone());
            let _ = self.fonts.set(painter.names());
            Room { painter, pictures: vec![], known: vec![], caps: vec![], turn: 0 }
        }))
    }

    /// Looks for the fonts of the computer. That takes a moment, so a window
    /// does it beside its other work.
    pub fn prepare(&self) {
        self.with(|_| ());
    }

    /// The fonts of the computer, without our own. None until they are known.
    pub fn fonts(&self) -> Option<Arc<Vec<String>>> {
        self.fonts.get().cloned()
    }

    /// Whether this font is there. It says yes until that is known.
    pub fn knows(&self, font: &str) -> bool {
        self.fonts.get().is_none_or(|all| swoomo_notes::has(all, font))
    }

    /// Whether its picture is still in the project.
    pub fn has_picture(&self, n: &Note) -> bool {
        self.folder.join(&n.file).is_file()
    }

    /// Copies a picture into the project.
    pub fn add_picture(&self, from: &Path) -> anyhow::Result<Added> {
        swoomo_notes::add_picture(from, &self.folder)
    }

    /// C10. Pressed keys. `pixels` says how large to draw them, for this width.
    pub(crate) fn caps(&self, c: &Caps, pixels: impl Fn(f32) -> f32) -> Option<DrawnCaps> {
        self.with(|r| {
            let look = (c.style, c.dark);
            let mut k = match r.caps.iter().position(|k| k.keys == c.keys && k.look == look) {
                Some(i) => r.caps.remove(i),
                None => KeptCaps { keys: c.keys.to_vec(), look, size: r.painter.caps_size(c), drawn: vec![] },
            };
            let pixels = pixels(k.size.0);
            let found = match k.drawn.iter().find(|d| d.pixels == pixels) {
                Some(d) => Some(d.clone()),
                None => r.painter.caps(c, pixels).map(|d| {
                    let image = Arc::new(NoteImage { width: d.width, height: d.height, rgba: d.rgba });
                    let d = DrawnCaps { image, left: d.left as f32, top: d.top as f32, size: k.size, pixels };
                    if k.drawn.len() > 1 {
                        k.drawn.remove(0);
                    }
                    k.drawn.push(d.clone());
                    d
                }),
            };
            if r.caps.len() >= 24 {
                r.caps.remove(0);
            }
            r.caps.push(k);
            found
        })
    }

    /// Whether no font of this computer has some of its letters.
    pub fn is_lost(&self, n: &Note) -> bool {
        self.with(|r| r.known(n, (1920.0, 1080.0)).1.lost)
    }

    /// The same for a window, which cannot wait. None while something is drawn.
    pub fn is_lost_now(&self, n: &Note) -> Option<bool> {
        let mut room = self.room.try_lock().ok()?;
        Some(room.as_mut()?.known(n, (1920.0, 1080.0)).1.lost)
    }

    /// How much room it takes on the canvas, from its middle.
    fn extent(&self, n: &Note, unit: (f32, f32)) -> Extent {
        self.with(|r| r.known(n, unit).0)
    }

    fn steps(&self, n: &Note, unit: (f32, f32)) -> usize {
        self.with(|r| r.known(n, unit).1.steps)
    }

    /// What is missing on this computer for the texts and pictures of a video.
    pub fn missing(&self, edit: &Edit) -> Vec<Missing> {
        let mut out = vec![];
        // L1. The picture behind the recording.
        if let Some(Wall::Own(file)) = edit.frame.as_ref().and_then(|f| f.wall.as_ref())
            && !self.folder.join(file).is_file()
        {
            out.push(Missing::Picture(file.clone()));
        }
        let notes = edit.notes.iter().filter(|_| !edit.rows.notes.hidden);
        for n in notes.chain(edit.clips.iter().filter_map(|c| Some(&c.title.as_ref()?.text))) {
            let lost = match n.kind {
                NoteKind::Text => {
                    let known = self.with(|r| r.painter.has(&n.font));
                    if !known { Some(Missing::Font(n.font.clone())) } else { self.is_lost(n).then(|| Missing::Letters(n.words.clone())) }
                }
                NoteKind::Picture => (!self.has_picture(n)).then(|| Missing::Picture(n.file.clone())),
                _ => None,
            };
            out.extend(lost.filter(|l| !out.contains(l)));
        }
        out
    }
}

/// Something that a video needs and that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    /// Our own takes its place.
    Font(String),
    /// No font has some letters of this text.
    Letters(String),
    /// A picture of the project.
    Picture(String),
}

impl Room {
    fn known(&mut self, n: &Note, unit: (f32, f32)) -> (Extent, Letters) {
        let note = bare(n);
        if let Some(k) = self.known.iter().find(|k| k.unit == unit && k.note == note) {
            return (k.extent, k.letters);
        }
        let k = Known { extent: self.painter.extent(&note, unit), letters: self.painter.letters(&note, unit), note, unit };
        let known = (k.extent, k.letters);
        // While someone types, every letter leaves an old one behind.
        if self.known.len() >= 200 {
            self.known.drain(..100);
        }
        self.known.push(k);
        known
    }

    fn draw(&mut self, n: &Note, scale: Scale, letters: Option<usize>) -> Option<&Kept> {
        self.turn += 1;
        let note = bare(n);
        let at = match self.pictures.iter().position(|k| k.scale == scale && k.letters == letters && k.note == note) {
            Some(i) => i,
            None => {
                let d = self.painter.draw(&note, &scale, letters)?;
                let image = Arc::new(NoteImage { width: d.width, height: d.height, rgba: d.rgba });
                let mut all: usize = self.pictures.iter().map(|k| k.image.rgba.len()).sum::<usize>() + image.rgba.len();
                self.pictures.sort_by_key(|k| k.used);
                let old = self.pictures.iter().take_while(|k| { let too_much = all > MOST; all -= if too_much { k.image.rgba.len() } else { 0 }; too_much }).count();
                self.pictures.drain(..old);
                self.pictures.push(Kept { note, scale, letters, left: d.left, top: d.top, level: d.level, image, used: 0 });
                self.pictures.len() - 1
            }
        };
        self.pictures[at].used = self.turn;
        self.pictures.get(at)
    }
}

/// Where things are at a moment, for a video of one size.
pub(crate) struct Around<'a> {
    pub canvas: (f32, f32),
    /// The whole recorded picture on the canvas, without any zoom.
    pub whole: Area,
    /// Pixels of the video for each one of the canvas: across, down, and both.
    pub k: (f32, f32),
    pub scale: f32,
    /// What moved a place of the canvas when the picture is not in its usual
    /// place, and how much larger that made it.
    pub moved: &'a dyn Fn(f32, f32) -> (f32, f32),
    pub by: f32,
    /// The part of the video that a zoom shows, in its pixels.
    pub view: Area,
    pub size: (u32, u32),
    /// How much of the recording shows while the camera covers it.
    pub seen: f32,
    /// The recorded picture in the video, while a zoom stays inside of it.
    pub clip: Option<(Area, f32)>,
    /// E20. See `Scale`.
    pub tight: bool,
}

impl Around<'_> {
    /// E20. For a title card, which has no zoom and no camera.
    pub fn flat(canvas: (f32, f32), size: (u32, u32)) -> Self {
        let k = (size.0 as f32 / canvas.0, size.1 as f32 / canvas.1);
        let view = Area::new(0.0, 0.0, size.0 as f32, size.1 as f32);
        Self { canvas, whole: Area::new(0.0, 0.0, canvas.0, canvas.1), k, scale: k.0.min(k.1), moved: &|x, y| (x, y), by: 1.0, view, size, seen: 1.0, clip: None, tight: true }
    }

    /// What the place of a note counts in, on the canvas.
    fn field(&self, n: &Note) -> Area {
        if n.moves { self.whole } else { Area::new(0.0, 0.0, self.canvas.0, self.canvas.1) }
    }

    /// From a place without zooms to where it is now, in pixels of the video, and
    /// how much larger.
    fn now(&self, n: &Note, (x, y): (f32, f32)) -> ((f32, f32), f32) {
        if !n.moves {
            return ((x, y), 1.0);
        }
        let zoom = self.size.0 as f32 / self.view.width;
        let (x, y) = (self.moved)(x / self.k.0, y / self.k.1);
        let by = self.by * zoom;
        (((x * self.k.0 - self.view.x) * zoom, (y * self.k.1 - self.view.y) * zoom), if (by - 1.0).abs() < 1e-4 { 1.0 } else { by })
    }
}

/// The texts and shapes of a video, with the times when they show.
pub(crate) struct Shown {
    /// Their numbers in the settings, and when they show in the video.
    all: Vec<(usize, Note, Range<i64>)>,
    notes: Arc<Notes>,
}

/// How it looks while it comes or goes.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    alpha: f32,
    size: f32,
    down: f32,
    letters: Option<usize>,
}

const STILL: Pose = Pose { alpha: 1.0, size: 1.0, down: 0.0, letters: None };

pub(crate) fn soft(v: f32) -> f32 {
    v * v * (3.0 - 2.0 * v)
}

/// How long typing takes at most, if the text shows for this long.
pub(crate) fn typing(n: &Note, length: i64) -> i64 {
    (LETTER * n.words.chars().count() as i64).min((length as f32 * TYPING) as i64)
}

/// `steps` tells how many letters a text has.
fn pose(n: &Note, r: &Range<i64>, t: i64, steps: impl FnOnce() -> usize) -> Pose {
    let length = r.end - r.start;
    let time = COMES.min(length / 3).max(1) as f32;
    let (since, left) = ((t - r.start) as f32, (r.end - t) as f32);
    let mut p = STILL;
    if n.comes == Motion::Typed {
        let steps = steps().max(1);
        let each = (LETTER as f32).min(length as f32 * TYPING / steps as f32);
        let shown = (since / each) as usize + 1;
        p.letters = (shown < steps).then_some(shown);
        p.alpha = (since / (time * 0.4)).min(1.0);
    } else if since < time {
        let v = since / time;
        match n.comes {
            Motion::Fade => p.alpha = soft(v),
            Motion::Slide => (p.alpha, p.down) = (soft(v), WAY * (1.0 - v).powi(3)),
            Motion::Pop => {
                // A little too large at first.
                let u = v - 1.0;
                (p.alpha, p.size) = ((v * 2.5).min(1.0), 0.6 + 0.4 * (1.0 + 2.7 * u * u * u + 1.7 * u * u));
            }
            Motion::Typed | Motion::None => {}
        }
    }
    if left < time {
        let v = left / time;
        match n.goes {
            Motion::Fade => p.alpha *= soft(v),
            Motion::Slide => (p.alpha, p.down) = (p.alpha * soft(v), p.down + WAY * (1.0 - v) * (1.0 - v)),
            Motion::Pop => (p.alpha, p.size) = (p.alpha * soft(v), p.size * (0.6 + 0.4 * soft(v))),
            Motion::Typed | Motion::None => {}
        }
    }
    p
}

impl Shown {
    pub fn new(edit: &Edit, cuts: &Cuts, notes: Arc<Notes>) -> Self {
        let all = edit.notes.iter().enumerate().filter(|_| !edit.rows.notes.hidden);
        Self { all: all.filter_map(|(i, n)| Some((i, n.clone(), in_video_between(n.start, n.end, cuts)?))).collect(), notes }
    }

    #[cfg(test)]
    pub fn none() -> Self {
        Self { all: vec![], notes: Arc::new(Notes::new(std::env::temp_dir())) }
    }

    pub fn scene(&self, t: i64, a: &Around) -> Vec<NoteAt> {
        self.all.iter().filter(|n| n.2.contains(&t)).filter_map(|(_, n, r)| self.one(n, r, t, a)).collect()
    }

    /// One of them, which shows from when to when.
    pub fn one(&self, n: &Note, r: &Range<i64>, t: i64, a: &Around) -> Option<NoteAt> {
        // A text without words can be chosen in the editor, but nobody else sees it.
        if n.kind == NoteKind::Text && n.words.trim().is_empty() {
            return None;
        }
        let field = a.field(n);
        let unit = (field.width, field.height);
        let p = pose(n, r, t, || self.notes.steps(n, unit));
        let alpha = p.alpha * if n.moves { a.seen } else { 1.0 };
        if alpha <= 0.0 {
            return None;
        }
        // In sixteenths of a pixel, so that small changes do not need a new
        // picture. When nothing moves, its pixels are those of the video.
        let rest = |at: f32, k: f32| { let v = (at * k * 16.0).round() / 16.0; (v.floor(), v - v.floor()) };
        let (x, y) = (rest(field.x + n.x * unit.0, a.k.0), rest(field.y + n.y * unit.1, a.k.1));
        let ((px, py), by) = a.now(n, (x.0 + x.1, y.0 + y.1));
        let level = if by <= 1.0 { 1.0 } else { (by * 0.99).log2().ceil().exp2().clamp(1.0, CLOSEST) };
        let scale = Scale { unit, pixels: a.scale, part: (x.1, y.1), level, tight: a.tight };
        self.notes.with(|room| {
            let k = room.draw(n, scale, p.letters)?;
            let s = by * p.size;
            let whole = |v: f32| if (v - v.round()).abs() < 0.01 { v.round() } else { v };
            let area = Area::new(
                whole(px + (k.left as f32 - x.1) * s),
                whole(py + (k.top as f32 - y.1) * s + p.down * a.scale * by),
                k.image.width as f32 / k.level * s,
                k.image.height as f32 / k.level * s,
            );
            Some(NoteAt { image: k.image.clone(), area, alpha, above: !n.moves, clip: a.clip.filter(|_| n.moves) })
        })
    }

    /// Where it is without its movement: a box in parts of the video's size.
    pub fn place(&self, n: &Note, a: &Around) -> Area {
        let field = a.field(n);
        let e = self.notes.extent(n, (field.width, field.height));
        let ((x, y), by) = a.now(n, ((field.x + n.x * field.width) * a.k.0, (field.y + n.y * field.height) * a.k.1));
        let (s, (w, h)) = (a.scale * by, (a.size.0 as f32, a.size.1 as f32));
        Area::new((x + e.left * s) / w, (y + e.top * s) / h, (e.right - e.left) * s / w, (e.bottom - e.top) * s / h)
    }

    /// All that are there now: their numbers in the settings, and their places.
    pub fn places(&self, t: i64, a: &Around) -> Vec<(usize, Area)> {
        self.all.iter().filter(|n| n.2.contains(&t) && (a.seen > 0.5 || !n.1.moves)).map(|(i, n, _)| (*i, self.place(n, a))).collect()
    }
}

impl crate::Movie {
    pub fn notes(&self) -> &Arc<Notes> {
        &self.notes
    }
}

/// For the programs: says on the terminal what is missing.
pub fn say_missing(movie: &crate::Movie, edit: &Edit) {
    for m in movie.notes().missing(edit) {
        match m {
            Missing::Font(name) => eprintln!("the font \"{name}\" is not on this computer. Inter takes its place"),
            Missing::Letters(words) => eprintln!("no font on this computer has all letters of \"{words}\""),
            Missing::Picture(file) => eprintln!("the picture {file} is missing in the project"),
        }
    }
    if let Some(m) = edit.music.as_ref().filter(|m| !edit.rows.music.hidden && !movie.project.music().join(&m.file).is_file()) {
        eprintln!("the music \"{}\" is missing in the project", m.name);
    }
    let there = crate::takes_there(movie, edit).len();
    if there < edit.takes.len() && !edit.rows.microphone.hidden {
        eprintln!("{} of the voices that were recorded afterwards are missing in the project", edit.takes.len() - there);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    #[test]
    fn e18_every_way_in_and_out_starts_and_ends_softly() {
        let r = 1000 * MS..4000 * MS;
        for m in [Motion::Fade, Motion::Slide, Motion::Pop, Motion::Typed, Motion::None] {
            let n = Note { comes: m, goes: if m == Motion::Typed { Motion::None } else { m }, ..Note::default() };
            let at = |t: i64| pose(&n, &r, t, || 10);
            // All of it is there in the middle, whatever it is.
            assert_eq!(at(2500 * MS), STILL, "{m:?}");
            if m != Motion::None {
                assert!(at(r.start).alpha < 0.01, "{m:?}");
            }
            if n.goes != Motion::None {
                assert!(at(r.end - 1).alpha < 0.01, "{m:?}");
            }
            // No jump from one picture to the next at 60 a second.
            let mut old = at(r.start);
            for t in (r.start..r.end).step_by((16 * MS) as usize) {
                let p = at(t);
                assert!((p.alpha - old.alpha).abs() < 0.2 && (p.size - old.size).abs() < 0.12 && (p.down - old.down).abs() < 9.0, "{m:?} {t}: {old:?} {p:?}");
                old = p;
            }
        }
    }

    #[test]
    fn e18_typing_is_steady_and_always_finishes() {
        let typed = Note { comes: Motion::Typed, goes: Motion::None, ..Note::default() };
        let r = 0..3000 * MS;
        let shown = |t: i64, steps: usize| pose(&typed, &r, t, || steps).letters;
        assert_eq!([shown(0, 10), shown(44 * MS, 10), shown(46 * MS, 10), shown(500 * MS, 10)], [Some(1), Some(1), Some(2), None]);
        // A long text hurries.
        assert!(shown(1700 * MS, 900).is_some_and(|n| n > 800) && shown(1801 * MS, 900).is_none());
        assert_eq!(shown(10, 0), None);
    }

    #[test]
    fn e18_pictures_are_made_once_and_old_ones_leave() {
        let notes = Notes::new(std::env::temp_dir());
        let n = Note { fill: 1.0, width: 1.0, height: 1.0, ..Note::new(NoteKind::Box, 1.0) };
        let draw = |n: &Note, pixels: f32| notes.with(|r| r.draw(n, Scale { unit: (1920.0, 1080.0), pixels, part: (0.0, 0.0), level: 1.0, tight: false }, None).unwrap().image.clone());
        let first = draw(&n, 1.0);
        // Another time or place needs no other picture, another colour does.
        assert!(Arc::ptr_eq(&first, &draw(&Note { start: 5, x: 0.1, goes: Motion::Pop, ..n.clone() }, 1.0)));
        assert!(!Arc::ptr_eq(&first, &draw(&Note { color: [1; 3], ..n.clone() }, 1.0)));
        for i in 0..60 {
            draw(&n, 1.01 + i as f32 * 0.005);
        }
        let held: usize = notes.with(|r| r.pictures.iter().map(|k| k.image.rgba.len()).sum());
        assert!(held <= MOST, "{held}");
        assert!(!Arc::ptr_eq(&first, &draw(&n, 1.0)), "the oldest one left");
    }
}
