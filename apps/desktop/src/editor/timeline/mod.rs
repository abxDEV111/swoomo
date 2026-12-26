//! E6, U1. The timeline: heads at the left, and beside them the ruler and one
//! row for each kind of thing. Everything here counts in video time, where cuts
//! have closed up.

mod bars;
mod heads;
mod pictures;
mod ruler;
mod video;

use super::chosen::{Chosen, Thing};
use super::item::Items;
use super::little::Little;
use super::music::Tune;
use super::zoom::Zooms;
use crate::icons::Icon;
use crate::theme::{colors, keys_held, snaps};
use crate::words::{editor as w, numbers};
use eframe::egui::{self, Color32, Id, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::fmt::Debug;
use std::hash::Hash;
use std::ops::Range;
use std::sync::Arc;
use swoomo_export::{Course, Press, Shortcut, Wave};
use swoomo_project::{CameraPart, Cuts, Item, Marker, Note, Row, Rows, Sound, Take, Voiced, ZoomPart};

const RULER: f32 = 26.0;
/// A row with bars, or one line of it.
const BAR: f32 = 26.0;
/// Between two rows.
const GAP: f32 = 4.0;
/// Free space beside the rows, at the left and at the right.
const BEGIN: f32 = 8.0;
const RIGHT: f32 = 16.0;
/// Below the rows, for the bar that moves along.
const FOOT: f32 = 10.0;
/// How high the row of the video is: in a small window, usually, and at most.
const VIDEO: [f32; 3] = [42.0, 54.0, 150.0];
/// How near something must be to snap to it.
const SNAP: f32 = 7.0;
/// The closest look: this many seconds fill the row.
const CLOSEST: f32 = 2.0;

/// The rows, from top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Lane {
    #[default]
    Video,
    Zoom,
    /// Texts and shapes.
    Notes,
    /// Highlights and masks.
    Items,
    /// C10. Pressed shortcuts.
    Keys,
    Camera,
    Microphone,
    /// R17. The sound that a video of another program brought along. It lies where
    /// that of a microphone would, so it can do all the same.
    Own,
    Sound,
    /// A3.
    Music,
}

impl Lane {
    pub fn name(self) -> &'static str {
        match self {
            Self::Video => w().row_video,
            Self::Zoom => w().row_zoom,
            Self::Notes => w().row_notes,
            Self::Items => w().row_items,
            Self::Keys => w().row_keys,
            Self::Camera => w().row_camera,
            Self::Microphone => w().row_microphone,
            Self::Own => w().sound,
            Self::Sound => w().row_sound,
            Self::Music => w().row_music,
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Video => Icon::Video,
            Self::Zoom => Icon::Zoom,
            Self::Notes => Icon::Text,
            Self::Items => Icon::Light,
            Self::Keys => Icon::Press,
            Self::Camera => Icon::Camera,
            Self::Microphone => Icon::Microphone,
            Self::Own | Self::Sound => Icon::Speaker,
            Self::Music => Icon::Music,
        }
    }

    pub fn color(self) -> Color32 {
        match self {
            Self::Video => colors().text,
            Self::Zoom => colors().zoom,
            Self::Notes => colors().notes,
            Self::Items => colors().items,
            Self::Keys => colors().keys,
            Self::Camera => colors().camera,
            Self::Microphone => colors().microphone,
            Self::Own | Self::Sound => colors().sound,
            Self::Music => colors().music,
        }
    }

    pub fn is_sound(self) -> bool {
        matches!(self, Self::Microphone | Self::Own | Self::Sound | Self::Music)
    }

    pub fn of(self, rows: &Rows) -> Row {
        match self {
            Self::Video => rows.video,
            Self::Zoom => rows.zoom,
            Self::Notes => rows.notes,
            Self::Items => rows.items,
            Self::Keys => rows.keys,
            Self::Camera => rows.camera,
            Self::Microphone | Self::Own => rows.microphone,
            Self::Sound => rows.system,
            Self::Music => rows.music,
        }
    }

    pub fn of_mut(self, rows: &mut Rows) -> &mut Row {
        match self {
            Self::Video => &mut rows.video,
            Self::Zoom => &mut rows.zoom,
            Self::Notes => &mut rows.notes,
            Self::Items => &mut rows.items,
            Self::Keys => &mut rows.keys,
            Self::Camera => &mut rows.camera,
            Self::Microphone | Self::Own => &mut rows.microphone,
            Self::Sound => &mut rows.system,
            Self::Music => &mut rows.music,
        }
    }

    fn height(self, video: f32, lines: Lines) -> f32 {
        let all = |lines: usize| lines.max(1) as f32 * (BAR + GAP) - GAP;
        match self {
            Self::Video => video,
            Self::Zoom | Self::Keys | Self::Camera => BAR,
            Self::Notes => all(lines.0),
            Self::Items => all(lines.1),
            Self::Microphone | Self::Own | Self::Sound | Self::Music => 30.0,
        }
    }
}

/// How many lines the texts and shapes need, and the highlights and masks.
pub type Lines = (usize, usize);

/// The rows that there is something for. The zooms always have one, because
/// zooms can be added there. `import` is whether another program made the video.
/// A3. The music gets its row later, see `Editor::follow_items`.
pub fn lanes(notes: bool, items: bool, keys: bool, camera: bool, microphone: bool, sound: bool, import: bool) -> Vec<Lane> {
    let voice = if import { Lane::Own } else { Lane::Microphone };
    let all = [(Lane::Video, true), (Lane::Zoom, true), (Lane::Notes, notes), (Lane::Items, items), (Lane::Keys, keys), (Lane::Camera, camera), (voice, microphone), (Lane::Sound, sound)];
    all.into_iter().filter(|l| l.1).map(|l| l.0).collect()
}

fn rows_height(lanes: &[Lane], video: f32, lines: Lines) -> f32 {
    lanes.iter().map(|l| l.height(video, lines) + GAP).sum()
}

/// How high the whole timeline is: at least, usually, and at most.
pub fn heights(lanes: &[Lane], lines: Lines, small: bool) -> [f32; 3] {
    let own = VIDEO[usize::from(!small)];
    let all = |video: f32| RULER + rows_height(lanes, video, lines) + FOOT;
    [RULER + own + GAP + BAR + FOOT, all(own), all(VIDEO[2])]
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Show this moment. The flag is set while the mouse is still down.
    To(i64, bool),
    /// A1. A sound was clicked: show this moment, and the settings for sounds.
    Sound(i64),
    /// Move an end of a segment to this moment of the recording.
    Edge { clip: usize, start: bool, to: i64 },
    BringBack(usize),
    /// E20. How long this title card shows.
    TitleLength(usize, i64),
    /// E20. Take a title card to this moment of the video, with the card where it
    /// was.
    MoveTitle(usize, i64),
    /// Move a marker to this moment of the recording.
    Marker(usize, i64),
    /// E22. Show the marker before the white line, or the one after it.
    NextMarker(bool),
    /// Move the start of a camera part to this moment of the recording.
    /// `before` is the part that shows before it.
    Part { before: usize, i: usize, to: i64 },
    /// Z3. A new zoom at this moment of the video.
    AddZoom(i64),
    /// All zooms, after a change. The one with this number starts at another
    /// moment, so the camera looks for the pointer there.
    Zooms(Vec<ZoomPart>, Option<usize>),
    /// E9, E10. This highlight or mask shows from when to when in the video.
    Item(usize, Range<i64>),
    /// E18, E19. The same for a text or a shape.
    Note(usize, Range<i64>),
    /// C10. The same for a pressed shortcut.
    Key(usize, Range<i64>),
    /// A3. The music plays from when to when.
    Music(Range<i64>),
    /// A8. This voice is heard from when to when.
    Take(usize, Range<i64>),
    /// A8. A new voice is to come there, and the end that was pulled is at this moment.
    Plan(Range<i64>, i64),
    /// U1. The eye or the lock of a row was clicked.
    Row(Lane, Row),
    /// Z1. All automatic zooms away, or back.
    Automatic,
}

/// L5. The camera's parts, in recording time, and where it was on.
pub struct Track<'a> {
    pub parts: &'a [CameraPart],
    pub filmed: &'a [Range<i64>],
}

/// A3. The music, and how loud it is at every moment.
pub struct Song {
    pub course: Course,
    pub volume: f32,
    pub tune: Tune,
}

/// A8. Voices that were recorded afterwards.
pub struct Said {
    /// Where they are heard, one after the other.
    pub pieces: Vec<Voiced>,
    /// How far the ends of each one can be pulled, and its wave.
    pub rooms: Vec<Range<i64>>,
    pub waves: Vec<Option<Arc<Wave>>>,
    /// The recording has a voice of its own.
    pub recorded: bool,
    pub plan: Option<Plan>,
}

/// A8. Where a new voice is to come.
pub struct Plan {
    pub place: Range<i64>,
    /// Its ends can be pulled.
    pub pulls: bool,
    /// While someone speaks.
    pub grown: Option<Grown>,
}

/// A8. How much of it is there: up to which moment, how loud each 10 ms are, and at
/// which moment the first ones were.
pub struct Grown {
    pub to: i64,
    pub first: Option<i64>,
    pub wave: Vec<u8>,
}

pub struct Given<'a> {
    pub cuts: &'a Cuts,
    pub now: i64,
    pub playing: bool,
    pub zooms: &'a Zooms,
    pub items: &'a Items,
    /// And what they are.
    pub kinds: &'a [Item],
    /// E18, E19. Where the texts and shapes are, and what they are.
    pub written: &'a Items,
    pub notes: &'a [Note],
    /// C10. Where the shortcuts are, also hidden ones, and what was pressed.
    pub keys: &'a [Shortcut],
    pub presses: &'a [Press],
    /// In recording time.
    pub clicks: &'a [i64],
    pub markers: &'a [Marker],
    pub camera: Option<Track<'a>>,
    pub lanes: &'a [Lane],
    pub rows: Rows,
    /// There are automatic zooms, also hidden ones.
    pub automatic: bool,
    /// None until the first one can be read.
    pub little: Option<&'a Little>,
    /// Width and height of the recording, as far as it shows.
    pub shape: (f32, f32),
    /// Of the microphone and the computer's sound, once they are made.
    pub waves: [Option<Arc<Wave>>; 2],
    /// A1. How loud both are.
    pub sound: Sound,
    pub song: Option<Song>,
    /// A8. Where the voices are that were recorded afterwards, what they are, and more.
    pub spoken: &'a Items,
    pub takes: &'a [Take],
    pub said: &'a Said,
    /// Heads without names, and lower rows.
    pub small: bool,
    /// Only the white line can be moved.
    pub frozen: bool,
}

impl Given<'_> {
    fn lines(&self) -> Lines {
        (self.written.lines, self.items.lines)
    }

    /// Everything in the row of `like`, see `in_row`.
    fn row(&self, like: Thing) -> Vec<(Thing, Range<i64>)> {
        in_row(like, self.cuts, self.zooms, [self.written, self.items, self.spoken], self.keys, self.markers, self.parts())
    }

    fn parts(&self) -> &[CameraPart] {
        self.camera.as_ref().map_or(&[], |c| c.parts)
    }

    /// Nothing in this row can be changed or chosen.
    fn locked(&self, lane: Lane) -> bool {
        self.frozen || lane.of(&self.rows).locked
    }
}

/// Which part shows from when to when, in video time. A cut in the video does
/// not divide it.
fn spans(parts: &[CameraPart], cuts: &Cuts) -> Vec<(usize, Range<i64>)> {
    let mut out: Vec<(usize, Range<i64>)> = vec![];
    for (c, clip) in cuts.clips().iter().enumerate() {
        for (i, v) in parts.iter().enumerate() {
            let (a, b) = (v.start.max(clip.start), parts.get(i + 1).map_or(i64::MAX, |n| n.start).min(clip.end));
            if a >= b {
                continue;
            }
            let (a, b) = (cuts.video_in(c, a), cuts.video_in(c, b));
            match out.last_mut() {
                Some(l) if l.0 == i => l.1.end = b,
                _ => out.push((i, a..b)),
            }
        }
    }
    out
}

/// E17. Everything in the row of `like` that shows, in order, and from when to
/// when. `parts` is empty without a camera.
pub fn in_row(like: Thing, cuts: &Cuts, zooms: &Zooms, [notes, items, spoken]: [&Items; 3], keys: &[Shortcut], markers: &[Marker], parts: &[CameraPart]) -> Vec<(Thing, Range<i64>)> {
    let all = |of: &Items, thing: fn(usize) -> Thing| {
        let mut all: Vec<_> = of.shown.iter().map(|(i, r, _)| (thing(*i), r.clone())).collect();
        all.sort_by_key(|i| i.1.start);
        all
    };
    match like {
        Thing::Clip(_) => (0..cuts.clips().len()).map(|i| (Thing::Clip(i), cuts.place(i))).collect(),
        Thing::Marker(_) => markers.iter().enumerate().filter_map(|(i, m)| cuts.video(m.t).map(|t| (Thing::Marker(i), t..t))).collect(),
        Thing::Part(_) => spans(parts, cuts).into_iter().map(|(i, r)| (Thing::Part(i), r)).collect(),
        Thing::Zoom(_) => zooms.shown.iter().map(|(i, r)| (Thing::Zoom(*i), r.clone())).collect(),
        Thing::Item(_) => all(items, Thing::Item),
        Thing::Note(_) => all(notes, Thing::Note),
        Thing::Take(_) => all(spoken, Thing::Take),
        // They come in order.
        Thing::Key(_) => keys.iter().filter(|k| !k.hidden).map(|k| (Thing::Key(k.number), k.place.clone())).collect(),
    }
}

/// E17. A box that is pulled over things to choose them.
struct Band {
    /// The moment and the height where it began, seen from the first row.
    t: i64,
    y: f32,
    /// What was chosen before, if it stays chosen.
    before: Chosen,
}

/// The end of a segment or a title card that is being pulled. Meanwhile nothing is rescaled,
/// and its other end stays where it is.
struct Pull {
    clip: usize,
    start: bool,
    /// Screen position of the end that stays, from the left side of the row.
    fixed: f32,
    /// Pixels for each second.
    scale: f32,
    /// The start of the segment before, in the recording. The small pictures
    /// stay where they are.
    from: i64,
}

pub struct Timeline {
    pub chosen: Chosen,
    /// The row that was clicked last, the video or the camera. C cuts it.
    pub strip: Lane,
    /// 1.0 shows the whole video.
    zoom: f32,
    /// The moment at the left side, in seconds.
    left: f64,
    /// How far the rows are scrolled down.
    down: f32,
    pull: Option<Pull>,
    band: Option<Band>,
    /// All zooms as they were when one of them was taken.
    held: Option<Zooms>,
    /// Where something was when it was taken from one of the rows with lines.
    held_item: Option<(Lane, Range<i64>)>,
    /// Where the white line was in the last picture.
    last: i64,
    /// Since when the mouse has been where a picture shows.
    over: Option<f64>,
    /// Where the last click was. Until the mouse has moved away from there, the
    /// large picture shows that moment already.
    clicked: Option<Pos2>,
    /// U1. The arrow keys move a marker or a title card. Its number can change
    /// with that, and the focus has to go along.
    follow: bool,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { chosen: Chosen::default(), strip: Lane::Video, zoom: 1.0, left: 0.0, down: 0.0, pull: None, band: None, held: None, held_item: None, last: 0, over: None, clicked: None, follow: false }
    }
}

/// "0:08.3"
pub fn clock(ns: i64) -> String {
    let tenths = ns.max(0) / 100_000_000;
    format!("{}:{:02}{}{}", tenths / 600, tenths / 10 % 60, numbers().point, tenths % 10)
}

/// "8.1 s" or "2:05"
pub fn length(ns: i64) -> String {
    let s = ns as f64 / 1e9;
    if s < 59.95 { numbers().seconds(s) } else { let s = s.round() as i64; format!("{}:{:02}", s / 60, s % 60) }
}

pub fn times(speed: f32) -> String {
    let s = format!("{speed:.2}");
    s.trim_end_matches('0').trim_end_matches('.').replace('.', numbers().point) + "×"
}

/// Between seconds and pixels.
#[derive(Clone, Copy)]
struct Scale {
    /// From the first moment that shows to the last one.
    line: Rect,
    left: f64,
    /// Pixels for each second.
    k: f32,
}

impl Scale {
    fn x(&self, t: i64) -> f32 {
        self.line.left() + ((t as f64 / 1e9 - self.left) * f64::from(self.k)) as f32
    }

    fn t(&self, x: f32) -> i64 {
        ((f64::from(x - self.line.left()) / f64::from(self.k) + self.left) * 1e9) as i64
    }
}

/// The place in `to` that is near enough to `t` to snap to.
fn snap(s: &Scale, t: i64, to: impl Iterator<Item = i64>) -> Option<i64> {
    to.map(|m| ((s.x(m) - s.x(t)).abs(), m)).filter(|v| v.0 <= SNAP).min_by(|a, b| a.0.total_cmp(&b.0)).map(|v| v.1)
}

/// What every row needs while it is drawn.
struct Now<'a> {
    g: &'a Given<'a>,
    s: Scale,
    /// Alt switches it off.
    snapping: bool,
}

impl Now<'_> {
    /// Cuts, title cards and markers.
    fn goals(&self) -> impl Iterator<Item = i64> {
        let c = self.g.cuts;
        (0..c.clips().len()).map(|i| c.place(i).start).chain(self.g.markers.iter().filter_map(|m| c.video(m.t)))
    }

    /// `t`, or what is near it.
    fn near(&self, t: i64, more: impl Iterator<Item = i64>) -> Option<i64> {
        if self.snapping { snap(&self.s, t, self.goals().chain(more)) } else { None }
    }

    /// The same for an end of a bar. That counts in running time, so the bar
    /// passes over title cards as if they were not there.
    fn near_run(&self, run: i64) -> Option<i64> {
        let c = self.g.cuts;
        let to = self.goals().chain([self.g.now, c.length()]).map(|t| c.run(t));
        if self.snapping { snap(&self.s, run, to) } else { None }
    }

    /// Shows the moment at this place, after a click.
    fn show(&self, at: Pos2) -> Act {
        Act::To(self.moment(at), false)
    }

    fn moment(&self, at: Pos2) -> i64 {
        let whole = self.g.cuts.length();
        let t = self.s.t(at.x).clamp(0, whole);
        self.near(t, self.g.parts().iter().filter_map(|v| self.g.cuts.video(v.start)).chain([whole])).unwrap_or(t)
    }
}

fn id(of: impl Hash + Debug) -> Id {
    Id::unique("timeline").with(of)
}

/// A part of `ui` in which nothing can leave this place.
fn within(ui: &mut Ui, place: Rect) -> Ui {
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place));
    ui.shrink_clip_rect(place);
    ui
}

/// Two short lines at the ends of what can be pulled.
fn grips(p: &Painter, r: Rect, height: f32, color: Color32) {
    if r.width() > 24.0 {
        for x in [r.left() + 5.5, r.right() - 5.5] {
            p.rect_filled(Rect::from_center_size(pos2(x, r.center().y), vec2(3.0, height)), 1.5, color);
        }
    }
}

impl Timeline {
    /// From 0.0 for the whole video to 1.0 for the closest look.
    pub fn closeness(&self, length: i64) -> f32 {
        let most = Self::most(length);
        if most <= 1.0 { 0.0 } else { self.zoom.ln() / most.ln() }
    }

    fn most(length: i64) -> f32 {
        (length as f32 / 1e9 / CLOSEST).max(1.0)
    }

    /// Zooms around the white line if it can be seen, or else the middle.
    pub fn set_closeness(&mut self, to: f32, length: i64, now: i64) {
        let zoom = Self::most(length).powf(to.clamp(0.0, 1.0));
        let shown = length as f64 / 1e9 / f64::from(self.zoom);
        let at = Some((now as f64 / 1e9 - self.left) / shown).filter(|v| (0.0..=1.0).contains(v)).unwrap_or(0.5);
        self.zoom_to(zoom, at, length);
    }

    /// `at` is the part of the row that stays where it is.
    fn zoom_to(&mut self, zoom: f32, at: f64, length: i64) {
        let whole = length as f64 / 1e9;
        let still = self.left + whole / f64::from(self.zoom) * at;
        self.zoom = zoom.clamp(1.0, Self::most(length));
        self.left = still - whole / f64::from(self.zoom) * at;
        self.keep(length);
    }

    fn keep(&mut self, length: i64) {
        let whole = length as f64 / 1e9;
        self.zoom = self.zoom.clamp(1.0, Self::most(length));
        self.left = self.left.clamp(0.0, whole - whole / f64::from(self.zoom));
    }

    /// E17. After a click on something. With Ctrl or Shift it joins what is
    /// chosen, and nothing else happens. Returns whether it was a plain click.
    fn choose(&mut self, ui: &Ui, g: &Given, t: Thing) -> bool {
        let keys = keys_held(ui.ctx());
        if keys.command {
            self.chosen.toggle(t);
        } else if keys.shift {
            let row = g.row(t);
            self.chosen.reach(t, &row.into_iter().map(|r| r.0).collect::<Vec<_>>());
        } else {
            self.chosen.set(t);
            return true;
        }
        false
    }

    /// Fills the place that `ui` has.
    pub fn show(&mut self, ui: &mut Ui, g: &Given) -> Option<Act> {
        let all = ui.max_rect();
        let head = if g.small { heads::SMALL } else { heads::width(ui, g.lanes, g.automatic) };
        let field = all.with_min_x(all.left() + head);
        let line = Rect::from_x_y_ranges(field.left() + BEGIN..=field.right() - RIGHT, field.y_range());
        let rows = Rect::from_min_max(pos2(all.left(), all.top() + RULER), all.max - vec2(0.0, FOOT));
        // More room than needed makes the video higher, less lets them scroll.
        let least = VIDEO[usize::from(!g.small)];
        let need = rows_height(g.lanes, least, g.lines()) - GAP;
        let video = (least + rows.height() - need).clamp(least, VIDEO[2]);
        let over = (need - rows.height()).max(0.0);

        let back = ui.interact(field, id("back"), Sense::click_and_drag());
        if self.pull.is_none() {
            self.scroll(ui, &back, all, line, over, g);
        }
        self.down = self.down.clamp(0.0, over);
        let mut top = rows.top() - self.down;
        let placed: Vec<(Lane, Rect)> = g.lanes.iter().map(|l| {
            let r = Rect::from_x_y_ranges(field.x_range(), top..=top + l.height(video, g.lines()));
            top = r.bottom() + GAP;
            (*l, r)
        }).collect();
        let row = |lane: Lane| placed.iter().find(|l| l.0 == lane).map_or(Rect::NOTHING, |l| l.1);

        let whole = g.cuts.length();
        let s = match &self.pull {
            Some(p) => {
                let still = if p.start { g.cuts.place(p.clip).end } else { g.cuts.place(p.clip).start };
                Scale { line, left: still as f64 / 1e9 - f64::from(p.fixed / p.scale), k: p.scale }
            }
            None => Scale { line, left: self.left, k: line.width() * self.zoom / (whole as f32 / 1e9) },
        };
        let n = Now { g, s, snapping: snaps(ui.ctx()) };
        if ui.input(|i| i.key_pressed(egui::Key::Tab) || i.pointer.any_pressed()) || self.chosen.len() != 1 {
            self.follow = false;
        }

        let mut left = within(ui, rows.with_max_x(field.left()));
        if g.frozen {
            left.disable();
        }
        let mut act = heads::show(&mut left, g, &placed, &mut self.strip);
        act = heads::markers(ui, g, all.intersect(Rect::everything_left_of(field.left()).with_max_y(rows.top()))).or(act);
        ui.painter().vline(field.left() - 0.5, all.y_range(), Stroke::new(1.0, colors().line));
        let area = rows.with_min_x(field.left());
        let mut body = within(ui, area);
        let body = &mut body;
        for (lane, r) in placed.iter().filter(|l| l.0 != Lane::Video) {
            let ground = Rect::from_x_y_ranges(r.left() + 2.0..=line.right() + 4.0, r.y_range());
            body.painter().rect_filled(ground, 7.0, colors().row);
            // A8. Without a microphone, only what was spoken afterwards is there.
            if lane.is_sound() && *lane != Lane::Music && (*lane != Lane::Microphone || g.said.recorded) {
                bars::sound(body, *lane, *r, &n);
            }
        }
        // R17. A video of another program has a row of its own for its sound.
        let voice = row(if g.lanes.contains(&Lane::Own) { Lane::Own } else { Lane::Microphone });
        // The rest is pulled over what is behind it, so it gets the mouse first.
        let mut band = None;
        let keys = keys_held(ui.ctx());
        let more = !g.frozen && (keys.command || keys.shift);
        // A free place below the video begins a box, and with Ctrl or Shift
        // every place does. The rest moves the white line.
        if back.drag_started()
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
            && (more || !g.frozen && from.y > row(Lane::Video).bottom() && !row(Lane::Camera).contains(from))
        {
            self.band = Some(Band { t: n.s.t(from.x), y: from.y - rows.top() + self.down, before: if more { self.chosen.clone() } else { Chosen::default() } });
        }
        if let (Some(b), Some(at)) = (&self.band, back.interact_pointer_pos()) {
            let box_ = Rect::from_two_pos(pos2(n.s.x(b.t), rows.top() - self.down + b.y), at);
            self.chosen = b.before.clone();
            let flags = Rect::from_x_y_ranges(field.x_range(), all.top()..=rows.top());
            for (row, like) in [(flags, Thing::Marker(0)), (row(Lane::Video), Thing::Clip(0)), (row(Lane::Zoom), Thing::Zoom(0)), (row(Lane::Notes), Thing::Note(0)), (row(Lane::Items), Thing::Item(0)), (row(Lane::Keys), Thing::Key(0)), (row(Lane::Camera), Thing::Part(0)), (voice, Thing::Take(0))] {
                let locked = like.lane().is_some_and(|l| g.locked(l));
                // A flag stands to the right of its moment.
                let wide = if row == flags { ruler::FLAG } else { 0.0 };
                let touched = |r: &Range<i64>| n.s.x(r.start) <= box_.right() && n.s.x(r.end) + wide >= box_.left();
                if !locked && row.is_positive() && row.y_range().intersects(box_.y_range()) {
                    self.chosen.add(g.row(like).into_iter().filter(|t| touched(&t.1)).map(|t| t.0));
                }
            }
            band = Some(box_.intersect(field));
        } else if let Some(at) = back.interact_pointer_pos().filter(|_| back.dragged() || back.clicked() && !more) {
            let t = n.moment(at);
            act = Some(Act::To(t, back.dragged()));
            if back.clicked() {
                self.chosen.clear();
                if placed.iter().any(|(l, r)| l.is_sound() && r.contains(at)) {
                    act = Some(Act::Sound(t));
                }
            }
        }
        if back.drag_stopped() && self.band.is_none() {
            // The last movement can come together with letting go.
            act = Some(Act::To(back.interact_pointer_pos().map_or(g.now, |at| n.moment(at)), false));
        }
        if !back.dragged() {
            self.band = None;
        }
        act = self.video(body, row(Lane::Video), &n).or(act);
        act = self.zooms(body, row(Lane::Zoom), &n).or(act);
        for lane in [Lane::Notes, Lane::Items].into_iter().filter(|l| g.lanes.contains(l)) {
            act = self.stack(body, lane, row(lane), &n).or(act);
        }
        if g.lanes.contains(&Lane::Keys) {
            act = self.shortcuts(body, row(Lane::Keys), &n).or(act);
        }
        if let Some(song) = &g.song {
            act = self.song(body, row(Lane::Music), &n, song).or(act);
        }
        if let Some(track) = &g.camera {
            act = self.parts(body, row(Lane::Camera), &n, track).or(act);
        }
        // E20. Under a title card, everything waits. Only the music goes on.
        let end = if g.lanes.contains(&Lane::Music) { row(Lane::Music).top() } else { top };
        for i in (0..g.cuts.clips().len()).filter(|i| g.cuts.clips()[*i].is_card()) {
            let place = g.cuts.place(i);
            let below = Rect::from_x_y_ranges(n.s.x(place.start)..=n.s.x(place.end), row(Lane::Video).bottom() + GAP..=end - GAP);
            body.painter().rect_filled(below, 0.0, colors().panel.gamma_multiply(0.72));
        }
        // A8. But what someone says goes on there too.
        if voice.is_positive() {
            act = self.takes(body, voice, &n).or(act);
            if let Some(plan) = &g.said.plan {
                act = self.plan(body, voice, &n, plan).or(act);
            }
        }

        let mut front = within(ui, field.with_max_y(rows.bottom()));
        let flags = ruler::places(&front, field, &n);
        ruler::numbers(&front, field, &n, &flags);
        ruler::white_line(&front, field, rows.bottom(), n.s.x(g.now));
        act = self.flags(&mut front, row(Lane::Video), &n, &flags).or(act);
        self.bars(ui, line, rows, over, whole);
        self.under_mouse(ui, &back, &n, field.with_max_y(row(Lane::Video).bottom().min(rows.bottom())));
        if let Some(b) = band {
            ui.painter().rect(b, 3.0, colors().accent.gamma_multiply(0.12), Stroke::new(1.0, colors().accent.gamma_multiply(0.8)), StrokeKind::Inside);
        }
        self.last = g.now;
        act
    }

    /// The wheel moves along, and with Ctrl it zooms. Over the heads, and while
    /// the whole video shows, it scrolls the rows. Playing turns the page.
    fn scroll(&mut self, ui: &Ui, back: &Response, all: Rect, line: Rect, over: f32, g: &Given) {
        let whole = g.cuts.length();
        let seconds = whole as f64 / 1e9;
        self.keep(whole);
        if ui.rect_contains_pointer(all) {
            let (wheel, zoom, at) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos().unwrap_or_default()));
            if zoom != 1.0 {
                self.zoom_to(self.zoom * zoom, f64::from(((at.x - line.left()) / line.width()).clamp(0.0, 1.0)), whole);
            }
            let along = wheel.x.abs() > wheel.y.abs();
            if !along && over > 0.0 && (at.x < line.left() || self.zoom <= 1.001) {
                self.down -= wheel.y;
            } else {
                self.left -= f64::from(if along { wheel.x } else { wheel.y } / line.width()) * seconds / f64::from(self.zoom);
            }
        }
        let shown = seconds / f64::from(self.zoom);
        let now = g.now as f64 / 1e9;
        if g.now != self.last && !(self.left..=self.left + shown).contains(&now) {
            self.left = if g.playing { now - shown * 0.05 } else { now - shown * 0.5 };
        }
        // Pulling the white line to a side goes on there.
        if back.dragged()
            && let Some(at) = back.interact_pointer_pos()
        {
            let past = (at.x - line.right()).max(0.0) - (line.left() - at.x).max(0.0);
            self.left += f64::from(past / line.width()) * shown * 0.1;
            if past != 0.0 {
                ui.ctx().request_repaint();
            }
        }
        self.keep(whole);
    }

    /// One moves along a video that is larger than the row, the other one down
    /// to rows that have no room.
    fn bars(&mut self, ui: &Ui, line: Rect, rows: Rect, over: f32, whole: i64) {
        let look = |r: &Response| if r.hovered() || r.dragged() { colors().dim } else { colors().track };
        let bar = |body: Rect, name: &str| {
            let r = ui.interact(body.expand(4.0), id(name), Sense::drag());
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, name));
            ui.painter().rect_filled(body, 2.0, look(&r));
            r.drag_delta()
        };
        if self.zoom > 1.001 && self.pull.is_none() {
            let seconds = whole as f64 / 1e9;
            let width = (line.width() / self.zoom).max(24.0);
            let k = (line.width() - width) / (seconds - seconds / f64::from(self.zoom)) as f32;
            let body = Rect::from_min_size(pos2(line.left() + self.left as f32 * k, rows.bottom() + 3.0), vec2(width, 4.0));
            let by = bar(body, w().move_along).x;
            if by != 0.0 {
                self.left += f64::from(by / k);
                self.keep(whole);
            }
        }
        if over > 0.0 {
            let height = (rows.height() * rows.height() / (rows.height() + over)).max(20.0);
            let k = (rows.height() - height) / over;
            let body = Rect::from_min_size(pos2(rows.right() - 9.0, rows.top() + self.down * k), vec2(4.0, height));
            self.down = (self.down + bar(body, w().move_down).y / k).clamp(0.0, over);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::View;

    const S: i64 = 1_000_000_000;

    #[test]
    fn times_are_easy_to_read() {
        assert_eq!([clock(83_450_000_000), clock(2_499_999_999), clock(-5)], ["1:23.4", "0:02.4", "0:00.0"]);
        assert_eq!([length(8_140_000_000), length(59_990_000_000), length(125 * S)], ["8.1 s", "1:00", "2:05"]);
        assert_eq!([times(1.0), times(1.25), times(0.5), times(8.0)], ["1×", "1.25×", "0.5×", "8×"]);
    }

    #[test]
    fn e6_zooming_keeps_the_place_under_the_mouse() {
        let mut t = Timeline::default();
        t.zoom_to(10.0, 0.25, 100 * S);
        assert!((t.left - 22.5).abs() < 1e-6 && t.zoom == 10.0);
        t.zoom_to(9999.0, 0.0, 100 * S);
        assert_eq!(t.zoom, 50.0, "two seconds are the closest look");
        // Never past an end.
        t.left = 99.9;
        t.keep(100 * S);
        assert!((t.left - 98.0).abs() < 1e-6);
        t.set_closeness(0.0, 100 * S, 0);
        assert_eq!((t.zoom, t.left, t.closeness(100 * S)), (1.0, 0.0, 0.0));
        // Both directions of the slider agree.
        for v in [0.1, 0.5, 1.0] {
            t.set_closeness(v, 1800 * S, 700 * S);
            assert!((t.closeness(1800 * S) - v).abs() < 1e-4);
        }
        // A cut made the video too short for that.
        t.keep(S);
        assert_eq!((t.zoom, t.left), (1.0, 0.0));
    }

    #[test]
    fn l5_a_cut_in_the_video_does_not_divide_the_camera() {
        use swoomo_project::{Clip, Title};
        let parts = [(0, View::Small), (5, View::Full), (8, View::Full)].map(|v| CameraPart::new(v.0 * S, v.1));
        let list = |cuts: &Cuts| spans(&parts, cuts).into_iter().map(|(i, r)| (i, r.start / S, r.end / S)).collect::<Vec<_>>();
        assert_eq!(list(&Cuts::new(&[], 10 * S)), [(0, 0, 5), (1, 5, 8), (2, 8, 10)]);
        let clip = |a: i64, b: i64, speed| Clip::new(a * S, b * S, speed);
        let mut cuts = Cuts::new(&[clip(0, 2, 1.0), clip(3, 5, 2.0), clip(8, 10, 1.0)], 10 * S);
        assert_eq!(list(&cuts), [(0, 0, 3), (2, 3, 5)]);
        // E20. Neither does a title card, but one between two parts belongs to none.
        cuts.add_title(3 * S, Title::default());
        assert_eq!(list(&cuts), [(0, 0, 3), (2, 6, 8)]);
        cuts.add_title(S, Title::default());
        assert_eq!(list(&cuts), [(0, 0, 6), (2, 9, 11)]);
    }

    #[test]
    fn e6_it_snaps_only_to_what_is_near() {
        let s = Scale { line: Rect::from_min_size(pos2(14.0, 0.0), vec2(1000.0, 10.0)), left: 5.0, k: 100.0 };
        assert_eq!((s.x(6 * S), s.t(114.0)), (114.0, 6 * S));
        assert_eq!(snap(&s, 6 * S, [5 * S, 6 * S + S / 20, 9 * S].into_iter()), Some(6 * S + S / 20));
        assert_eq!(snap(&s, 6 * S, [5 * S, 6 * S + S / 10].into_iter()), None);
    }

    #[test]
    fn u1_only_rows_with_something_in_them_show() {
        assert_eq!(lanes(false, false, false, false, false, false, false), [Lane::Video, Lane::Zoom]);
        assert_eq!(lanes(false, false, false, false, true, false, true), [Lane::Video, Lane::Zoom, Lane::Own]);
        let all = lanes(true, true, true, true, true, true, false);
        assert_eq!(all, [Lane::Video, Lane::Zoom, Lane::Notes, Lane::Items, Lane::Keys, Lane::Camera, Lane::Microphone, Lane::Sound]);
        // Every one of them can be hidden and locked by itself.
        for l in all {
            let mut rows = Rows::default();
            *l.of_mut(&mut rows) = Row { hidden: true, locked: true };
            let on = [Lane::Video, Lane::Zoom, Lane::Notes, Lane::Items, Lane::Keys, Lane::Camera, Lane::Microphone, Lane::Sound].into_iter().filter(|o| o.of(&rows).locked).collect::<Vec<_>>();
            assert_eq!(on, [l]);
        }
        let [least, usual, most] = heights(&lanes(true, true, true, true, true, true, false), (1, 1), false);
        assert!(least < usual && usual < most && usual < 320.0, "{least} {usual} {most}");
    }
}
