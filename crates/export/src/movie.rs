//! A recording with its settings: what the finished video shows at any
//! moment. The preview and the export both ask here, so they match.

use crate::item::Items;
use crate::keys::{Keys, Press};
use crate::note::{Around, Notes, Shown};
use crate::picture::{SectionFilm, SectionVideo};
use crate::small::{Reader, Small};
use crate::stage::{Framing, Layout, SmallBox, Stage, cover, fit, mix_area};
use crate::title::Titles;
use crate::wall::{Behind, Walls, sized};
use anyhow::{Context, ensure};
use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::BufReader;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};
use swoomo_cursors::{Drawing, FRAMES, Shape, Style, Themes, draw};
use swoomo_media::{Foreign, Frame, FrameAt, Mask, MkvReader};
use swoomo_motion::{Camera, Click, HOLD, LEAD, Manner, Place, Pointer, Reach, Room, Smoothing, Stretch, View, Zoom, from_clicks, from_rests, place_at};
use swoomo_project::{ClickEffect, ClickSource, CursorSource, Color, Crop, Cuts, Edit, Effect, Event, Import, Project, Rect, Section, State, Track, ZoomPart};
use swoomo_render::{Area, CameraAt, CursorAt, CursorImage, FilmOf, Lens, Light, MOST_LENSES, Ring, Scene, Shadow};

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
    /// R5. The camera's pictures in each section.
    films: Vec<Vec<FrameAt>>,
    /// Width of the camera's picture divided by its height.
    aspect: Option<f32>,
    crop: Option<Rect>,
    /// R17.
    import: Option<Import>,
    has_clicks: bool,
    /// C1. It was recorded where the pointer is.
    knows_pointer: bool,
    /// The recorded pictures of the pointer, and the shapes they show.
    cursors: Vec<CursorImage>,
    shapes: Vec<Option<Shape>>,
    /// Stretches in which the pointer was visible: its section, its places in
    /// recording pixels, and the end.
    stretches: Vec<(usize, Vec<Place>, i64)>,
    /// From when each cursor image was used.
    images: Vec<(i64, usize)>,
    clicks: Vec<i64>,
    /// C10. Shortcuts were saved, even if nobody pressed one.
    has_keys: bool,
    presses: Vec<Press>,
    pub(crate) notes: Arc<Notes>,
    /// L1.
    walls: Arc<Walls>,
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
            Event::Cursor { t, .. } | Event::CursorHidden { t } | Event::Click { t, .. } | Event::Keys { t, .. } | Event::Clock { t, .. } => t,
            Event::CursorImage { .. } => i64::MIN,
        });
        let (mut films, mut aspect) = (vec![], None);
        for s in &spans {
            // A damaged camera file must not cost the rest of the recording.
            let film = s.section.camera.as_ref().and_then(|name| {
                let path = project.media(name).ok()?;
                let r = MkvReader::open(&path).ok().filter(|r| r.width > 0 && r.height > 0)?;
                Some((MkvReader::frames(&path).ok()?, r.width as f32 / r.height as f32))
            });
            let film = film.filter(|f| !f.0.is_empty());
            aspect = aspect.or(film.as_ref().map(|f| f.1.clamp(0.2, 5.0)));
            films.push(film.map_or(vec![], |f| f.0));
        }
        let mut this = Self {
            films,
            aspect,
            project: project.clone(),
            spans,
            events,
            crop: r.source.crop,
            import: r.import,
            has_clicks: r.clicks != ClickSource::None,
            knows_pointer: r.cursor == CursorSource::Separate,
            cursors: vec![],
            shapes: vec![],
            stretches: vec![],
            images: vec![],
            clicks: vec![],
            has_keys: r.keys,
            presses: vec![],
            notes: Arc::new(Notes::new(project.pictures())),
            walls: Arc::new(Walls::new(project.pictures())),
        };
        for i in 0..this.spans.len() {
            this.source(i, None)?;
        }
        this.read_pointer();
        Ok(this)
    }

    /// R17. Nobody recorded this: it is a video of another program. It has no
    /// pointer and no clicks.
    pub fn is_import(&self) -> bool {
        self.import.is_some()
    }

    /// A3. Where the user's own music lies.
    pub fn music(&self) -> std::path::PathBuf {
        self.project.music()
    }

    /// R17. How to read it then.
    pub(crate) fn outside(&self) -> anyhow::Result<Option<Foreign>> {
        self.import.as_ref().map(|i| crate::import::foreign(&self.project, &self.spans[0].section, i)).transpose()
    }

    /// The times of all pictures in a section, and which of them are whole.
    pub(crate) fn frames(&self, section: usize) -> anyhow::Result<Vec<FrameAt>> {
        let name = &self.spans[section].section.screen;
        let frames = match &self.import {
            Some(i) => crate::import::read_times(&self.project.media(&i.times)?)?,
            None => MkvReader::frames(&self.project.media(name)?)?,
        };
        ensure!(frames.first().is_some_and(|f| f.key), "{name} has no pictures");
        Ok(frames)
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
                    Event::Cursor { t, .. } | Event::CursorHidden { t } | Event::Click { t, .. } | Event::Keys { t, .. } | Event::Clock { t, .. } => t,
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
                    (Some(Event::Keys { t, keys }), true) if !keys.is_empty() => self.presses.push(Press { t: video(*t), keys: keys.clone() }),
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
    pub(crate) fn source(&self, span: usize, crop: Option<Crop>) -> anyhow::Result<Area> {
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

    /// L3. The video's shape, with the recording's shorter side.
    fn form(&self, edit: &Edit) -> (f32, f32) {
        let (w, h) = self.shape(edit.crop);
        let Some((a, b)) = edit.shape.map(|(a, b)| (a as f32, b as f32)) else { return (w, h) };
        let k = w.min(h) / a.min(b);
        (a * k, b * k)
    }

    /// L3. Whether the recording fills a video of another shape, so that not all
    /// of it shows.
    pub fn fills(&self, edit: &Edit) -> bool {
        let (own, form) = (self.shape(edit.crop), self.form(edit));
        let by = own.0 / own.1 / (form.0 / form.1);
        // Nobody would see less than this.
        edit.fill && !(0.99..1.01).contains(&by)
    }

    /// The video's size when its shorter side has `lines` pixels, or in the
    /// recording's own size.
    pub fn size(&self, edit: &Edit, lines: Option<u32>) -> (u32, u32) {
        // The most that H.264 allows at its highest level.
        const MOST: f32 = 4096.0 * 2304.0;
        let (w, h) = self.form(edit);
        let scale = lines.map_or(1.0, |l| l as f32 / w.min(h)).min((MOST / (w * h)).sqrt()).min(8192.0 / w.max(h));
        let even = |v: f32| ((v * scale / 2.0).round() as u32 * 2).clamp(16, 8192);
        (even(w), even(h))
    }

    /// Whether clicks could be recorded. Without them, zooms are guesses.
    pub fn has_clicks(&self) -> bool {
        self.has_clicks
    }

    /// When the mouse was clicked, in recording time.
    pub fn clicks(&self) -> &[i64] {
        &self.clicks
    }

    /// C10. Whether shortcuts were saved, even if nobody pressed one.
    pub fn has_keys(&self) -> bool {
        self.has_keys
    }

    /// C10. The pressed shortcuts, in recording time and in order.
    pub fn presses(&self) -> &[Press] {
        &self.presses
    }

    /// The recorded pointer pictures.
    pub fn pointers(&self) -> &[CursorImage] {
        &self.cursors
    }

    /// L6. The camera's small box, for letting the mouse move it. None without
    /// a camera. Its numbers are on the canvas, see `canvas`.
    pub fn small_box(&self, edit: &Edit, part: usize) -> Option<SmallBox> {
        self.aspect.map(|a| SmallBox::new(self.canvas(edit), a, &edit.camera.parts[part]))
    }

    pub fn has_camera(&self) -> bool {
        self.aspect.is_some()
    }

    pub fn has_sound(&self, track: Track) -> bool {
        self.spans.iter().any(|s| match track {
            Track::Microphone => s.section.microphone.is_some(),
            Track::System => s.section.system.is_some(),
        })
    }

    /// The stretches of the recording with camera pictures.
    pub fn filmed(&self, delay: i64) -> Vec<Range<i64>> {
        let part = |(s, f): (&Span, &Vec<FrameAt>)| {
            let (first, last) = (f.first()?.t + delay, f.last()?.t + delay);
            // It may start late or stop early by a moment.
            let a = if first < SLACK { 0 } else { first };
            let b = if last + SLACK > s.length { s.length } else { last };
            (a < b).then_some(s.start + a..s.start + b)
        };
        self.spans.iter().zip(&self.films).filter_map(part).collect()
    }

    /// Size of the canvas: the video's shape, with 1080 on the shorter side.
    pub fn canvas(&self, edit: &Edit) -> (f32, f32) {
        let (w, h) = self.form(edit);
        let grow = LINES / w.min(h);
        (w * grow, h * grow)
    }

    pub fn player(&self) -> Player<'_> {
        Player { movie: self, video: None, film: None, small: None, ahead: None, last: None, playing: false, wanted: 0, late: 0, no_card: false, unread: false, behind: None, masks: vec![], hidden: Frame::default() }
    }
}

/// A camera without pictures for this long is gone.
const SLACK: i64 = 1_000_000_000;

/// The pictures of one moment.
pub struct Shot<'a> {
    pub screen: &'a Frame,
    /// The part of `screen` that shows. For the original, it is that of the
    /// scene.
    pub source: Area,
    /// Whether `screen` is another one than before.
    pub new: bool,
    /// R5. The camera's picture, if it was asked for.
    pub film: FilmOf<'a>,
    /// Whether `screen` is already the right one, from the original.
    pub there: bool,
    /// E21. `screen` is the right one, but from the small copy.
    pub small: bool,
    /// E21. While it plays, nothing better comes for this moment.
    pub enough: bool,
}

/// E21. The small copy shows first, unless the original has to go on by only
/// this many pictures.
const BESIDE: usize = 2;
/// While it plays, the copy shows if the original has to read this many, for
/// example after a jump, until the original has caught up.
const FAR_BEHIND: usize = 6;
/// If the original needs longer for each picture that is shown, it cannot keep
/// up, as with a 4K recording. After this many times, the copy plays alone.
const LATE: Duration = Duration::from_millis(20);
const TIMES: u32 = 5;
/// R17. Where a film passes with more pictures a second than this, a screen skips
/// many of them, but FFmpeg would have to read them all. The copy plays alone there.
const MOST: f32 = 75.0;
/// R17. A film that has not caught up after this time never will. Trying it takes
/// the processor away from the copy.
const CATCH_UP: Duration = Duration::from_secs(1);

/// E21. The original, while a thread of its own reads on to a picture. Even one
/// picture can take 20 ms, and the next jump must not wait for that.
struct Ahead {
    span: usize,
    want: usize,
    stop: Arc<AtomicBool>,
    back: Receiver<(SectionVideo, anyhow::Result<()>)>,
}

impl Ahead {
    fn start(mut video: SectionVideo, span: usize, want: usize) -> anyhow::Result<Self> {
        let (give, back) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let read = move || {
            let mut result = Ok(false);
            while matches!(result, Ok(false)) && !stopped.load(Relaxed) {
                // One picture at a time.
                result = video.approach(want, Some(Instant::now()));
            }
            let _ = give.send((video, result.map(drop)));
        };
        std::thread::Builder::new().name("original".into()).spawn(read).context("cannot read the recording")?;
        Ok(Self { span, want, stop, back })
    }
}

impl Drop for Ahead {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

/// Reads the recording's pictures.
pub struct Player<'a> {
    movie: &'a Movie,
    video: Option<(usize, SectionVideo)>,
    film: Option<(usize, SectionFilm<'a>)>,
    /// E21. Never for exports.
    small: Option<Reader>,
    /// Has `video` while it is on its way to a picture.
    ahead: Option<Ahead>,
    /// What was shown last: from the copy or not, the section, and the number.
    last: Option<(bool, usize, usize)>,
    /// E21. Set while it plays.
    playing: bool,
    /// The picture that was wanted last, and how often it came late.
    wanted: usize,
    late: u32,
    /// R17. The processor has to draw the pictures as well.
    no_card: bool,
    /// R17. The film is not read here while it plays.
    unread: bool,
    /// R17. Since when the copy shows because the film is behind.
    behind: Option<Instant>,
    /// E9. The masks of what was shown last, and that picture with them.
    masks: Vec<Mask>,
    hidden: Frame,
}

impl Player<'_> {
    /// E21. From now on, `approach` first shows pictures of the copy. None: only
    /// those of the original.
    pub fn use_small(&mut self, small: impl Into<Option<Arc<Small>>>) {
        self.small = small.into().map(Reader::new);
    }

    /// E21. A picture must not take long now, even if it is less sharp.
    pub fn set_playing(&mut self, on: bool) {
        if self.playing != on {
            (self.playing, self.late, self.unread, self.behind) = (on, 0, false, None);
        }
    }

    /// R17. Without a graphics card, the processor draws the pictures. Reading a film
    /// would take it away from that, so the copy plays alone. The pictures are not
    /// drawn larger than the copy is then.
    pub fn set_card(&mut self, there: bool) {
        self.no_card = !there;
    }

    /// While it plays, the original is not even tried.
    fn copy_alone(&self) -> bool {
        self.late >= TIMES || self.unread
    }

    /// Whether the original would take too long, so that the copy shows.
    fn needs_copy(&mut self, video: &SectionVideo, want: usize, speed: f32) -> bool {
        let steps = video.steps(want);
        let on = want.wrapping_sub(std::mem::replace(&mut self.wanted, want));
        if self.playing {
            // A larger step is a cut or a jump.
            if self.late < TIMES && (1..30).contains(&on) {
                self.late = if video.each() * on as u32 > LATE { self.late + 1 } else { self.late.saturating_sub(1) };
            }
            self.unread = video.film_rate().is_some_and(|r| self.no_card || r * speed > MOST);
            let needs = steps > 0 && (self.copy_alone() || steps >= FAR_BEHIND || steps > 1 && video.each() * steps as u32 > LATE);
            if !needs || self.unread || video.film_rate().is_none() {
                self.behind = None;
            } else if self.behind.get_or_insert_with(Instant::now).elapsed() > CATCH_UP {
                self.late = TIMES;
            }
            return needs;
        }
        // From one picture to the next, nobody wants to see a less sharp one. After
        // a jump, nobody knows how long even a single picture will take.
        !video.shown().is_some_and(|s| s <= want && want - s <= BESIDE)
    }

    /// Takes the original back from its thread. Waits for it only if this is the
    /// picture it reads, or if the copy cannot show the picture instead.
    fn take_back(&mut self, span: usize, copy: Option<usize>, until: Option<Instant>) -> anyhow::Result<()> {
        let Some(a) = &self.ahead else { return Ok(()) };
        let limit = if copy == Some(a.want) && span == a.span {
            until
        } else {
            a.stop.store(true, Relaxed);
            let shown = copy.is_none_or(|i| self.last == Some((true, span, i)));
            if shown { None } else { Some(Instant::now()) }
        };
        let back = match limit {
            Some(l) => a.back.recv_timeout(l.saturating_duration_since(Instant::now())),
            None => a.back.recv().map_err(Into::into),
        };
        match back {
            Ok((video, result)) => {
                self.video = Some((a.span, video));
                self.ahead = None;
                result
            }
            Err(RecvTimeoutError::Timeout) => Ok(()),
            Err(RecvTimeoutError::Disconnected) => {
                self.ahead = None;
                Err(anyhow::anyhow!("reading the recording failed"))
            }
        }
    }

    /// The pictures for a scene of `look`, at a moment of its video.
    pub fn show(&mut self, look: &Look, t: i64, scene: &Scene) -> anyhow::Result<Shot<'_>> {
        self.approach(look, t, scene, None)
    }

    /// The same, but stops at an earlier picture soon after this moment, so that
    /// a window can show something. Calling it again goes on.
    pub fn approach(&mut self, look: &Look, t: i64, scene: &Scene, until: Option<Instant>) -> anyhow::Result<Shot<'_>> {
        let speed = look.cuts.clips()[look.cuts.at(t)].speed;
        let (t, stop) = (look.cuts.recording(t), look.cuts.stops(t));
        let span = self.movie.span(t);
        let s = &self.movie.spans[span];
        let stop = stop - s.start;
        let copy = self.small.as_ref().filter(|_| until.is_some() && !self.playing).and_then(|r| r.has(span, t - s.start, stop));
        self.take_back(span, copy, until)?;
        let open = || SectionVideo::open(self.movie, span, 0);
        let mut video = self.video.take_if(|v| v.0 == span).map(|v| v.1);
        // E21. After a jump, the copy first. The original follows with the next
        // call, if nobody wants another picture by then. Opening another
        // section's file takes a while, so that can wait as well.
        let quick = copy.filter(|i| video.is_none() && (self.ahead.is_some() || self.last != Some((true, span, *i))));
        let (want, use_copy) = match quick {
            Some(i) => (i, true),
            None => {
                let v = match video.take() {
                    Some(v) => v,
                    None => open()?,
                };
                let want = v.at(t - s.start, stop);
                let use_copy = until.is_some() && self.small.is_some() && self.needs_copy(&v, want, speed);
                video = Some(v);
                (want, use_copy)
            }
        };
        let alone = self.copy_alone();
        let playing = self.playing;
        let before = self.small.as_ref().is_some_and(|r| r.shown() == Some((span, want)));
        let copy = self.small.as_mut().filter(|_| use_copy);
        let read = || -> anyhow::Result<(bool, Option<usize>)> {
            if let Some(r) = copy
                && let Some((_, k)) = r.show(span, want)
            {
                let there = match &mut video {
                    Some(v) if before && playing && !alone => v.approach(want, until)?,
                    _ => false,
                };
                return Ok((there, (!there).then_some(k)));
            }
            if video.is_none() {
                video = Some(open()?);
            }
            Ok((video.as_mut().context("no picture")?.approach(want, until)?, None))
        };
        let (read, film) = match &scene.camera {
            None => (read(), None),
            Some(c) => {
                if self.film.as_ref().is_none_or(|f| f.0 != span) {
                    self.film = Some((span, SectionFilm::open(&self.movie.project, &s.section, &self.movie.films[span])));
                }
                let film = &mut self.film.as_mut().expect("opened above").1;
                // Side by side, because both take a while.
                std::thread::scope(|scope| {
                    let screen = scope.spawn(read);
                    let film = film.show(t - s.start - look.delay, stop.saturating_sub(look.delay), c.rows());
                    (screen.join().unwrap_or_else(|_| Err(anyhow::anyhow!("reading the recording failed"))), film)
                })
            }
        };
        let (there, small) = read?;
        if let Some(v) = video {
            if small.is_some() && before && !playing {
                self.ahead = Some(Ahead::start(v, span, want)?);
            } else {
                self.video = Some((span, v));
            }
        }
        let video = self.video.as_ref().map(|v| &v.1);
        let id = (small.is_some(), span, if small.is_some() { want } else { video.and_then(|v| v.shown()).context("no picture")? });
        let mut new = self.last.replace(id) != Some(id);
        let (screen, k) = match (small, &mut self.small) {
            (Some(k), Some(r)) => (r.show(span, want).context("no picture")?.0, k as f32),
            _ => (video.context("no picture")?.picture(), 1.0),
        };
        // E9. Nobody gets a picture without its masks. One that is only on the
        // way to this moment has those of its own moment as well.
        let own = video.filter(|v| small.is_none() && v.shown() != Some(want)).and_then(|v| v.time(v.shown()?));
        let mut masks = look.masks(t, span, k as u32);
        if let Some(own) = own {
            masks.extend(look.masks(own + s.start, span, k as u32));
        }
        new |= masks != self.masks;
        let screen = if masks.is_empty() {
            screen
        } else {
            if new {
                screen.copy_to(&mut self.hidden);
                masks.iter().try_for_each(|m| self.hidden.hide(m))?;
            }
            &self.hidden
        };
        self.masks = masks;
        let a = scene.source;
        let source = Area::new(a.x / k, a.y / k, a.width / k, a.height / k);
        Ok(Shot { screen, source, new, film, there, small: small.is_some(), enough: there || alone && small.is_some() })
    }
}

impl Movie {
    pub(crate) fn span(&self, t: i64) -> usize {
        self.spans.partition_point(|s| s.start <= t).max(1) - 1
    }
}

/// The movie with one choice of settings, worked out for every moment. The
/// numbers are for a canvas whose shorter side has 1080 pixels.
///
/// From outside, it is asked for moments of the video. Inside, all but the title
/// cards goes by running time, see `Cuts`. There, a moment is called `run`.
pub struct Look {
    cuts: Cuts,
    /// The same without the title cards.
    running: Cuts,
    /// Size of the canvas.
    canvas: (f32, f32),
    background: [[f32; 3]; 2],
    /// L1. The picture over it.
    wall: Option<(Behind, Arc<Walls>)>,
    corner: f32,
    inset: f32,
    inset_color: [f32; 3],
    shadow: f32,
    cards: Vec<Card>,
    /// L3. The recording fills its place, and its edges are cut.
    fills: bool,
    /// L5, L6. None when the camera never shows.
    stage: Option<Stage>,
    /// How much later than it was recorded the camera shows.
    delay: i64,
    pointers: Pointers,
    pointer: Pointer,
    camera: Camera,
    /// In recording time.
    zooms: Vec<Zoom>,
    smooth: bool,
    /// Z7. How long the pointer's blur lasts.
    shutter: i64,
    click: ClickEffect,
    /// In running time, and only those inside the picture.
    clicks: Vec<Click>,
    items: Items,
    notes: Shown,
    keys: Keys,
    titles: Titles,
}

/// E9, E10. For choosing places in the picture by hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Held {
    /// Where the whole recorded picture stands at this moment, also what was
    /// cropped away or lies outside a zoom. In parts of the video's size.
    pub whole: Area,
    /// How much larger it is than without a zoom.
    pub level: f32,
    /// Z5. How close the zoom alone is. A glass that goes along with the pointer
    /// does not get larger by it.
    pub close: f32,
    /// The pointer, in parts of the recorded picture.
    pub mouse: Option<(f32, f32)>,
}

/// Z7. The strongest blur covers this much time, whatever the frame rate, so
/// that the preview and every export look the same.
const SHUTTER: f32 = 33_000_000.0;

const LINES: f32 = 1080.0;

/// Where one section of the recording stands on the canvas.
#[derive(Debug, Clone, Copy)]
struct Card {
    /// Its start in recording time.
    start: i64,
    /// The whole recorded picture, and the part of it that shows.
    whole: Area,
    source: Area,
    /// Its place, with the inset.
    place: Area,
    /// Where all of `source` would be. L3: this can reach past the canvas, and
    /// then only what lies in `place` shows, and the rest moves behind it.
    all: Area,
}

impl Card {
    /// The whole recorded picture on the canvas, also what was cropped away.
    fn ground(&self) -> Area {
        spread(self.whole, self.source, self.all)
    }

    /// L3. How far it reaches past its place, across and down.
    fn past(&self, inset: f32) -> (f32, f32) {
        let p = self.place.shrink(inset);
        (self.all.width - p.width, self.all.height - p.height)
    }

    /// Everything there is to see on this canvas, and how much of it shows without
    /// a zoom. While the camera stands `beside` it, that is only the recording.
    fn reach(&self, inset: f32, canvas: (f32, f32), beside: Option<Area>) -> (Area, (f32, f32)) {
        match beside {
            Some(place) => {
                let to = place.shrink(inset);
                let k = (to.width / self.all.width).max(to.height / self.all.height);
                (self.all, (to.width / k, to.height / k))
            }
            None => {
                let past = self.past(inset);
                (Area::new(-past.0 / 2.0, -past.1 / 2.0, canvas.0 + past.0, canvas.1 + past.1), canvas)
            }
        }
    }

    /// L3. With only a part of the recording, the video is already close to it. A
    /// zoom then enlarges that by less. See `ZoomPart::enlarges`.
    fn closer(&self, inset: f32) -> f32 {
        let p = self.place.shrink(inset);
        ((p.width * p.height) / (self.all.width * self.all.height)).sqrt().min(1.0)
    }
}

/// Where the recording stands on the canvas, and what happened there. All of
/// it is in recording time, and does not depend on cuts.
struct Placed {
    canvas: (f32, f32),
    padding: f32,
    cards: Vec<Card>,
    inset: f32,
    /// The pointer: the picture it is in, its places, and the end.
    recorded: Vec<(Area, Vec<Place>, i64)>,
    /// Only those inside the picture.
    clicks: Vec<Click>,
}

impl Placed {
    /// The padding, the inset, and where each section stands.
    fn cards(movie: &Movie, edit: &Edit) -> anyhow::Result<(f32, f32, Vec<Card>)> {
        let (canvas, fills) = (movie.canvas(edit), movie.fills(edit));
        let frame = edit.frame.as_ref();
        // Narrow windows would lose too much to the usual padding.
        let padding = frame.map_or(0.0, |f| f.padding);
        let inner = Area::new(0.0, 0.0, canvas.0, canvas.1).shrink(padding);
        let inset = frame.map_or(0.0, |f| f.inset);
        let mut cards = vec![];
        for (i, span) in movie.spans.iter().enumerate() {
            let source = movie.source(i, edit.crop)?;
            let size = (source.width, source.height);
            // Another size than the first section's is fitted and centred.
            let place = if fills { inner } else { fit(size, inner) };
            let picture = place.shrink(inset);
            cards.push(Card { start: span.start, whole: movie.source(i, None)?, source, place, all: if fills { cover(size, picture) } else { picture } });
        }
        Ok((padding, inset, cards))
    }

    fn new(movie: &Movie, edit: &Edit) -> anyhow::Result<Self> {
        let (canvas, (padding, inset, cards)) = (movie.canvas(edit), Self::cards(movie, edit)?);
        // The pointer on the canvas, still in recording time.
        let recorded: Vec<(Area, Vec<Place>, i64)> = movie
            .stretches
            .iter()
            .map(|(i, places, end)| {
                let Card { source, all: picture, .. } = cards[*i];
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
        Ok(Self { canvas, padding, cards, inset, recorded, clicks })
    }

    fn card(&self, t: i64) -> &Card {
        &self.cards[self.cards.partition_point(|c| c.start <= t).max(1) - 1]
    }

    /// Z1. The automatic zooms.
    fn automatic(&self, movie: &Movie) -> Vec<Zoom> {
        if movie.has_clicks {
            return from_clicks(&self.clicks, movie.length(), self.canvas);
        }
        let inside = |r: &(Area, Vec<Place>, i64)| r.1.iter().copied().filter(|p| outside(&r.0, p.x, p.y) == 0.0).collect::<Vec<_>>();
        from_rests(&self.recorded.iter().flat_map(inside).collect::<Vec<_>>(), movie.length(), self.canvas)
    }

    /// Z3. The zooms on the canvas, and as they are saved. Also those that are
    /// switched off.
    fn zooms(&self, movie: &Movie, edit: &Edit) -> anyhow::Result<(Vec<Zoom>, Vec<ZoomPart>)> {
        // The moment that decides which picture a zoom belongs to.
        let when = |start: i64, end: i64| (start + LEAD).min(start + (end - start) / 2);
        // L3. In every shape, the same zooms at the same moments.
        let same = match (&edit.zooms, edit.shape) {
            (Some(z), _) => Some(z.clone()),
            (None, Some(_)) => {
                let own = Edit { shape: None, ..edit.clone() };
                Some(Self::new(movie, &own)?.zooms(movie, &own)?.1)
            }
            (None, None) => None,
        };
        if let Some(parts) = same {
            let zoom = |z: &ZoomPart| {
                let c = self.card(when(z.start, z.end));
                let a = c.ground();
                let level = ZoomPart::enlarges(z.level, c.closer(self.inset));
                Zoom { start: z.start, end: z.end, level, x: a.x + z.x * a.width, y: a.y + z.y * a.height, stay: z.stay, at_once: z.at_once, exact: z.exact }
            };
            return Ok((parts.iter().map(zoom).collect(), parts));
        }
        let zooms = self.automatic(movie);
        let part = |z: &Zoom| {
            let a = self.card(when(z.start, z.end)).ground();
            ZoomPart { start: z.start, end: z.end, level: z.level, x: (z.x - a.x) / a.width, y: (z.y - a.y) / a.height, stay: false, at_once: false, exact: false, auto: true }
        };
        let parts = zooms.iter().map(part).collect();
        Ok((zooms, parts))
    }
}

/// `part` of a picture shows at `to`. This is where all of it would be.
fn spread(whole: Area, part: Area, to: Area) -> Area {
    let k = (to.width / part.width, to.height / part.height);
    Area::new(to.x + (whole.x - part.x) * k.0, to.y + (whole.y - part.y) * k.1, whole.width * k.0, whole.height * k.1)
}

impl Movie {
    /// Z3. All zooms with these settings, in recording time, also those that are
    /// switched off. The automatic ones, as long as none was changed by hand.
    pub fn zooms(&self, edit: &Edit) -> Vec<ZoomPart> {
        match &edit.zooms {
            Some(z) => z.clone(),
            None => Placed::new(self, edit).and_then(|p| p.zooms(self, edit)).map_or(vec![], |z| z.1),
        }
    }

    /// L3. For `ZoomPart::enlarges`: 1.0 while all of the recording shows.
    pub fn closer(&self, edit: &Edit) -> f32 {
        if self.fills(edit) { Placed::cards(self, edit).map_or(1.0, |(_, inset, cards)| cards[0].closer(inset)) } else { 1.0 }
    }

    /// C1. Whether it was recorded where the pointer is. Otherwise it is a part of the
    /// picture: in videos of other programs, and from desktops that cannot say it.
    pub fn knows_pointer(&self) -> bool {
        self.knows_pointer
    }

    /// Z5. It is known where the pointer was, at some moment at least.
    pub fn has_pointer(&self) -> bool {
        !self.stretches.is_empty()
    }

    /// Where the pointer was, in parts of the recorded picture.
    pub fn pointer_at(&self, t: i64) -> Option<(f32, f32)> {
        let (i, places, _) = self.stretches.iter().rfind(|(_, p, end)| p[0].t <= t && t <= *end)?;
        let ((x, y), a) = (place_at(places, t)?, self.source(*i, None).ok()?);
        Some((((x - a.x) / a.width).clamp(0.0, 1.0), ((y - a.y) / a.height).clamp(0.0, 1.0)))
    }
}

/// Z2. Where the picture stands while nothing is zoomed, for choosing by hand
/// what a zoom shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    /// The whole recorded picture, also what was cropped away. In parts of the
    /// video's size.
    whole: Area,
    reach: Within,
}

/// What a zoom can show, in parts of the whole recorded picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Within {
    /// Everything that it can look at: also the background, or only the recording
    /// when the camera stands beside it.
    room: Area,
    /// Width and height of what shows without a zoom.
    view: (f32, f32),
    /// See `ZoomPart::enlarges`.
    closer: f32,
}

impl Ground {
    /// L3. For a video of another shape, while all of the recording shows.
    pub fn through(self, reach: Within) -> Self {
        Self { reach, ..self }
    }

    /// What a zoom shows that looks at `spot`, in parts of the recorded picture.
    pub fn window(&self, level: f32, spot: (f32, f32)) -> Area {
        let (r, w) = (&self.reach, &self.whole);
        let by = ZoomPart::enlarges(level, r.closer).max(1.0);
        let axis = |spot: f32, from: f32, all: f32, size: f32| (spot - size / 2.0).clamp(from, from + (all - size).max(0.0));
        let (width, height) = (r.view.0 / by, r.view.1 / by);
        Area::new(w.x + axis(spot.0, r.room.x, r.room.width, width) * w.width, w.y + axis(spot.1, r.room.y, r.room.height, height) * w.height, width * w.width, height * w.height)
    }

    /// The other way round: the spot for a window with its middle here.
    pub fn spot(&self, x: f32, y: f32) -> (f32, f32) {
        let a = self.whole;
        (((x - a.x) / a.width).clamp(0.0, 1.0), ((y - a.y) / a.height).clamp(0.0, 1.0))
    }

    /// What a window as wide as this zooms to.
    pub fn level(&self, width: f32) -> f32 {
        ZoomPart::level_for(self.reach.view.0 * self.whole.width / width.max(0.001), self.reach.closer)
    }
}

impl Look {
    pub fn new(movie: &Movie, edit: &Edit) -> anyhow::Result<Self> {
        let all = movie.cuts(edit);
        let cuts = all.running();
        let frame = edit.frame.as_ref();
        let placed = Placed::new(movie, edit)?;
        let (zooms, parts) = placed.zooms(movie, edit)?;
        let (zooms, parts): (Vec<_>, Vec<_>) = zooms.into_iter().zip(parts).filter(|z| edit.shows(&z.1)).unzip();
        let Placed { canvas, padding, cards, inset, recorded, clicks } = placed;
        let fills = movie.fills(edit);
        let length = cuts.length();
        let pointer_clicks: Vec<i64> = movie.clicks.iter().filter_map(|t| cuts.video(*t)).collect();
        let clicks: Vec<Click> = clicks.iter().filter_map(|c| Some(Click { t: cuts.video(c.t)?, ..*c })).collect();
        let manner = Manner { smoothing: edit.cursor, steady: edit.steady, hide: edit.hide_idle.map(|s| (f64::from(s) * 1e9) as i64) };
        let pointer = Pointer::new(&stretches(&recorded, &cuts), &pointer_clicks, manner, length);
        let left: Vec<Zoom> = zooms_left(&parts, &cuts).into_iter().map(|(i, r)| Zoom { start: r.start, end: r.end, ..zooms[i] }).collect();
        let delay = i64::from(edit.camera.delay) * 1_000_000;
        let (corner, shadow) = frame.map_or((0.0, 0.0), |f| (f.corners, f.shadow));
        let framing = Framing { canvas, padding, corner, shadow: shadow_of(shadow, 1.0), fill: fills };
        let stage = movie.aspect.filter(|_| !edit.rows.camera.hidden).map(|a| Stage::new(framing, &edit.camera, a, &movie.filmed(delay), &cuts)).filter(Stage::is_used);
        let room = if fills { room(&cards, inset, canvas, stage.as_ref(), &cuts) } else { Room::plain(canvas) };
        let camera = Camera::new(&left, &pointer, edit.style, room, length);
        let color = |c: Color| c.map(|v| f32::from(v) / 255.0);
        Ok(Self {
            canvas,
            items: Items::new(edit, &cuts),
            notes: Shown::new(edit, &cuts, movie.notes.clone()),
            keys: Keys::new(&movie.presses, edit, &cuts, movie.notes.clone()),
            pointers: Pointers::new(movie, edit, if edit.click_dip { pointer_clicks } else { vec![] }),
            titles: Titles::new(&all),
            cuts: all,
            running: cuts,
            wall: frame.and_then(|f| Some((Behind { wall: f.wall.clone()?, blur: f.blur, colors: f.background }, movie.walls.clone()))),
            background: frame.map_or([[0.0; 3]; 2], |f| [color(f.background.0), color(f.background.1)]),
            corner,
            inset,
            inset_color: frame.map_or([0.0; 3], |f| color(f.inset_color)),
            shadow,
            stage,
            delay,
            cards,
            fills,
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

    /// Whether `cursors` gives the same pictures for both. Drawing them takes a
    /// moment, and most settings do not change them.
    pub fn same_cursors(&self, other: &Self, size: (u32, u32)) -> bool {
        let of = |l: &Self| (l.raster(size), l.pointers.style);
        of(self) == of(other) && self.pointers.shapes == other.pointers.shapes
    }

    /// Pixels for each unit of an illustration, enough for the closest zoom.
    fn raster(&self, size: (u32, u32)) -> f32 {
        let Card { source, all, .. } = self.cards[0];
        let level = self.zooms.iter().map(|z| z.level).fold(1.0, f32::max);
        let unit = all.width / source.width * size.0 as f32 / self.canvas.0 * self.pointers.size * self.pointers.unit;
        (unit * level).clamp(0.5, 24.0)
    }

    /// None while a title card shows. Then nothing in the picture can be chosen.
    fn run(&self, t: i64) -> Option<i64> {
        self.cuts.card_at(t).is_none().then(|| self.cuts.run(t))
    }

    /// L6. Where the small box is at a moment, in parts of the video's size.
    /// None while something else shows.
    pub fn small_box(&self, t: i64) -> Option<Area> {
        let run = self.run(t)?;
        let (stage, size) = (self.stage.as_ref()?, (self.canvas.0 as u32, self.canvas.1 as u32));
        let a = self.draw(run, size, |_| ()).0.camera.filter(|_| stage.is_small(run))?.area;
        let (w, h) = (size.0 as f32, size.1 as f32);
        Some(Area::new(a.x / w, a.y / h, a.width / w, a.height / h))
    }

    /// Z2. For choosing by hand what a zoom shows. Only right in a look without
    /// zooms that shows all of the recording. None while the camera covers it.
    pub fn ground(&self, t: i64) -> Option<Ground> {
        let run = self.run(t)?;
        let (c, reach) = (self.card(run).1, self.reach(t)?);
        let picture = self.stage.as_ref().map_or(c.place, |s| s.at(run, c.place, 1.0).screen).shrink(self.inset);
        let on = spread(c.whole, c.source, picture);
        let whole = Area::new(on.x / self.canvas.0, on.y / self.canvas.1, on.width / self.canvas.0, on.height / self.canvas.1);
        Some(Ground { whole, reach })
    }

    /// Z2, L3. What a zoom could show at a moment. None while the camera covers
    /// the recording.
    pub fn reach(&self, t: i64) -> Option<Within> {
        let run = self.run(t)?;
        let c = self.card(run).1;
        let layout = self.stage.as_ref().map(|s| s.at(run, c.place, 1.0));
        if layout.is_some_and(|l| l.pointer < 0.5) {
            return None;
        }
        let (room, view) = c.reach(self.inset, self.canvas, layout.filter(|l| l.inside > 0.5).map(|l| l.screen));
        let a = c.ground();
        let room = Area::new((room.x - a.x) / a.width, (room.y - a.y) / a.height, room.width / a.width, room.height / a.height);
        Some(Within { room, view: (view.0 / a.width, view.1 / a.height), closer: c.closer(self.inset) })
    }

    /// None while the camera covers the recording.
    pub fn held(&self, t: i64) -> Option<Held> {
        let run = self.run(t)?;
        let size = (self.canvas.0.round() as u32, self.canvas.1.round() as u32);
        let s = self.draw(run, size, |_| ()).0;
        let c = self.card(run).1;
        if self.stage.as_ref().is_some_and(|l| l.at(run, c.place, 1.0).pointer < 0.5) {
            return None;
        }
        let on = spread(c.whole, s.source, s.card.shrink(s.inset));
        let whole = Area::new((on.x - s.view.x) / s.view.width, (on.y - s.view.y) / s.view.height, on.width / s.view.width, on.height / s.view.height);
        let usual = c.ground();
        let mouse = self.pointer.near(run).map(|(x, y)| ((x - usual.x) / usual.width, (y - usual.y) / usual.height));
        Some(Held { whole, level: whole.width * size.0 as f32 / usual.width, close: self.camera.eye(run).1, mouse })
    }

    /// The section at a moment, and where it stands.
    fn card(&self, run: i64) -> (usize, &Card) {
        let i = self.cards.partition_point(|c| c.start <= self.running.recording(run)).max(1) - 1;
        (i, &self.cards[i])
    }

    /// E9. The masks at a moment of the recording, in a picture of a section that
    /// is `k` times smaller than the original.
    fn masks(&self, t: i64, span: usize, k: u32) -> Vec<Mask> {
        // The edges of the small copy are less exact by one of its pixels.
        let small = |r: Range<u32>| if k == 1 { r } else { (r.start / k).saturating_sub(1)..r.end.div_ceil(k) + 1 };
        self.items.masks(t, self.cards[span].whole).into_iter().map(|m| Mask { x: small(m.x), y: small(m.y), how: m.how }).collect()
    }

    /// Z2. The spot in the middle of what shows, in parts of the recorded
    /// picture, and how close the zoom is.
    pub fn looks_at(&self, t: i64) -> ((f32, f32), f32) {
        let run = self.cuts.run_under(t);
        let (((x, y), level), a) = (self.camera.eye(run), self.card(run).1.ground());
        let part = |v: f32| v.clamp(0.0, 1.0);
        ((part((x - a.x) / a.width), part((y - a.y) / a.height)), level)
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
        let run = self.cuts.run_under(t);
        let (scene, mut notes) = self.draw(run, size, |a| self.notes.scene(run, a));
        if let Some(i) = self.cuts.card_at(t) {
            notes.extend(self.titles.at(&self.cuts, i, t, &self.notes, &Around::flat(self.canvas, size)));
        } else {
            let scale = (size.0 as f32 / self.canvas.0).min(size.1 as f32 / self.canvas.1);
            notes.extend(self.keys.at(run, self.canvas, size, scale));
        }
        Scene { notes, wall: self.wall.as_ref().and_then(|(w, all)| all.get(w, sized(self.canvas, size))), ..scene }
    }

    /// E18, E19. Where the texts and shapes stand that are there now: their
    /// numbers in the settings, and a box in parts of the video's size.
    pub fn notes(&self, t: i64) -> Vec<(usize, Area)> {
        let Some(run) = self.run(t) else { return vec![] };
        let size = (self.canvas.0.round() as u32, self.canvas.1.round() as u32);
        self.draw(run, size, |a| self.notes.places(run, a)).1
    }

    /// E20. The same for the words of the title card that shows now.
    pub fn title(&self, t: i64) -> Option<(usize, Area)> {
        let i = self.cuts.card_at(t)?;
        let size = (self.canvas.0.round() as u32, self.canvas.1.round() as u32);
        Some((i, self.notes.place(&self.cuts.clips()[i].title.as_ref()?.text, &Around::flat(self.canvas, size))))
    }

    /// The scene without texts and shapes, and what `notes` makes for it.
    fn draw<T>(&self, run: i64, size: (u32, u32), notes: impl FnOnce(&Around) -> T) -> (Scene, T) {
        let recorded = self.running.recording(run);
        let k = (size.0 as f32 / self.canvas.0, size.1 as f32 / self.canvas.1);
        let scale = k.0.min(k.1);
        let grow = |a: Area| Area::new(a.x * k.0, a.y * k.1, a.width * k.0, a.height * k.1);
        let c = self.card(run).1;
        let (source, usual, whole) = (c.source, c.all, c.ground());
        let (middle, level) = self.camera.eye(run);
        // L3. Where the recording reaches past its place, it moves behind it, and
        // the place and the background stay.
        let past = c.past(self.inset);
        let axis = |v: f32, size: f32, past: f32| {
            let (pan, shown) = ((v - size / 2.0).clamp(-past / 2.0, past / 2.0), size / level);
            ((v - pan - shown / 2.0).clamp(0.0, size - shown), shown)
        };
        let ((x, width), (y, height)) = (axis(middle.0, self.canvas.0, past.0), axis(middle.1, self.canvas.1, past.1));
        let (mut view, all) = (Area::new(x, y, width, height), Area::new(0.0, 0.0, self.canvas.0, self.canvas.1));
        let layout = self.stage.as_ref().map(|s| s.at(run, c.place, level));
        let (mut place, mut part, mut shade) = (c.place, WHOLE, 1.0);
        if self.fills || layout.is_some_and(|l| l.screen != c.place || l.inside > 0.0) {
            let inside;
            (place, inside, shade) = layout.map_or((place, 0.0, shade), |l| (l.screen, l.inside, l.shade));
            // What fills the place when it is so much larger there.
            let to = place.shrink(self.inset);
            let k = (to.width / usual.width).max(to.height / usual.height);
            let through = |level: f32| {
                let axis = |v: f32, from: f32, size: f32, to: f32| {
                    let part = to / (k * level * size);
                    if part > 0.99999 { (0.0, 1.0) } else { (((v - from) / size - part / 2.0).clamp(0.0, 1.0 - part), part) }
                };
                let ((x, width), (y, height)) = (axis(middle.0, usual.x, usual.width, to.width), axis(middle.1, usual.y, usual.height, to.height));
                Area::new(x, y, width, height)
            };
            // Beside the camera, the zoom stays inside of the place.
            part = mix_area(through(1.0), through(level), inside);
            view = mix_area(view, all, inside);
        }
        let moved = Moved { from: usual, part, to: place.shrink(self.inset) };
        let (dim, lights) = self.items.lights(run, whole, self.pointer.near(run));
        let lights = lights.into_iter().map(|l| {
            let ((x, y), by) = (moved.point(l.area.x, l.area.y), moved.scale());
            let line = (l.edge.0 * scale * by, l.edge.1);
            Light { area: grow(Area::new(x, y, l.area.width * by, l.area.height * by)), corner: l.corner * scale * by, soft: l.soft * scale * by, edge: line, ..l }
        }).collect();
        let source = Area::new(source.x + part.x * source.width, source.y + part.y * source.height, part.width * source.width, part.height * source.height);
        let (card, inset, view) = (grow(place), self.inset * scale, grow(view));
        let picture = card.shrink(inset);
        let seen = layout.map_or(1.0, |l| l.pointer);
        // Z5. One at the pointer has the same size in every zoom, because the
        // picture is already larger there. One at a spot grows with it, and so it
        // always shows the same.
        let lenses = self.items.glasses(run, whole, self.pointer.near(run)).into_iter().map(|g| {
            let (x, y) = moved.point(g.x, g.y);
            let (x, y, by) = (x * k.0, y * k.1, scale * moved.scale() / if g.follows { level } else { 1.0 });
            // Its middle may have been cropped away, as with the pointer.
            let alpha = g.alpha * seen * (1.0 - outside(&picture, x, y) / (EDGE * scale)).clamp(0.0, 1.0);
            let radius = (g.size * self.canvas.0.min(self.canvas.1) * by / 2.0).max(1.0);
            Lens { x, y, radius, level: g.level, line: g.line * by, rim: if g.line > 0.0 { RIM * by } else { 0.0 }, shadow: glass_shadow(g.shadow, by), alpha }
        }).filter(|l| l.alpha > 0.0).collect::<Vec<_>>();
        let lenses = lenses[lenses.len().saturating_sub(MOST_LENSES)..].to_vec();
        let cursor = self.pointer.at(run).zip(self.pointers.at(recorded, run)).and_then(|((x, y), (image, drawn))| {
            // From recording pixels to video pixels.
            let real = picture.width / source.width * self.pointers.size;
            let scale = if drawn { real * self.pointers.unit / self.raster(size) * self.pointers.press(run) } else { real };
            let (x, y) = moved.point(x, y);
            let (mut x, mut y) = (x * k.0, y * k.1);
            // It leaves softly at the edge of the picture. Behind it are
            // things that were not recorded, or were cropped away.
            let alpha = seen * self.pointer.opacity(run) * (1.0 - outside(&picture, x, y) / (EDGE * scale_of(k))).clamp(0.0, 1.0);
            if alpha == 0.0 {
                return None;
            }
            // Whole pixels keep a pointer in its own size sharp.
            if !self.smooth && !drawn && (scale - 1.0).abs() < 0.001 {
                (x, y) = (x.round(), y.round());
            }
            let way = if self.shutter > 0 { self.pointer.moved(run, self.shutter) } else { (0.0, 0.0) };
            // A pointer that was thrown across the screen is not a long bar.
            let short = (LONGEST / way.0.hypot(way.1).max(1.0)).min(1.0);
            Some(CursorAt { image, x, y, scale, alpha, trail: (way.0 * short * k.0 * moved.scale(), way.1 * short * k.1 * moved.scale()) })
        });
        let zoom = size.0 as f32 / view.width;
        let clip = Area::new((picture.x - view.x) * zoom, (picture.y - view.y) * zoom, picture.width * zoom, picture.height * zoom);
        let notes = notes(&Around {
            canvas: self.canvas,
            whole,
            k,
            scale,
            moved: &|x, y| moved.point(x, y),
            by: moved.scale(),
            view,
            size,
            seen,
            clip: moved.is_cut().then_some((clip, (self.corner - self.inset).max(0.0) * scale * zoom)),
            tight: false,
        });
        let scene = Scene {
            background: self.background,
            wall: None,
            card,
            corner: self.corner * scale,
            inset,
            inset_color: self.inset_color,
            shadow: shadow_of(self.shadow * shade, scale),
            source,
            view,
            dim,
            lights,
            lenses,
            rings: if seen > 0.0 { self.rings(run, k, &moved, seen) } else { vec![] },
            cursor,
            notes: vec![],
            camera: layout.filter(|l| l.alpha > 0.0).and_then(|l| self.film(&l, scale, &grow)),
        };
        (scene, notes)
    }

    fn film(&self, l: &Layout, scale: f32, grow: &dyn Fn(Area) -> Area) -> Option<CameraAt> {
        let stage = self.stage.as_ref()?;
        let shadow = Shadow { strength: l.shadow.strength, blur: l.shadow.blur * scale, down: l.shadow.down * scale };
        Some(CameraAt { area: grow(l.camera), source: stage.cover(&l.camera), corner: l.corner * scale, shadow, mirror: stage.mirror(), alpha: l.alpha })
    }

    /// C8. The effects of the last clicks.
    fn rings(&self, run: i64, k: (f32, f32), moved: &Moved, seen: f32) -> Vec<Ring> {
        if self.click.kind == Effect::None {
            return vec![];
        }
        let color = self.click.color.map(|v| f32::from(v) / 255.0);
        let size = RADIUS * self.click.size * scale_of(k) * moved.scale();
        let mut out = vec![];
        let first = self.clicks.partition_point(|c| c.t < run - LONG);
        for c in self.clicks[first..].iter().take_while(|c| c.t <= run) {
            let (x, y) = moved.point(c.x, c.y);
            if moved.is_cut() && outside(&moved.to, x, y) > 0.0 {
                continue; // it lies where nothing shows now
            }
            let mut add = |delay: i64, time: i64, ring: &dyn Fn(f32, f32) -> (f32, f32, f32)| {
                let v = (run - c.t - delay) as f32 / time as f32;
                if (0.0..1.0).contains(&v) {
                    // Fast at first, then slower.
                    let (radius, width, alpha) = ring(1.0 - (1.0 - v) * (1.0 - v) * (1.0 - v), 1.0 - v);
                    out.push(Ring { x: x * k.0, y: y * k.1, radius: radius * size, width: width * size, color, alpha: alpha * seen });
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

/// Z5. The thin grey line around a glass, on the canvas.
const RIM: f32 = 1.2;

/// Z5. A glass lies closer to the picture than a card to its background.
fn glass_shadow(strength: f32, scale: f32) -> Shadow {
    Shadow { strength, blur: 26.0 * scale, down: 8.0 * scale }
}

/// The usual shadow of a card.
fn shadow_of(strength: f32, scale: f32) -> Shadow {
    Shadow { strength, blur: 40.0 * scale, down: 14.0 * scale }
}

/// Where the picture went when the view is not the usual one.
struct Moved {
    from: Area,
    /// The part of the picture that shows, from 0.0 to 1.0.
    part: Area,
    to: Area,
}

/// All of a picture, in parts of its size.
const WHOLE: Area = Area { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };

impl Moved {
    /// Whether something of the picture does not show.
    fn is_cut(&self) -> bool {
        self.part != WHOLE
    }

    fn scale(&self) -> f32 {
        self.to.width / self.from.width / self.part.width
    }

    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        if self.from == self.to && !self.is_cut() {
            return (x, y);
        }
        let axis = |v: f32, a: f32, size: f32, part: f32, by: f32, b: f32, now: f32| b + ((v - a) / size - part) / by * now;
        (
            axis(x, self.from.x, self.from.width, self.part.x, self.part.width, self.to.x, self.to.width),
            axis(y, self.from.y, self.from.height, self.part.y, self.part.height, self.to.y, self.to.height),
        )
    }
}

fn scale_of(k: (f32, f32)) -> f32 {
    k.0.min(k.1)
}

/// How far a point lies outside an area. 0.0 inside.
fn outside(a: &Area, x: f32, y: f32) -> f32 {
    (a.x - x).max(x - a.x - a.width).max(a.y - y).max(y - a.y - a.height).max(0.0)
}

/// L3. What there is to see while the recording fills its place, in running time.
fn room(cards: &[Card], inset: f32, canvas: (f32, f32), stage: Option<&Stage>, cuts: &Cuts) -> Room {
    let at = |t: i64| cards.partition_point(|c| c.start <= cuts.recording(t)).max(1) - 1;
    // Each new section may have another size, and beside the camera is less room.
    let beside = stage.map_or_else(|| vec![(0, None)], |s| s.beside(cards[0].place));
    let mut times: Vec<i64> = beside.iter().map(|b| b.0).collect();
    for (i, clip) in cuts.clips().iter().enumerate() {
        times.push(cuts.video_in(i, clip.start));
        times.extend(cards.iter().filter(|c| clip.start < c.start && c.start < clip.end).map(|c| cuts.video_in(i, c.start)));
    }
    times.sort_unstable();
    times.dedup();
    let reach = |t: i64| {
        let place = beside[beside.partition_point(|b| b.0 <= t).max(1) - 1].1;
        let (a, shown) = cards[at(t)].reach(inset, canvas, place);
        Reach { from: t, all: View { x: a.x, y: a.y, width: a.width, height: a.height }, shown }
    };
    Room::new(reach(0), times.into_iter().map(reach))
}

/// The pointer's stretches in running time, for cuts without title cards. A new
/// one starts wherever something is missing. A cut alone, or another speed, does
/// not interrupt it.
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

/// The zooms that are left after the cuts: their number, and from when to when
/// they show in the video. They are in order and do not overlap.
///
/// An automatic one stays with the clicks it was made for, and has its usual
/// time to get there and to stay. One that was set by hand keeps its two ends.
///
/// One that someone made comes before an automatic one. Of that, the part
/// before it stays if it is long enough, or else the part after it.
///
/// E20. A zoom waits like everything else while a title card shows.
pub fn in_video(zooms: &[ZoomPart], cuts: &Cuts) -> Vec<(usize, Range<i64>)> {
    zooms_left(zooms, &cuts.running()).into_iter().map(|(i, r)| (i, cuts.wait(r.start)..cuts.wait_end(r.end))).collect()
}

/// The same in running time, for cuts without title cards.
fn zooms_left(zooms: &[ZoomPart], cuts: &Cuts) -> Vec<(usize, Range<i64>)> {
    const APART: i64 = 1_000_000_000;
    /// If less than this is left of an automatic one, it would only flicker.
    const LITTLE: i64 = 500_000_000;
    struct Left {
        i: usize,
        start: i64,
        end: i64,
        /// From its first click to its last one.
        clicks: Range<i64>,
        exact: bool,
        auto: bool,
    }
    let clips = cuts.clips();
    let mut all: Vec<Left> = vec![];
    for (n, z) in zooms.iter().enumerate() {
        // The part with the clicks.
        let first = if z.exact { z.start } else { (z.start + LEAD).min(z.end) };
        let last = if z.exact { z.end } else { (z.end - HOLD).max(first) };
        let kept = |c: &swoomo_project::Clip| (c.start.max(first), c.end.min(last));
        let inside: Vec<usize> = (0..clips.len()).filter(|i| { let (a, b) = kept(&clips[*i]); if z.exact { a < b } else { a <= b } }).collect();
        let (Some(&i), Some(&j)) = (inside.first(), inside.last()) else { continue };
        let (a, b) = (cuts.video_in(i, kept(&clips[i]).0), cuts.video_in(j, kept(&clips[j]).1));
        let (start, end) = if z.exact {
            (a, b)
        } else {
            let untouched = i == j && clips[i].speed == 1.0;
            let start = if untouched && clips[i].start <= z.start { cuts.video_in(i, z.start) } else { a - LEAD };
            let end = if untouched && z.end <= clips[i].end { cuts.video_in(i, z.end) } else { b + HOLD };
            (start.max(0), end.min(cuts.length()))
        };
        all.push(Left { i: n, start, end, clicks: a..b, exact: z.exact, auto: z.auto });
    }
    all.sort_by_key(|z| z.clicks.start);
    let mut out: Vec<Left> = vec![];
    let mut todo = VecDeque::from(all);
    while let Some(mut now) = todo.pop_front() {
        let mut rest = None;
        while let Some(l) = out.last_mut() {
            let (first, least) = match (l.auto, now.auto) {
                (true, false) => (true, LITTLE),
                (false, true) => (false, LITTLE),
                _ => (now.exact && !l.exact, 1),
            };
            if !l.exact && !now.exact && now.start - l.end < APART {
                // Move over directly, but not before that click.
                now.start = now.start.max(l.clicks.end);
                l.end = now.start;
            } else if now.start < l.end && first {
                if now.start - l.start < least {
                    rest = out.pop().filter(|r| r.auto != now.auto && r.end - now.end >= LITTLE);
                    continue;
                }
                l.end = now.start;
            } else if now.start < l.end {
                now.start = l.end;
                if now.end - now.start < least {
                    now.end = now.start;
                }
            }
            break;
        }
        if let Some(mut r) = rest {
            r.start = now.end;
            todo.push_front(r);
        }
        if now.end > now.start {
            out.push(now);
        }
    }
    out.into_iter().map(|z| (z.i, z.start..z.end)).collect()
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
    /// In running time.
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
    /// `t` is the same moment in running time, for the turning ones.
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
        let zooms: Vec<ZoomPart> = from_clicks(&all, whole, CANVAS).iter().map(|z| ZoomPart { start: z.start, end: z.end, exact: false, auto: true, ..ZoomPart::default() }).collect();
        let same: Vec<_> = zooms.iter().enumerate().map(|(i, z)| (i, z.start..z.end)).collect();
        assert!(zooms.len() > 5);
        assert_eq!(in_video(&zooms, &Cuts::new(&[], whole)), same, "nothing was cut");
        // A cut that removes nothing changes nothing either.
        let mut c = Cuts::new(&[], whole);
        for t in [9, 14, 28, 45] {
            c.cut(t * S);
        }
        assert_eq!(in_video(&zooms, &c), same);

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
            assert!(left.windows(2).all(|w| w[0].1.end <= w[1].1.start && w[0].1.start < w[0].1.end), "in order");
            for click in &all {
                let Some(t) = c.video(click.t) else { continue };
                // The zoom made for this click is on. Where two meet, either.
                let on = |all: &[(usize, Range<i64>)], t: i64| all.iter().filter(|z| z.1.start <= t && t <= z.1.end).map(|z| z.0).collect::<Vec<_>>();
                let (made, now) = (on(&same, click.t), on(&left, t));
                assert!(made.iter().any(|m| now.contains(m)), "{t}: {made:?} {now:?} {c:?}");
            }
        }
    }

    #[test]
    fn z3_a_zoom_set_by_hand_keeps_its_two_ends() {
        let whole = 60 * S;
        let mut seed = 5u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        let mut left = 0;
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
            // Set by hand, among automatic ones.
            let hand = |i: i64| i % 3 != 0;
            let zooms: Vec<ZoomPart> = (0..12).map(|i| {
                let start = i * 5 * S + random(2 * S);
                ZoomPart { start, end: start + ZoomPart::LEAST + random(28 * S / 10), exact: hand(i), ..ZoomPart::default() }
            }).collect();
            let all = in_video(&zooms, &c);
            assert!(all.windows(2).all(|w| w[0].1.end <= w[1].1.start) && all.iter().all(|z| z.1.start < z.1.end), "in order");
            for (i, z) in zooms.iter().enumerate().filter(|z| z.1.exact) {
                let kept = |c: &Clip| c.start.max(z.start) < c.end.min(z.end);
                let now = all.iter().find(|a| a.0 == i);
                assert_eq!(now.is_some(), c.clips().iter().any(kept));
                let Some((_, now)) = now else { continue };
                left += 1;
                // Where an end was cut out, the join takes its place.
                let ends = (c.nearest(z.start), c.nearest(z.end));
                assert!((now.start - ends.0).abs() <= 1 && (now.end - ends.1).abs() <= 1, "{now:?} {ends:?}");
            }
        }
        assert!(left > 1000);
    }

    #[test]
    fn z1_yours_come_before_automatic_ones() {
        let zoom = |start: i64, end: i64, exact, auto| ZoomPart { start: start * S / 10, end: end * S / 10, exact, auto, ..ZoomPart::default() };
        let left = |zooms: &[ZoomPart]| in_video(zooms, &Cuts::new(&[], 60 * S)).into_iter().map(|(i, r)| (i, r.start * 10 / S, r.end * 10 / S)).collect::<Vec<_>>();
        for held in [false, true] {
            let auto = |a, b| zoom(a, b, held, true);
            // On its end, on its start, in its middle, over all of it.
            assert_eq!(left(&[auto(100, 200), zoom(180, 230, true, false)]), [(0, 100, 180), (1, 180, 230)]);
            assert_eq!(left(&[zoom(80, 120, true, false), auto(100, 200)]), [(0, 80, 120), (1, 120, 200)]);
            assert_eq!(left(&[auto(100, 200), zoom(140, 160, true, false)]), [(0, 100, 140), (1, 140, 160)]);
            assert_eq!(left(&[zoom(90, 210, true, false), auto(100, 200)]), [(0, 90, 210)]);
            // The part before it would only flicker, so it is the part after it.
            assert_eq!(left(&[auto(100, 200), zoom(103, 160, true, false)]), [(1, 103, 160), (0, 160, 200)]);
            assert_eq!(left(&[auto(100, 200), zoom(103, 197, true, false)]), [(1, 103, 197)]);
            assert_eq!(left(&[zoom(80, 197, true, false), auto(100, 200)]), [(0, 80, 197)]);
        }
        // Automatic ones never move one that was placed by hand.
        let mut seed = 8u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        for _ in 0..500 {
            let mut all: Vec<ZoomPart> = (0..9).map(|i| { let a = i * 60 + random(20); zoom(a, a + 22 + random(18), random(2) == 0, true) }).collect();
            all.extend((0..7).map(|i| { let a = i * 80 + random(30); zoom(a, a + 1 + random(49), true, false) }));
            all.sort_by_key(|z| z.start);
            let now = in_video(&all, &Cuts::new(&[], 60 * S));
            assert!(now.windows(2).all(|w| w[0].1.end <= w[1].1.start), "in order");
            assert!(now.iter().all(|z| z.1.end - z.1.start >= S / 2 || !all[z.0].auto), "nothing flickers");
            for (i, z) in all.iter().enumerate().filter(|z| !z.1.auto) {
                assert!(now.contains(&(i, z.start..z.end)), "{i}: {now:?}");
            }
        }
    }

    #[test]
    fn z2_what_is_chosen_is_what_shows() {
        // Cropped to the right half, with a frame around it.
        let picture = Area::new(60.0, 60.0, 1800.0, 960.0);
        let whole = spread(Area::new(0.0, 0.0, 3840.0, 1080.0), Area::new(1920.0, 0.0, 1920.0, 1080.0), picture);
        assert_eq!(whole, Area::new(-1740.0, 60.0, 3600.0, 960.0));
        let part = |a: Area| Area::new(a.x / 1920.0, a.y / 1080.0, a.width / 1920.0, a.height / 1080.0);
        let ground = |source: Area, all: Area| {
            let card = Card { start: 0, whole: Area::new(0.0, 0.0, 3840.0, 1080.0), source, place: Area::new(0.0, 0.0, 1920.0, 1080.0), all };
            let (a, (room, view)) = (card.ground(), card.reach(0.0, (1920.0, 1080.0), None));
            let room = Area::new((room.x - a.x) / a.width, (room.y - a.y) / a.height, room.width / a.width, room.height / a.height);
            Ground { whole: part(a), reach: Within { room, view: (view.0 / a.width, view.1 / a.height), closer: card.closer(0.0) } }
        };
        let close = |a: Area, b: [f32; 4]| [a.x, a.y, a.width, a.height].iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        let view = (1920.0 / 3600.0, 1080.0 / 960.0);
        let g = Ground { whole: part(whole), reach: Within { room: Area::new(1740.0 / 3600.0, -60.0 / 960.0, view.0, view.1), view, closer: 1.0 } };
        let w = g.window(2.0, (0.75, 0.5));
        assert!(close(w, [0.25, 0.25, 0.5, 0.5]), "{w:?}");
        assert_eq!(g.spot(0.5, 0.5), (0.75, 0.5));
        assert!((g.level(w.width) - 2.0).abs() < 1e-4);
        // What was cropped away is not reached.
        assert!(close(g.window(4.0, (0.0, 0.0)), [0.0, 0.0, 0.25, 0.25]));
        // L3. The recording is twice as wide as the video. A window can go to its
        // very edge, and half of it already shows without a zoom.
        let g = ground(Area::new(0.0, 0.0, 3840.0, 1080.0), Area::new(-960.0, 0.0, 3840.0, 1080.0));
        let w = g.window(1.0, (0.0, 0.5));
        assert!(close(w, [-0.5, 0.0, 1.0, 1.0]), "{w:?}");
        let w = g.window(2.0, (1.0, 0.5));
        assert!(w.width > 0.5 && (w.x + w.width - 1.5).abs() < 1e-5, "{w:?}");
        assert!((g.level(w.width) - 2.0).abs() < 1e-4);
    }

    #[test]
    fn e2_the_pointer_is_not_interrupted_by_a_cut_or_a_speed() {
        let places: Vec<Place> = (0..600).map(|i| Place { t: i * S / 60, x: i as f32, y: 0.0 }).collect();
        let recorded = [(Area::new(0.0, 0.0, 1920.0, 1080.0), places, 10 * S)];
        let clip = |start: i64, end: i64, speed| Clip::new(start * S, end * S, speed);
        let s = stretches(&recorded, &Cuts::new(&[clip(0, 4, 1.0), clip(4, 6, 2.0), clip(8, 10, 1.0)], 10 * S));
        let short: Vec<(i64, i64, f32, f32)> = s.iter().map(|s| (s.places[0].t, s.end, s.places[0].x, s.speed)).collect();
        assert_eq!(short, [(0, 5 * S, 0.0, 1.0), (5 * S, 7 * S, 480.0, 1.0)]);
        // Its place at 5 s of the recording comes half a second after the cut.
        assert!(s[0].places.iter().any(|p| p.t == 4 * S + S / 2 && p.x == 300.0));
    }
}
