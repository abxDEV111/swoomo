//! A recording with its settings: what the finished video shows at any
//! moment. The preview and the export both ask here, so they match.

use crate::picture::SectionVideo;
use anyhow::{Context, ensure};
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::sync::Arc;
use swoomo_cursors::{Drawing, FRAMES, Shape, Style, Themes, draw};
use swoomo_media::Frame;
use swoomo_motion::{Camera, Click, HOLD, LEAD, Manner, Place, Pointer, Smoothing, Stretch, Zoom, from_clicks, from_rests, place_at};
use swoomo_project::{ClickEffect, ClickSource, Color, Crop, Cuts, Edit, Effect, Event, Project, Rect, Section, State};
use swoomo_render::{Area, CursorAt, CursorImage, Ring, Scene, Shadow};

/// A section and where it starts in the video. Pauses are gone.
pub(crate) struct Span {
    pub section: Section,
    pub start: i64,
    pub length: i64,
}

/// What was recorded, read once.
pub struct Movie {
    pub(crate) project: Project,
    pub(crate) spans: Vec<Span>,
    pub(crate) events: Vec<Event>,
    crop: Option<Rect>,
    has_clicks: bool,
    /// The recorded pictures of the pointer, and the shapes they show.
    cursors: Vec<CursorImage>,
    shapes: Vec<Option<Shape>>,
    /// Stretches in which the pointer was visible: its section, its places in
    /// recording pixels, and the end.
    stretches: Vec<(usize, Vec<Place>, i64)>,
    /// From when each cursor image was used.
    images: Vec<(i64, usize)>,
    clicks: Vec<i64>,
}

impl Movie {
    pub fn open(project: &Project) -> anyhow::Result<Self> {
        let r = project.load()?;
        let unfinished = "this recording was not finished. Run `swoomo recover` first";
        ensure!(r.state != State::Recording, unfinished);
        let (mut spans, mut start) = (vec![], 0);
        for section in r.sections {
            let length = section.end_ns.context(unfinished)? - section.start_ns;
            // A day is far more than anyone records at once.
            ensure!((1..86_400_000_000_000).contains(&length), "a section has a wrong length");
            spans.push(Span { section, start, length });
            start += length;
        }
        ensure!(!spans.is_empty(), "this recording is empty");
        let mut events: Vec<Event> = project.events()?.collect();
        events.sort_by_key(|e| match *e {
            Event::Cursor { t, .. } | Event::CursorHidden { t } | Event::Click { t, .. } | Event::Clock { t, .. } => t,
            Event::CursorImage { .. } => i64::MIN,
        });
        let mut this = Self {
            project: project.clone(),
            spans,
            events,
            crop: r.source.crop,
            has_clicks: r.clicks != ClickSource::None,
            cursors: vec![],
            shapes: vec![],
            stretches: vec![],
            images: vec![],
            clicks: vec![],
        };
        for i in 0..this.spans.len() {
            this.source(i, None)?;
        }
        this.read_pointer();
        Ok(this)
    }

    /// Length in nanoseconds, before any cuts.
    pub fn length(&self) -> i64 {
        self.spans.last().map_or(0, |s| s.start + s.length)
    }

    /// The parts to keep.
    pub fn cuts(&self, edit: &Edit) -> Cuts {
        Cuts::new(&edit.clips, self.length())
    }

    fn read_pointer(&mut self) {
        let mut numbers = HashMap::new();
        let (mut cursors, mut ids) = (vec![], vec![]);
        for e in &self.events {
            if let Event::CursorImage { image, hot_x, hot_y, .. } = *e {
                // A missing picture hides the pointer and nothing else.
                if let Ok(c) = load(&self.project.cursor_image(image), (hot_x as f32, hot_y as f32)) {
                    numbers.insert(image, cursors.len());
                    cursors.push(c);
                    ids.push(image);
                }
            }
        }
        // Where the pointer is now: its place and its image.
        let mut now: Option<(f32, f32, u32)> = None;
        let mut events = self.events.iter().peekable();
        for (i, span) in self.spans.iter().enumerate() {
            let (from, end) = (span.section.start_ns, span.section.start_ns + span.length);
            let video = |t: i64| t - from + span.start;
            let mut places: Vec<Place> = vec![];
            let mut begun = false;
            loop {
                let next = events.peek().map(|e| match **e {
                    Event::Cursor { t, .. } | Event::CursorHidden { t } | Event::Click { t, .. } | Event::Clock { t, .. } => t,
                    Event::CursorImage { .. } => i64::MIN,
                });
                // The section starts with the pointer where it was before.
                if !begun && next.is_none_or(|t| t > from) {
                    begun = true;
                    if let Some((x, y, image)) = now {
                        places.push(Place { t: span.start, x, y });
                        self.images.extend(numbers.get(&image).map(|n| (span.start, *n)));
                    }
                }
                if next.is_none_or(|t| t >= end) {
                    break;
                }
                match (events.next(), begun) {
                    (Some(&Event::Cursor { t, x, y, image }), _) if x.is_finite() && y.is_finite() => {
                        let changed = now.is_none_or(|n| n.2 != image);
                        now = Some((x, y, image));
                        if begun {
                            places.push(Place { t: video(t), x, y });
                            if let Some(n) = numbers.get(&image).filter(|_| changed) {
                                self.images.push((video(t), *n));
                            }
                        }
                    }
                    (Some(&Event::CursorHidden { t }), _) => {
                        now = None;
                        if begun && !places.is_empty() {
                            self.stretches.push((i, std::mem::take(&mut places), video(t)));
                        }
                    }
                    // Buttons 4 and up are the wheel.
                    (Some(&Event::Click { t, button: 1..=3 }), true) => self.clicks.push(video(t)),
                    _ => {}
                }
            }
            if !places.is_empty() {
                self.stretches.push((i, places, span.start + span.length));
            }
        }
        self.shapes = match self.project.load_shapes() {
            Some(s) => ids.iter().map(|id| s.get(id).copied()).collect(),
            // An older or recovered recording.
            None => {
                let themes = Themes::load(&cursors.iter().map(|c| (c.width, c.height)).collect());
                cursors.iter().map(|c| themes.shape(c.width, c.height, &c.rgba)).collect()
            }
        };
        self.cursors = cursors;
    }

    /// The part of a section's picture that shows, in even sizes. Video needs
    /// those, and dropping a pixel keeps everything sharp.
    fn source(&self, span: usize, crop: Option<Crop>) -> anyhow::Result<Area> {
        let s = &self.spans[span].section;
        let part = match self.crop {
            Some(c) => overlap(c, (s.width, s.height)).context("the chosen area lies outside the picture")?,
            None => Rect { x: 0, y: 0, width: s.width, height: s.height },
        };
        let even = |v: u32| (v & !1).max(1) as f32;
        let Some(c) = crop else { return Ok(Area::new(part.x as f32, part.y as f32, even(part.width), even(part.height))) };
        // E8. Whole pixels, and never past the edge.
        let cut = |at: u32, size: u32, from: f32, by: f32| {
            let by = ((by * size as f32).round() as u32 & !1).clamp(size.min(16), size);
            (((from * size as f32).round() as u32).min(size - by) + at, by)
        };
        let ((x, width), (y, height)) = (cut(part.x, part.width, c.x, c.width), cut(part.y, part.height, c.y, c.height));
        Ok(Area::new(x as f32, y as f32, even(width), even(height)))
    }

    /// Size of the recording in the first section, which decides the shape.
    pub fn shape(&self, crop: Option<Crop>) -> (f32, f32) {
        self.source(0, crop).map_or((16.0, 9.0), |a| (a.width, a.height))
    }

    /// The video's size when its shorter side has `lines` pixels, or in the
    /// recording's own size.
    pub fn size(&self, edit: &Edit, lines: Option<u32>) -> (u32, u32) {
        // The most that H.264 allows at its highest level.
        const MOST: f32 = 4096.0 * 2304.0;
        let (w, h) = self.shape(edit.crop);
        let scale = lines.map_or(1.0, |l| l as f32 / w.min(h)).min((MOST / (w * h)).sqrt()).min(8192.0 / w.max(h));
        let even = |v: f32| ((v * scale / 2.0).round() as u32 * 2).clamp(16, 8192);
        (even(w), even(h))
    }

    /// When the mouse was clicked, in recording time.
    pub fn clicks(&self) -> &[i64] {
        &self.clicks
    }

    /// The recorded pointer pictures.
    pub fn pointers(&self) -> &[CursorImage] {
        &self.cursors
    }

    pub fn player(&self) -> Player<'_> {
        Player { movie: self, video: None }
    }
}

/// Reads the recording's pictures.
pub struct Player<'a> {
    movie: &'a Movie,
    video: Option<(usize, SectionVideo)>,
}

impl Player<'_> {
    /// The picture at a moment, and whether it is new since the last call.
    pub fn show(&mut self, t: i64) -> anyhow::Result<(&Frame, bool)> {
        self.approach(t, usize::MAX).map(|a| (a.0, a.1))
    }

    /// The same, but stops at an earlier picture after reading this many, so
    /// that a window can show something soon. Also returns whether it arrived.
    pub fn approach(&mut self, t: i64, most: usize) -> anyhow::Result<(&Frame, bool, bool)> {
        let span = self.movie.span(t);
        let s = &self.movie.spans[span];
        let mut video = match self.video.take() {
            Some((i, v)) if i == span => v,
            _ => SectionVideo::open(&self.movie.project, &s.section)?,
        };
        let (new, there) = video.approach(t - s.start, most)?;
        Ok((self.video.insert((span, video)).1.picture(), new, there))
    }
}

impl Movie {
    fn span(&self, t: i64) -> usize {
        self.spans.partition_point(|s| s.start <= t).max(1) - 1
    }
}

/// The movie with one choice of settings, worked out for every moment. The
/// numbers are for a canvas whose shorter side has 1080 pixels.
pub struct Look {
    cuts: Cuts,
    /// Size of the canvas.
    canvas: (f32, f32),
    background: [[f32; 3]; 2],
    corner: f32,
    inset: f32,
    inset_color: [f32; 3],
    shadow: f32,
    /// Start of each section in recording time, the part of its picture that
    /// shows, and where.
    cards: Vec<(i64, Area, Area)>,
    pointers: Pointers,
    pointer: Pointer,
    camera: Camera,
    /// In recording time.
    zooms: Vec<Zoom>,
    smooth: bool,
    /// Z7. How long the pointer's blur lasts.
    shutter: i64,
    click: ClickEffect,
    /// In video time, and only those inside the picture.
    clicks: Vec<Click>,
}

/// Z7. The strongest blur covers this much time, whatever the frame rate, so
/// that the preview and every export look the same.
const SHUTTER: f32 = 33_000_000.0;

const LINES: f32 = 1080.0;

impl Look {
    pub fn new(movie: &Movie, edit: &Edit) -> anyhow::Result<Self> {
        let cuts = movie.cuts(edit);
        let (w, h) = movie.shape(edit.crop);
        let grow = LINES / w.min(h);
        let canvas = (w * grow, h * grow);
        let frame = edit.frame.as_ref();
        // Narrow windows would lose too much to the usual padding.
        let padding = frame.map_or(0.0, |f| f.padding);
        let inner = Area::new(0.0, 0.0, canvas.0, canvas.1).shrink(padding);
        let mut cards = vec![];
        for (i, span) in movie.spans.iter().enumerate() {
            let source = movie.source(i, edit.crop)?;
            // Another size than the first section's is fitted and centred.
            let scale = (inner.width / source.width).min(inner.height / source.height);
            let (width, height) = (source.width * scale, source.height * scale);
            let card = Area::new((canvas.0 - width) / 2.0, (canvas.1 - height) / 2.0, width, height);
            cards.push((span.start, source, card));
        }
        let inset = frame.map_or(0.0, |f| f.inset);
        // The pointer on the canvas, still in recording time.
        let recorded: Vec<(Area, Vec<Place>, i64)> = movie
            .stretches
            .iter()
            .map(|(i, places, end)| {
                let (_, source, card) = &cards[*i];
                let picture = card.shrink(inset);
                let scale = (picture.width / source.width, picture.height / source.height);
                let to = |p: &Place| Place {
                    t: p.t,
                    x: (p.x - source.x) * scale.0 + picture.x,
                    y: (p.y - source.y) * scale.1 + picture.y,
                };
                (picture, places.iter().map(to).collect(), *end)
            })
            .collect();
        let clicks: Vec<Click> = movie
            .clicks
            .iter()
            .filter_map(|&t| {
                let (picture, places, _) = recorded.iter().rfind(|(_, p, end)| p[0].t <= t && t <= *end)?;
                let (x, y) = place_at(places, t)?;
                (outside(picture, x, y) == 0.0).then_some(Click { t, x, y })
            })
            .collect();
        let zooms = match (edit.auto_zoom, movie.has_clicks) {
            (false, _) => vec![],
            (true, true) => from_clicks(&clicks, movie.length(), canvas),
            (true, false) => {
                let inside = |r: &(Area, Vec<Place>, i64)| r.1.iter().copied().filter(|p| outside(&r.0, p.x, p.y) == 0.0).collect::<Vec<_>>();
                from_rests(&recorded.iter().flat_map(inside).collect::<Vec<_>>(), movie.length(), canvas)
            }
        };
        let length = cuts.length();
        let pointer_clicks: Vec<i64> = movie.clicks.iter().filter_map(|t| cuts.video(*t)).collect();
        let clicks: Vec<Click> = clicks.iter().filter_map(|c| Some(Click { t: cuts.video(c.t)?, ..*c })).collect();
        let manner = Manner { smoothing: edit.cursor, steady: edit.steady, hide: edit.hide_idle.map(|s| (f64::from(s) * 1e9) as i64) };
        let pointer = Pointer::new(&stretches(&recorded, &cuts), &pointer_clicks, manner, length);
        let camera = Camera::new(&in_video(&zooms, &cuts), &pointer, edit.style, canvas, length);
        let color = |c: Color| c.map(|v| f32::from(v) / 255.0);
        Ok(Self {
            canvas,
            pointers: Pointers::new(movie, edit, if edit.click_dip { pointer_clicks } else { vec![] }),
            cuts,
            background: frame.map_or([[0.0; 3]; 2], |f| [color(f.background.0), color(f.background.1)]),
            corner: frame.map_or(0.0, |f| f.corners),
            inset: frame.map_or(0.0, |f| f.inset),
            inset_color: frame.map_or([0.0; 3], |f| color(f.inset_color)),
            shadow: frame.map_or(0.0, |f| f.shadow),
            cards,
            pointer,
            camera,
            zooms,
            smooth: edit.cursor != Smoothing::None,
            shutter: (edit.cursor_blur * SHUTTER) as i64,
            click: edit.click,
            clicks,
        })
    }

    /// The pointer pictures that `scene` refers to, for a video of this size.
    pub fn cursors(&self, size: (u32, u32)) -> Arc<Vec<CursorImage>> {
        self.pointers.draw(self.raster(size))
    }

    /// Pixels for each unit of an illustration, enough for the closest zoom.
    fn raster(&self, size: (u32, u32)) -> f32 {
        let (_, source, card) = self.cards[0];
        let level = self.zooms.iter().map(|z| z.level).fold(1.0, f32::max);
        let unit = card.width / source.width * size.0 as f32 / self.canvas.0 * self.pointers.size * self.pointers.unit;
        (unit * level).clamp(0.5, 24.0)
    }

    /// All zooms, in recording time. `in_video` gives those that are left.
    pub fn zooms(&self) -> &[Zoom] {
        &self.zooms
    }

    pub fn cuts(&self) -> &Cuts {
        &self.cuts
    }

    /// Everything to draw at a moment of the video, for a video of this size.
    pub fn scene(&self, t: i64, size: (u32, u32)) -> Scene {
        let recorded = self.cuts.recording(t);
        let k = (size.0 as f32 / self.canvas.0, size.1 as f32 / self.canvas.1);
        let scale = k.0.min(k.1);
        let grow = |a: Area| Area::new(a.x * k.0, a.y * k.1, a.width * k.0, a.height * k.1);
        let (_, source, card) = self.cards[self.cards.partition_point(|c| c.0 <= recorded).max(1) - 1];
        let (card, inset) = (grow(card), self.inset * scale);
        let view = self.camera.at(t);
        let view = grow(Area::new(view.x, view.y, view.width, view.height));
        let picture = card.shrink(inset);
        let cursor = self.pointer.at(t).zip(self.pointers.at(recorded, t)).and_then(|((x, y), (image, drawn))| {
            // From recording pixels to video pixels.
            let real = picture.width / source.width * self.pointers.size;
            let scale = if drawn { real * self.pointers.unit / self.raster(size) * self.pointers.press(t) } else { real };
            let (mut x, mut y) = (x * k.0, y * k.1);
            // It leaves softly at the edge of the picture. Behind it are
            // things that were not recorded, or were cropped away.
            let alpha = self.pointer.opacity(t) * (1.0 - outside(&picture, x, y) / (EDGE * scale_of(k))).clamp(0.0, 1.0);
            if alpha == 0.0 {
                return None;
            }
            // Whole pixels keep a pointer in its own size sharp.
            if !self.smooth && !drawn && (scale - 1.0).abs() < 0.001 {
                (x, y) = (x.round(), y.round());
            }
            let way = if self.shutter > 0 { self.pointer.moved(t, self.shutter) } else { (0.0, 0.0) };
            // A pointer that was thrown across the screen is not a long bar.
            let short = (LONGEST / way.0.hypot(way.1).max(1.0)).min(1.0);
            Some(CursorAt { image, x, y, scale, alpha, trail: (way.0 * short * k.0, way.1 * short * k.1) })
        });
        Scene {
            background: self.background,
            card,
            corner: self.corner * scale,
            inset,
            inset_color: self.inset_color,
            shadow: Shadow { strength: self.shadow, blur: 40.0 * scale, down: 14.0 * scale },
            source,
            view,
            rings: self.rings(t, k),
            cursor,
        }
    }

    /// C8. The effects of the last clicks.
    fn rings(&self, t: i64, k: (f32, f32)) -> Vec<Ring> {
        if self.click.kind == Effect::None {
            return vec![];
        }
        let color = self.click.color.map(|v| f32::from(v) / 255.0);
        let size = RADIUS * self.click.size * scale_of(k);
        let mut out = vec![];
        let first = self.clicks.partition_point(|c| c.t < t - LONG);
        for c in self.clicks[first..].iter().take_while(|c| c.t <= t) {
            let mut add = |delay: i64, time: i64, ring: &dyn Fn(f32, f32) -> (f32, f32, f32)| {
                let v = (t - c.t - delay) as f32 / time as f32;
                if (0.0..1.0).contains(&v) {
                    // Fast at first, then slower.
                    let (radius, width, alpha) = ring(1.0 - (1.0 - v) * (1.0 - v) * (1.0 - v), 1.0 - v);
                    out.push(Ring { x: c.x * k.0, y: c.y * k.1, radius: radius * size, width: width * size, color, alpha });
                }
            };
            match self.click.kind {
                Effect::None => {}
                Effect::Circle => add(0, 450_000_000, &|grown, left| (0.6 + 0.4 * grown, 2.0 * (0.6 + 0.4 * grown), 0.55 * left)),
                Effect::Ripple => {
                    add(0, 600_000_000, &|grown, left| (0.2 + grown, 2.0 * (0.2 + grown), 0.16 * left));
                    add(0, 600_000_000, &|grown, left| (0.2 + grown, 0.05 + 0.13 * left, 0.95 * left));
                }
                Effect::Rings => {
                    for delay in [0, 170_000_000] {
                        add(delay, 600_000_000, &|grown, left| (0.15 + 1.2 * grown, 0.04 + 0.1 * left, 0.9 * left));
                    }
                }
            }
        }
        // The newest ones count when someone clicks very fast.
        out.split_off(out.len().saturating_sub(swoomo_render::MOST_RINGS))
    }
}

/// C8. Size of a click effect on the canvas, and the longest one.
const RADIUS: f32 = 38.0;
const LONG: i64 = 800_000_000;
/// The pointer is gone this far outside the picture.
const EDGE: f32 = 10.0;
/// The longest blur of the pointer, on the canvas.
const LONGEST: f32 = 160.0;

fn scale_of(k: (f32, f32)) -> f32 {
    k.0.min(k.1)
}

/// How far a point lies outside an area. 0.0 inside.
fn outside(a: &Area, x: f32, y: f32) -> f32 {
    (a.x - x).max(x - a.x - a.width).max(a.y - y).max(y - a.y - a.height).max(0.0)
}

/// The pointer's stretches in video time. A new one starts wherever something
/// is missing. A cut alone, or another speed, does not interrupt it.
fn stretches(recorded: &[(Area, Vec<Place>, i64)], cuts: &Cuts) -> Vec<Stretch> {
    let clips = cuts.clips();
    let mut out = vec![];
    let mut first = 0;
    while first < clips.len() {
        let last = (first + 1..clips.len()).find(|i| !cuts.missing(*i).is_empty()).unwrap_or(clips.len()) - 1;
        let (from, to) = (clips[first].start, clips[last].end);
        let speed = clips[first..=last].iter().map(|c| c.speed).fold(f32::MAX, f32::min);
        let part = |t: i64| first + clips[first..=last].partition_point(|c| c.start <= t).max(1) - 1;
        let video = |t: i64| cuts.video_in(part(t), t);
        for (_, places, end) in recorded {
            let (a, b) = (from.max(places[0].t), to.min(*end));
            let Some((x, y)) = place_at(places, a).filter(|_| a < b) else { continue };
            let inside = places[places.partition_point(|p| p.t <= a)..].iter().take_while(|p| p.t < b);
            let places = std::iter::once(Place { t: video(a), x, y }).chain(inside.map(|p| Place { t: video(p.t), ..*p })).collect();
            let end = if b == to { cuts.place(last).end } else { video(b) };
            out.push(Stretch { places, end, speed });
        }
        first = last + 1;
    }
    out
}

/// The zooms that are left after the cuts, in video time. Each stays with the
/// clicks it was made for, and has its usual time to get there and to stay.
pub fn in_video(zooms: &[Zoom], cuts: &Cuts) -> Vec<Zoom> {
    const APART: i64 = 1_000_000_000;
    let clips = cuts.clips();
    let mut out: Vec<Zoom> = vec![];
    // The last click of the zoom before.
    let mut before = 0;
    for z in zooms {
        // The part with the clicks.
        let first = (z.start + LEAD).min(z.end);
        let last = (z.end - HOLD).max(first);
        let kept = |c: &swoomo_project::Clip| (c.start.max(first), c.end.min(last));
        let inside: Vec<usize> = (0..clips.len()).filter(|i| { let (a, b) = kept(&clips[*i]); a <= b }).collect();
        let (Some(&i), Some(&j)) = (inside.first(), inside.last()) else { continue };
        let (a, b) = (cuts.video_in(i, kept(&clips[i]).0), cuts.video_in(j, kept(&clips[j]).1));
        let untouched = i == j && clips[i].speed == 1.0;
        let start = if untouched && clips[i].start <= z.start { cuts.video_in(i, z.start) } else { a - LEAD };
        let end = if untouched && z.end <= clips[i].end { cuts.video_in(i, z.end) } else { b + HOLD };
        let mut now = Zoom { start: start.max(0), end: end.min(cuts.length()), ..*z };
        if let Some(l) = out.last_mut()
            && now.start - l.end < APART
        {
            // Move over directly, but not before that click.
            now.start = now.start.max(before);
            l.end = now.start;
        }
        before = b;
        if now.end > now.start {
            out.push(now);
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Picture {
    Recorded(usize),
    /// Position in `Pointers::shapes`.
    Drawn(usize),
}

/// C6. Shapes that last less than this only flicker by, for example when the
/// pointer crosses the edge of a window.
const CALM: i64 = 100_000_000;
/// An illustrated pointer dips this much with each click, and takes this long
/// to go down and to come back.
const PRESS: (f32, i64, i64) = (0.18, 70_000_000, 190_000_000);
/// One picture of a turning pointer.
const TURN: i64 = 80_000_000;

/// C3. Which picture the pointer has at each moment.
struct Pointers {
    /// From when each look is used.
    looks: Vec<(i64, Picture)>,
    recorded: Vec<CursorImage>,
    /// The illustrated shapes, in the order of their pictures.
    shapes: Vec<Shape>,
    style: Style,
    size: f32,
    /// Recording pixels for each unit of an illustration.
    unit: f32,
    /// In video time.
    clicks: Vec<i64>,
}

impl Pointers {
    fn new(movie: &Movie, edit: &Edit, clicks: Vec<i64>) -> Self {
        let mut shapes: Vec<Shape> = vec![];
        let mut all: Vec<(i64, Picture)> = vec![];
        for &(t, n) in &movie.images {
            let picture = match movie.shapes[n].filter(|_| edit.cursor_style != Style::Recorded) {
                Some(s) => Picture::Drawn(shapes.iter().position(|k| *k == s).unwrap_or_else(|| {
                    shapes.push(s);
                    shapes.len() - 1
                })),
                // An app's own pointer, such as a brush.
                None => Picture::Recorded(n),
            };
            // The many pictures of a waiting pointer are one shape.
            if all.last().is_none_or(|l| l.1 != picture) {
                all.push((t, picture));
            }
        }
        let mut looks: Vec<(i64, Picture)> = vec![];
        for (i, look) in all.iter().enumerate() {
            let short = all.get(i + 1).is_some_and(|n| n.0 - look.0 < CALM) && matches!(look.1, Picture::Drawn(_));
            if (looks.is_empty() || !short) && looks.last().is_none_or(|l| l.1 != look.1) {
                looks.push(*look);
            }
        }
        // Pointers are 24 pixels large, or twice that on a sharp screen. Some
        // pictures are cut to their content, so the largest one counts.
        let known = movie.cursors.iter().zip(&movie.shapes).filter(|c| c.1.is_some());
        let largest = known.map(|(c, _)| c.width.max(c.height)).max().unwrap_or(24);
        let unit = (largest as f32 / 24.0).clamp(1.0, 4.0);
        let recorded = movie.cursors.clone();
        Self { looks, recorded, shapes, style: edit.cursor_style, size: edit.cursor_size, unit, clicks }
    }

    fn draw(&self, scale: f32) -> Arc<Vec<CursorImage>> {
        let mut out = self.recorded.clone();
        for shape in &self.shapes {
            for frame in 0..frames(*shape) {
                let empty = Drawing { width: 1, height: 1, hot: (0.0, 0.0), rgba: vec![0; 4] };
                let d = draw(*shape, self.style, scale, frame).unwrap_or(empty);
                out.push(CursorImage { width: d.width, height: d.height, hot: d.hot, rgba: d.rgba });
            }
        }
        Arc::new(out)
    }

    /// Position in the list from `draw`, and whether it is an illustration.
    /// `t` is the same moment in video time, for the turning ones.
    fn at(&self, recorded: i64, t: i64) -> Option<(usize, bool)> {
        let i = self.looks.partition_point(|l| l.0 <= recorded).checked_sub(1)?;
        Some(match self.looks[i].1 {
            Picture::Recorded(n) => (n, false),
            Picture::Drawn(n) => {
                let before: usize = self.shapes[..n].iter().map(|s| frames(*s)).sum();
                let frame = (t / TURN) as usize % frames(self.shapes[n]);
                (self.recorded.len() + before + frame, true)
            }
        })
    }

    /// The size of the pointer around a click, compared with its usual one.
    fn press(&self, t: i64) -> f32 {
        let (most, down, up) = PRESS;
        let next = self.clicks.partition_point(|c| *c <= t);
        let part = |c: Option<&i64>, time: i64| c.map_or(0.0, |c| 1.0 - ((t - c).abs() as f32 / time as f32).min(1.0));
        let v = part(self.clicks.get(next), down).max(part(next.checked_sub(1).map(|i| &self.clicks[i]), up));
        1.0 - most * v * v * (3.0 - 2.0 * v)
    }
}

fn frames(shape: Shape) -> usize {
    if matches!(shape, Shape::Wait | Shape::Progress) { FRAMES } else { 1 }
}

fn overlap(a: Rect, (width, height): (u32, u32)) -> Option<Rect> {
    let right = a.x.saturating_add(a.width).min(width);
    let bottom = a.y.saturating_add(a.height).min(height);
    (right > a.x && bottom > a.y).then(|| Rect { width: right - a.x, height: bottom - a.y, ..a })
}

fn load(path: &std::path::Path, hot: (f32, f32)) -> anyhow::Result<CursorImage> {
    let mut d = png::Decoder::new(BufReader::new(File::open(path)?));
    d.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = d.read_info()?;
    let (width, height) = (r.info().width, r.info().height);
    ensure!(width <= 1024 && height <= 1024, "this cursor is too large");
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let info = r.next_frame(&mut rgba)?;
    ensure!(info.color_type == png::ColorType::Rgba, "unexpected cursor format");
    Ok(CursorImage { width, height, hot, rgba })
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    const S: i64 = 1_000_000_000;
    const CANVAS: (f32, f32) = (1920.0, 1080.0);

    /// Clicks in groups, some alone and some close to the next group.
    fn clicks() -> Vec<Click> {
        [30, 35, 80, 81, 120, 180, 184, 190, 300, 330, 333, 420, 500].map(|t| Click { t: t * S / 10, x: (t * 37 % 1920) as f32, y: (t * 53 % 1080) as f32 }).to_vec()
    }

    #[test]
    fn e1_zooms_stay_on_their_clicks() {
        let (all, whole) = (clicks(), 60 * S);
        let zooms = from_clicks(&all, whole, CANVAS);
        assert!(zooms.len() > 5);
        assert_eq!(in_video(&zooms, &Cuts::new(&[], whole)), zooms, "nothing was cut");
        // A cut that removes nothing changes nothing either.
        let mut c = Cuts::new(&[], whole);
        for t in [9, 14, 28, 45] {
            c.cut(t * S);
        }
        assert_eq!(in_video(&zooms, &c), zooms);

        let mut seed = 3u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        for _ in 0..500 {
            let mut c = Cuts::new(&[], whole);
            for _ in 0..8 {
                let i = random(c.clips().len() as i64) as usize;
                match random(4) {
                    0 | 1 => drop(c.cut(random(c.length()))),
                    2 => drop(c.remove(i)),
                    _ => c.set_speed(i, [0.5, 1.0, 2.0, 4.0][random(4) as usize]),
                }
            }
            let left = in_video(&zooms, &c);
            assert!(left.windows(2).all(|w| w[0].end <= w[1].start && w[0].start < w[0].end), "in order");
            for click in &all {
                let Some(t) = c.video(click.t) else { continue };
                // The zoom made for this click is on. Where two meet, either.
                let on = |all: &[Zoom], t: i64| all.iter().filter(|z| z.start <= t && t <= z.end).map(|z| (z.x, z.y, z.level)).collect::<Vec<_>>();
                let (made, now) = (on(&zooms, click.t), on(&left, t));
                assert!(made.iter().any(|m| now.contains(m)), "{t}: {made:?} {now:?} {c:?}");
            }
        }
    }

    #[test]
    fn e2_the_pointer_is_not_interrupted_by_a_cut_or_a_speed() {
        let places: Vec<Place> = (0..600).map(|i| Place { t: i * S / 60, x: i as f32, y: 0.0 }).collect();
        let recorded = [(Area::new(0.0, 0.0, 1920.0, 1080.0), places, 10 * S)];
        let clip = |start: i64, end: i64, speed| Clip { start: start * S, end: end * S, speed };
        let s = stretches(&recorded, &Cuts::new(&[clip(0, 4, 1.0), clip(4, 6, 2.0), clip(8, 10, 1.0)], 10 * S));
        let short: Vec<(i64, i64, f32, f32)> = s.iter().map(|s| (s.places[0].t, s.end, s.places[0].x, s.speed)).collect();
        assert_eq!(short, [(0, 5 * S, 0.0, 1.0), (5 * S, 7 * S, 480.0, 1.0)]);
        // Its place at 5 s of the recording comes half a second after the cut.
        assert!(s[0].places.iter().any(|p| p.t == 4 * S + S / 2 && p.x == 300.0));
    }
}
