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
use swoomo_motion::{Camera, Click, Place, Pointer, Smoothing, Zoom, from_clicks, from_rests};
use swoomo_project::{ClickSource, Color, Edit, Event, Project, Rect, Section, State};
use swoomo_render::{Area, CursorAt, CursorImage, Scene, Shadow};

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
            this.source(i)?;
        }
        this.read_pointer();
        Ok(this)
    }

    /// Length in nanoseconds, before any trimming.
    pub fn length(&self) -> i64 {
        self.spans.last().map_or(0, |s| s.start + s.length)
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
    fn source(&self, span: usize) -> anyhow::Result<Area> {
        let s = &self.spans[span].section;
        let part = match self.crop {
            Some(c) => overlap(c, (s.width, s.height)).context("the chosen area lies outside the picture")?,
            None => Rect { x: 0, y: 0, width: s.width, height: s.height },
        };
        let even = |v: u32| (v & !1).max(1) as f32;
        Ok(Area::new(part.x as f32, part.y as f32, even(part.width), even(part.height)))
    }

    /// Size of the recording in the first section, which decides the shape.
    fn shape(&self) -> (f32, f32) {
        self.source(0).map_or((16.0, 9.0), |a| (a.width, a.height))
    }

    /// The video's size when its shorter side has `lines` pixels, or in the
    /// recording's own size.
    pub fn size(&self, lines: Option<u32>) -> (u32, u32) {
        // The most that H.264 allows at its highest level.
        const MOST: f32 = 4096.0 * 2304.0;
        let (w, h) = self.shape();
        let scale = lines.map_or(1.0, |l| l as f32 / w.min(h)).min((MOST / (w * h)).sqrt()).min(8192.0 / w.max(h));
        let even = |v: f32| ((v * scale / 2.0).round() as u32 * 2).clamp(16, 8192);
        (even(w), even(h))
    }

    /// When the mouse was clicked.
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
    /// Size of the canvas.
    canvas: (f32, f32),
    background: [[f32; 3]; 2],
    corner: f32,
    inset: f32,
    inset_color: [f32; 3],
    shadow: f32,
    /// Start of each section, the part of its picture that shows, and where.
    cards: Vec<(i64, Area, Area)>,
    pointers: Pointers,
    pointer: Pointer,
    camera: Camera,
    zooms: Vec<Zoom>,
    smooth: bool,
}

const LINES: f32 = 1080.0;

impl Look {
    pub fn new(movie: &Movie, edit: &Edit) -> anyhow::Result<Self> {
        let (w, h) = movie.shape();
        let grow = LINES / w.min(h);
        let canvas = (w * grow, h * grow);
        let frame = edit.frame.as_ref();
        // Narrow windows would lose too much to the usual padding.
        let padding = frame.map_or(0.0, |f| f.padding);
        let inner = Area::new(0.0, 0.0, canvas.0, canvas.1).shrink(padding);
        let mut cards = vec![];
        for (i, span) in movie.spans.iter().enumerate() {
            let source = movie.source(i)?;
            // Another size than the first section's is fitted and centred.
            let scale = (inner.width / source.width).min(inner.height / source.height);
            let (width, height) = (source.width * scale, source.height * scale);
            let card = Area::new((canvas.0 - width) / 2.0, (canvas.1 - height) / 2.0, width, height);
            cards.push((span.start, source, card));
        }
        let stretches: Vec<(Vec<Place>, i64)> = movie
            .stretches
            .iter()
            .map(|(i, places, end)| {
                let (_, source, card) = &cards[*i];
                let picture = card.shrink(frame.map_or(0.0, |f| f.inset));
                let scale = (picture.width / source.width, picture.height / source.height);
                let to = |p: &Place| Place {
                    t: p.t,
                    x: (p.x - source.x) * scale.0 + picture.x,
                    y: (p.y - source.y) * scale.1 + picture.y,
                };
                (places.iter().map(to).collect(), *end)
            })
            .collect();
        let length = movie.length();
        let zooms = match (edit.auto_zoom, movie.has_clicks) {
            (false, _) => vec![],
            (true, true) => {
                let exact = Pointer::new(&stretches, &[], Smoothing::None, length);
                let on_canvas = |c: &Click| (0.0..=canvas.0).contains(&c.x) && (0.0..=canvas.1).contains(&c.y);
                let clicks: Vec<Click> = movie.clicks.iter().filter_map(|&t| exact.at(t).map(|(x, y)| Click { t, x, y })).filter(on_canvas).collect();
                from_clicks(&clicks, length, canvas)
            }
            (true, false) => {
                let places: Vec<Place> = stretches.iter().flat_map(|s| s.0.iter().copied()).collect();
                from_rests(&places, length, canvas)
            }
        };
        let pointer = Pointer::new(&stretches, &movie.clicks, edit.cursor, length);
        let camera = Camera::new(&zooms, &pointer, edit.style, canvas, length);
        let color = |c: Color| c.map(|v| f32::from(v) / 255.0);
        Ok(Self {
            canvas,
            background: frame.map_or([[0.0; 3]; 2], |f| [color(f.background.0), color(f.background.1)]),
            corner: frame.map_or(0.0, |f| f.corners),
            inset: frame.map_or(0.0, |f| f.inset),
            inset_color: frame.map_or([0.0; 3], |f| color(f.inset_color)),
            shadow: frame.map_or(0.0, |f| f.shadow),
            cards,
            pointers: Pointers::new(movie, edit),
            pointer,
            camera,
            zooms,
            smooth: edit.cursor != Smoothing::None,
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

    pub fn zooms(&self) -> &[Zoom] {
        &self.zooms
    }

    /// Everything to draw at a moment, for a video of this size.
    pub fn scene(&self, t: i64, size: (u32, u32)) -> Scene {
        let k = (size.0 as f32 / self.canvas.0, size.1 as f32 / self.canvas.1);
        let scale = k.0.min(k.1);
        let grow = |a: Area| Area::new(a.x * k.0, a.y * k.1, a.width * k.0, a.height * k.1);
        let (_, source, card) = self.cards[self.cards.partition_point(|c| c.0 <= t).max(1) - 1];
        let (card, inset) = (grow(card), self.inset * scale);
        let view = self.camera.at(t);
        let view = grow(Area::new(view.x, view.y, view.width, view.height));
        let cursor = self.pointer.at(t).zip(self.pointers.at(t)).map(|((x, y), (image, drawn))| {
            // From recording pixels to video pixels.
            let real = card.shrink(inset).width / source.width * self.pointers.size;
            let scale = if drawn { real * self.pointers.unit / self.raster(size) * self.pointers.press(t) } else { real };
            let (mut x, mut y) = (x * k.0, y * k.1);
            // Whole pixels keep a pointer in its own size sharp.
            if !self.smooth && !drawn && (scale - 1.0).abs() < 0.001 {
                (x, y) = (x.round(), y.round());
            }
            CursorAt { image, x, y, scale }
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
            cursor,
        }
    }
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
    clicks: Vec<i64>,
}

impl Pointers {
    fn new(movie: &Movie, edit: &Edit) -> Self {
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
        Self { looks, recorded, shapes, style: edit.cursor_style, size: edit.cursor_size, unit, clicks: movie.clicks.clone() }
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
    fn at(&self, t: i64) -> Option<(usize, bool)> {
        let i = self.looks.partition_point(|l| l.0 <= t).checked_sub(1)?;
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
