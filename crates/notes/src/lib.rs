//! E18, E19. Draws texts, shapes, own pictures and free drawings, each one as a
//! picture of its own. Where it stands, and when, is decided elsewhere.
//!
//! Lengths are in pixels of a video of 1080 lines, and grow with it.

mod keys;
mod own;
mod shapes;
mod text;

pub use keys::Caps;
pub use own::{Added, add_picture, behind, behind_of, clean, clear, keep};

use cosmic_text::fontdb::{Database, Source};
use cosmic_text::{FontSystem, PlatformFallback, SwashCache, fontdb};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use swoomo_project::{Color, Note, NoteKind};
use tiny_skia::{Paint, Pixmap, Transform};

/// Inter, by The Inter Project Authors. SIL Open Font License 1.1.
pub const INTER: &[u8] = include_bytes!("../assets/Inter.ttf");

/// Pictures never get larger than this, whatever the zoom.
const MOST_SIDE: f32 = 8192.0;
const MOST_PIXELS: f32 = 9e6; // a little more than all of a 4K video

/// A part of a picture around a middle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Extent {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Extent {
    fn around(width: f32, height: f32) -> Self {
        Self { left: -width / 2.0, top: -height / 2.0, right: width / 2.0, bottom: height / 2.0 }
    }

    fn grow(self, by: f32) -> Self {
        Self { left: self.left - by, top: self.top - by, right: self.right + by, bottom: self.bottom + by }
    }
}

/// How to draw something.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    /// How long 1.0 of its width and height is.
    pub unit: (f32, f32),
    /// Pixels of the video for each unit, without any zoom.
    pub pixels: f32,
    /// Which part of a pixel its middle stands on. That way it is sharp and
    /// also exactly in its place.
    pub part: (f32, f32),
    /// Draws it this much larger, for zooms.
    pub level: f32,
    /// The field behind a text ends beside its longest line, also if there is
    /// room for longer ones.
    pub tight: bool,
}

/// A finished picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    /// Its corner, in whole pixels of the video from the one with the middle.
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    /// Its own pixels for each pixel of the video without a zoom.
    pub level: f32,
    /// Colours are multiplied by alpha.
    pub rgba: Vec<u8>,
}

/// What a text is like on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Letters {
    /// How many steps it takes to type it.
    pub steps: usize,
    /// No font here has some of its letters.
    pub lost: bool,
}

pub struct Painter {
    fonts: FontSystem,
    glyphs: SwashCache,
    /// The name of our own font.
    ours: String,
    /// All families, in the order of the alphabet.
    names: Arc<Vec<String>>,
    /// Whether a font has coloured letters, such as emoji.
    colorful: HashMap<fontdb::ID, bool>,
    /// Where own pictures lie, and those that were read, each with smaller ones.
    folder: PathBuf,
    pictures: HashMap<String, Arc<Vec<Pixmap>>>,
}

impl Painter {
    /// Looks for all fonts of the computer, which takes a moment.
    pub fn new(folder: PathBuf) -> Self {
        let mut db = Database::new();
        let own = db.load_font_source(Source::Binary(Arc::new(INTER)));
        let ours = own.first().and_then(|id| Some(db.face(*id)?.families.first()?.0.clone())).unwrap_or_default();
        db.load_system_fonts();
        Self::with(db, ours, folder)
    }

    fn with(mut db: Database, ours: String, folder: PathBuf) -> Self {
        db.set_sans_serif_family(ours.clone());
        let mut names: Vec<String> = db.faces().filter_map(|f| Some(f.families.first()?.0.clone())).filter(|n| !n.starts_with('.') && *n != ours).collect();
        names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
        names.dedup();
        // It decides which of the Chinese, Japanese and Korean forms to use.
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty())).unwrap_or_default();
        let locale = locale.split(['.', '@']).next().unwrap_or("en-US").replace('_', "-");
        let fonts = FontSystem::new_with_locale_and_db_and_fallback(locale, db, PlatformFallback);
        Self { fonts, glyphs: SwashCache::new(), ours, names: Arc::new(names), colorful: HashMap::new(), folder, pictures: HashMap::new() }
    }

    /// The fonts to choose from, without our own.
    pub fn names(&self) -> Arc<Vec<String>> {
        self.names.clone()
    }

    /// Whether a font is on this computer. Without it, our own takes its place.
    pub fn has(&self, font: &str) -> bool {
        has(&self.names, font)
    }

    pub fn letters(&mut self, n: &Note, unit: (f32, f32)) -> Letters {
        if n.kind == NoteKind::Text { self.set(n, unit.0).letters() } else { Letters::default() }
    }

    /// How much room it takes, seen from its middle. `unit` is as in `Scale`.
    pub fn extent(&mut self, n: &Note, unit: (f32, f32)) -> Extent {
        let (w, h) = (n.width * unit.0, n.height * unit.1);
        match n.kind {
            NoteKind::Text => {
                let set = self.set(n, unit.0);
                let (x, y) = text::padding(n);
                Extent::around(set.width + 2.0 * x, set.height + 2.0 * y)
            }
            NoteKind::Number => Extent::around(shapes::number_size(n), shapes::number_size(n)),
            NoteKind::Arrow | NoteKind::Line => shapes::line_extent(n, w, h),
            NoteKind::Box | NoteKind::Circle | NoteKind::Drawing => Extent::around(w, h).grow(n.line / 2.0),
            NoteKind::Picture => Extent::around(w, h),
        }
    }

    /// Draws it. With `letters`, only that many steps of a text are there. None
    /// if there is nothing to see.
    pub fn draw(&mut self, n: &Note, s: &Scale, letters: Option<usize>) -> Option<Drawn> {
        let e = self.extent(n, s.unit).grow(text::shadow(n));
        // One pixel more on every side, for soft edges.
        let side = |from: f32, to: f32, part: f32| ((from * s.pixels + part).floor() as i32 - 1, (to * s.pixels + part).ceil() as i32 + 1);
        let ((left, right), (top, bottom)) = (side(e.left, e.right, s.part.0), side(e.top, e.bottom, s.part.1));
        let (wide, high) = ((right - left) as f32, (bottom - top) as f32);
        let mut level = s.level;
        while wide.max(high) * level > MOST_SIDE || wide * high * level * level > MOST_PIXELS {
            level /= 2.0;
        }
        let mut p = Pixmap::new((wide * level).ceil() as u32, (high * level).ceil() as u32)?;
        let k = s.pixels * level;
        let to = Transform::from_row(k, 0.0, 0.0, k, (s.part.0 - left as f32) * level, (s.part.1 - top as f32) * level);
        let (w, h) = (n.width * s.unit.0, n.height * s.unit.1);
        match n.kind {
            NoteKind::Text => self.text(&mut p, n, s, to, letters),
            NoteKind::Number => self.number(&mut p, n, to),
            NoteKind::Arrow | NoteKind::Line => shapes::line(&mut p, n, w, h, to),
            NoteKind::Box | NoteKind::Circle => shapes::closed(&mut p, n, w, h, to),
            NoteKind::Drawing => shapes::free(&mut p, n, w, h, to),
            NoteKind::Picture => self.picture(&mut p, n, w, h, to)?,
        }
        Some(Drawn { left, top, width: p.width(), height: p.height(), level, rgba: p.take() })
    }
}

/// Whether a font is one of `Painter::names`. No name at all is our own font.
pub fn has(names: &[String], font: &str) -> bool {
    font.is_empty() || names.binary_search_by_key(&(font.to_lowercase(), font), |n| (n.to_lowercase(), n)).is_ok()
}

fn paint(c: Color, alpha: f32) -> Paint<'static> {
    let mut p = Paint { anti_alias: true, ..Paint::default() };
    p.set_color_rgba8(c[0], c[1], c[2], (alpha * 255.0).round() as u8);
    p
}

/// Whether white letters could be read on it.
fn is_dark(c: Color) -> bool {
    f32::from(c[0]) * 0.299 + f32::from(c[1]) * 0.587 + f32::from(c[2]) * 0.114 < 160.0
}

const WHITE: Color = [255; 3];
const DARK: Color = [28, 29, 37];
