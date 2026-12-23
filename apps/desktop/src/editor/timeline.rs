//! E6. The video as a row of segments, with its markers above and its zooms
//! below. Everything here counts in video time, where cuts have closed up.

use super::camera;
use super::chosen::{Chosen, Thing};
use super::zoom::{self, Change, Zooms};
use crate::theme::{ACCENT, BG, DIM, HOVER, Icon, LINE, RAISED, TEXT, YELLOW, icon, named, pulled, strong};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::ops::Range;
use swoomo_project::{CameraLook, CameraPart, Cuts, Marker, View, ZoomPart};

const NUMBERS: f32 = 15.0;
const FLAGS: f32 = 16.0;
const CLIPS: f32 = 46.0;
const JOINS: f32 = 18.0;
const ZOOMS: f32 = 26.0;
const BAR: f32 = 10.0;
const PARTS: f32 = 32.0;
const HEIGHT: f32 = NUMBERS + FLAGS + CLIPS + JOINS + ZOOMS + BAR;
/// The camera's own colour.
const FILM: Color32 = Color32::from_rgb(84, 150, 206);
/// Free space at both sides, for the grips at the very ends.
const SIDE: f32 = 14.0;
/// How near something must be to snap to it.
const SNAP: f32 = 7.0;
/// How wide the flag of a marker is without a name.
const FLAG: f32 = 11.0;
/// The closest look: this many seconds fill the row.
const CLOSEST: f32 = 2.0;

/// The two rows that can be cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Strip {
    #[default]
    Screen,
    Camera,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Show this moment. The flag is set while the mouse is still down.
    To(i64, bool),
    CutAt(Strip, i64),
    /// Move an end of a segment to this moment of the recording.
    Edge { clip: usize, start: bool, to: i64 },
    BringBack(usize),
    /// Move a marker to this moment of the recording.
    Marker(usize, i64),
    /// Move the start of a camera part to this moment of the recording.
    /// `before` is the part that shows before it.
    Part { before: usize, i: usize, to: i64 },
    /// What a camera part shows.
    Show(usize, View),
    /// Z3. A new zoom at this moment of the video.
    AddZoom(i64),
    /// All zooms, after a change. The one with this number starts at another
    /// moment, so the camera looks for the pointer there.
    Zooms(Vec<ZoomPart>, Option<usize>),
    /// Delete what is chosen.
    Delete,
}

/// How high the timeline is.
pub fn height(camera: bool) -> f32 {
    if camera { HEIGHT + PARTS } else { HEIGHT }
}

/// L5. The camera's parts, in recording time, and where it was on.
pub struct Track<'a> {
    pub parts: &'a [CameraPart],
    pub filmed: &'a [Range<i64>],
}

pub struct Given<'a> {
    pub cuts: &'a Cuts,
    pub now: i64,
    pub playing: bool,
    pub zooms: &'a Zooms,
    /// Z2. The spot in the middle of the picture, and how close it is.
    pub looks_at: Option<((f32, f32), f32)>,
    /// In recording time.
    pub clicks: &'a [i64],
    pub markers: &'a [Marker],
    pub camera: Option<Track<'a>>,
}

impl Given<'_> {
    fn parts(&self) -> &[CameraPart] {
        self.camera.as_ref().map_or(&[], |c| c.parts)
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
pub fn in_row(like: Thing, cuts: &Cuts, zooms: &Zooms, markers: &[Marker], parts: &[CameraPart]) -> Vec<(Thing, Range<i64>)> {
    match like {
        Thing::Clip(_) => (0..cuts.clips().len()).map(|i| (Thing::Clip(i), cuts.place(i))).collect(),
        Thing::Marker(_) => markers.iter().enumerate().filter_map(|(i, m)| cuts.video(m.t).map(|t| (Thing::Marker(i), t..t))).collect(),
        Thing::Part(_) => spans(parts, cuts).into_iter().map(|(i, r)| (Thing::Part(i), r)).collect(),
        Thing::Zoom(_) => zooms.shown.iter().map(|(i, r)| (Thing::Zoom(*i), r.clone())).collect(),
    }
}

/// E17. A box that is pulled over things to choose them.
struct Band {
    /// The moment and the height where it began.
    t: i64,
    y: f32,
    /// What was chosen before, if it stays chosen.
    before: Chosen,
}

/// The end of a segment that is being pulled. Meanwhile nothing is rescaled,
/// and its other end stays where it is.
struct Pull {
    clip: usize,
    start: bool,
    /// Screen position of the end that stays, from the left side of the row.
    fixed: f32,
    /// Pixels for each second.
    scale: f32,
}

pub struct Timeline {
    pub chosen: Chosen,
    pub scissors: bool,
    /// The strip that was clicked last. C cuts it.
    pub strip: Strip,
    /// A small menu shows above the camera part or zoom that is chosen.
    pub menu: bool,
    /// 1.0 shows the whole video.
    zoom: f32,
    /// The moment at the left side, in seconds.
    left: f64,
    pull: Option<Pull>,
    band: Option<Band>,
    /// All zooms as they were when one of them was taken.
    held: Option<Zooms>,
    /// Where the white line was in the last picture.
    last: i64,
}

impl Default for Timeline {
    fn default() -> Self {
        Self { chosen: Chosen::default(), scissors: false, strip: Strip::Screen, menu: false, zoom: 1.0, left: 0.0, pull: None, band: None, held: None, last: 0 }
    }
}

/// Seconds between two numbers on the ruler.
fn step(seconds: f32, width: f32) -> f32 {
    let steps = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0];
    steps.into_iter().find(|s| s / seconds.max(0.01) * width >= 64.0).unwrap_or(7200.0)
}

pub fn clock(ns: i64) -> String {
    let tenths = ns.max(0) / 100_000_000;
    format!("{:02}:{:02}.{}", tenths / 600, tenths / 10 % 60, tenths % 10)
}

/// "8.1 s" or "2:05"
pub fn length(ns: i64) -> String {
    let s = ns as f64 / 1e9;
    if s < 59.95 { format!("{s:.1} s") } else { let s = s.round() as i64; format!("{}:{:02}", s / 60, s % 60) }
}

pub fn times(speed: f32) -> String {
    let s = format!("{speed:.2}");
    format!("{}×", s.trim_end_matches('0').trim_end_matches('.'))
}

/// Between seconds and pixels.
#[derive(Clone, Copy)]
struct Scale {
    row: Rect,
    left: f64,
    /// Pixels for each second.
    k: f32,
}

impl Scale {
    fn x(&self, t: i64) -> f32 {
        self.row.left() + ((t as f64 / 1e9 - self.left) * f64::from(self.k)) as f32
    }

    fn t(&self, x: f32) -> i64 {
        ((f64::from(x - self.row.left()) / f64::from(self.k) + self.left) * 1e9) as i64
    }
}

/// The place in `to` that is near enough to `t` to snap to.
fn snap(s: &Scale, t: i64, to: impl Iterator<Item = i64>) -> Option<i64> {
    to.map(|m| ((s.x(m) - s.x(t)).abs(), m)).filter(|v| v.0 <= SNAP).min_by(|a, b| a.0.total_cmp(&b.0)).map(|v| v.1)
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

    /// Puts the scissors away and chooses nothing.
    pub fn leave(&mut self) {
        (self.scissors, self.menu) = (false, false);
        self.chosen.clear();
    }

    /// E17. After a click on something. With Ctrl or Shift it joins what is
    /// chosen, and nothing else happens. Returns whether it was a plain click.
    fn choose(&mut self, ui: &Ui, g: &Given, t: Thing) -> bool {
        let keys = ui.input(|i| i.modifiers);
        self.menu = false;
        if keys.command {
            self.chosen.toggle(t);
        } else if keys.shift {
            let row = in_row(t, g.cuts, g.zooms, g.markers, g.parts());
            self.chosen.reach(t, &row.into_iter().map(|r| r.0).collect::<Vec<_>>());
        } else {
            self.chosen.set(t);
            return true;
        }
        false
    }

    pub fn show(&mut self, ui: &mut Ui, g: &Given) -> Option<Act> {
        let (all, back) = ui.allocate_exact_size(vec2(ui.available_width(), height(g.camera.is_some())), Sense::click_and_drag());
        let line = all.shrink2(vec2(SIDE, 0.0));
        let whole = g.cuts.length();
        if self.pull.is_none() {
            self.scroll(ui, &back, line, g);
        }
        let scale = match &self.pull {
            Some(p) => {
                let still = if p.start { g.cuts.place(p.clip).end } else { g.cuts.place(p.clip).start };
                Scale { row: line, left: still as f64 / 1e9 - f64::from(p.fixed / p.scale), k: p.scale }
            }
            None => Scale { row: line, left: self.left, k: line.width() * self.zoom / (whole as f32 / 1e9) },
        };
        let s = &scale;
        let mut p = ui.painter().clone();
        p.set_clip_rect(p.clip_rect().intersect(all));
        let row = |top: f32, height: f32| Rect::from_min_size(pos2(all.left(), all.top() + top), vec2(all.width(), height));
        let (flags, clips) = (row(NUMBERS, FLAGS), row(NUMBERS + FLAGS, CLIPS));
        let (joins, zooms) = (row(NUMBERS + FLAGS + CLIPS, JOINS), row(NUMBERS + FLAGS + CLIPS + JOINS, ZOOMS));
        let parts = row(HEIGHT - BAR, if g.camera.is_some() { PARTS } else { 0.0 });
        let mut act = None;

        self.ruler(&p, all, s, whole);
        // The rest is pulled over the ruler, so it gets the mouse first.
        let seek = |at: Pos2, snapping: bool| {
            let t = s.t(at.x).clamp(0, whole);
            let to = (0..=g.cuts.clips().len()).map(|i| if i == 0 { 0 } else { g.cuts.place(i - 1).end }).chain(g.markers.iter().filter_map(|m| g.cuts.video(m.t))).chain(g.camera.iter().flat_map(|c| c.parts).filter_map(|v| g.cuts.video(v.start)));
            if snapping { snap(s, t, to).unwrap_or(t) } else { t }
        };
        let snapping = !ui.input(|i| i.modifiers.alt);
        let over = ui.input(|i| i.pointer.hover_pos()).filter(|at| (clips.contains(*at) || parts.contains(*at)) && back.contains_pointer());
        let more = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        let mut band = None;
        if !self.scissors {
            // A free place between the strips begins a box, and with Ctrl or
            // Shift every place does. The rest moves the white line.
            if back.drag_started()
                && let Some(from) = ui.input(|i| i.pointer.press_origin())
                && (more || [flags, joins, zooms].iter().any(|r| r.contains(from)))
            {
                self.menu = false;
                self.band = Some(Band { t: s.t(from.x), y: from.y - all.top(), before: if more { self.chosen.clone() } else { Chosen::default() } });
            }
            if let (Some(b), Some(at)) = (&self.band, back.interact_pointer_pos()) {
                let area = Rect::from_two_pos(pos2(s.x(b.t), all.top() + b.y), at);
                self.chosen = b.before.clone();
                for (row, like) in [(flags, Thing::Marker(0)), (clips, Thing::Clip(0)), (zooms, Thing::Zoom(0)), (parts, Thing::Part(0))] {
                    // A flag stands to the right of its moment.
                    let wide = if row == flags { FLAG } else { 0.0 };
                    let touched = |r: &Range<i64>| s.x(r.start) <= area.right() && s.x(r.end) + wide >= area.left();
                    if row.y_range().intersects(area.y_range()) {
                        self.chosen.add(in_row(like, g.cuts, g.zooms, g.markers, g.parts()).into_iter().filter(|t| touched(&t.1)).map(|t| t.0));
                    }
                }
                band = Some(area.intersect(all));
            } else if let Some(at) = back.interact_pointer_pos().filter(|_| back.dragged() || back.clicked() && !more) {
                if back.clicked() {
                    self.chosen.clear();
                }
                self.menu = false;
                act = Some(Act::To(seek(at, snapping), back.dragged()));
            }
            if back.drag_stopped() && self.band.is_none() {
                act = Some(Act::To(g.now, false));
            }
            if !back.dragged() {
                self.band = None;
            }
        }
        act = self.clips(ui, &p, clips, s, g).map(|at| Act::To(seek(at, snapping), false)).or(act);
        act = self.zooms(ui, &p, zooms, s, g, snapping).map(|a| match a {
            Ok(at) => Act::To(seek(at, snapping), false),
            Err(a) => a,
        }).or(act);
        if let Some(track) = &g.camera {
            act = self.parts(ui, &p, parts, s, g, track, snapping).map(|a| match a {
                Ok(at) => Act::To(seek(at, snapping), false),
                Err(a) => a,
            }).or(act);
        }
        if !self.scissors {
            act = self.grips(ui, &p, clips, s, g).or(act);
        }
        // Behind the numbers and flags, or it would hide them.
        let head = s.x(g.now);
        p.vline(head, all.top() + 6.0..=zooms.bottom().max(parts.bottom()), Stroke::new(2.0, Color32::WHITE));
        p.circle_filled(pos2(head, all.top() + 7.0), 5.0, Color32::WHITE);
        act = self.joins(ui, &p, joins, clips, s, g).map(Act::BringBack).or(act);
        act = self.flags(ui, &p, flags, clips, s, g, snapping).or(act);

        if self.scissors
            && let Some(at) = over
        {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            let (strip, cut) = if parts.contains(at) { (Strip::Camera, parts) } else { (Strip::Screen, clips) };
            let mut to = (g.markers.iter().filter_map(|m| g.cuts.video(m.t))).chain([g.now]).chain((1..g.cuts.clips().len()).filter(|_| strip == Strip::Camera).map(|i| g.cuts.place(i).start));
            let t = s.t(at.x).clamp(0, whole);
            let t = if snapping { snap(s, t, &mut to).unwrap_or(t) } else { t };
            let x = s.x(t);
            p.vline(x, cut.top() - 3.0..=cut.bottom() + 3.0, Stroke::new(1.5, ACCENT));
            let sign = Rect::from_center_size(pos2(x, cut.top() - 11.0), vec2(70.0, 18.0));
            p.rect_filled(sign, 6.0, ACCENT);
            icon(&p, Icon::Scissors, sign.left_center() + vec2(12.0, 0.0), 12.0, BG);
            p.text(sign.right_center() - vec2(7.0, 0.0), Align2::RIGHT_CENTER, clock(t), FontId::proportional(11.0), BG);
            if ui.input(|i| i.pointer.primary_clicked()) {
                self.strip = strip;
                act = Some(Act::CutAt(strip, t));
            }
        }
        // C cuts this one.
        if g.camera.is_some() {
            let r = if self.strip == Strip::Camera { parts } else { clips };
            p.rect_filled(Rect::from_x_y_ranges(all.left()..=all.left() + 3.0, r.y_range().shrink(3.0)), 1.5, ACCENT);
        }
        self.bar(ui, &p, row(all.height() - BAR, BAR).shrink2(vec2(SIDE, 0.0)), whole);
        if let Some(b) = band {
            p.rect(b, 3.0, ACCENT.gamma_multiply(0.12), Stroke::new(1.0, ACCENT.gamma_multiply(0.8)), StrokeKind::Inside);
        }
        self.last = g.now;
        act
    }

    /// The wheel moves along, and with Ctrl it zooms. Playing turns the page.
    fn scroll(&mut self, ui: &Ui, back: &Response, line: Rect, g: &Given) {
        let whole = g.cuts.length();
        let seconds = whole as f64 / 1e9;
        self.keep(whole);
        if back.contains_pointer() {
            let (wheel, zoom, at) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.pointer.hover_pos()));
            if zoom != 1.0
                && let Some(at) = at
            {
                self.zoom_to(self.zoom * zoom, f64::from(((at.x - line.left()) / line.width()).clamp(0.0, 1.0)), whole);
            }
            let by = if wheel.x.abs() > wheel.y.abs() { wheel.x } else { wheel.y };
            self.left -= f64::from(by / line.width()) * seconds / f64::from(self.zoom);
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

    fn ruler(&self, p: &egui::Painter, all: Rect, s: &Scale, whole: i64) {
        let seconds = whole as f32 / 1e9;
        let step = step(s.row.width() / s.k, s.row.width());
        let first = (s.left / f64::from(step)).floor().max(0.0) as u32;
        for n in first..=(seconds / step) as u32 {
            let at = n as f32 * step;
            let x = s.x((f64::from(n) * f64::from(step) * 1e9) as i64);
            if x + 30.0 > all.right() {
                break;
            }
            p.vline(x, all.top() + NUMBERS - 4.0..=all.top() + NUMBERS + 1.0, Stroke::new(1.0, LINE));
            let text = if step < 1.0 { format!("{}:{:04.1}", at as u32 / 60, at % 60.0) } else { format!("{}:{:02}", at as u32 / 60, at as u32 % 60) };
            p.text(pos2(x + 4.0, all.top()), Align2::LEFT_TOP, text, FontId::proportional(10.5), DIM);
        }
    }

    /// Returns where a segment was clicked.
    fn clips(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, s: &Scale, g: &Given) -> Option<Pos2> {
        let mut clicked = None;
        let several = g.cuts.clips().len() > 1;
        for (i, c) in g.cuts.clips().iter().enumerate() {
            let place = g.cuts.place(i);
            let body = Rect::from_x_y_ranges(s.x(place.start)..=s.x(place.end), row.y_range());
            if body.right() < row.left() || body.left() > row.right() {
                continue;
            }
            let body = if several { body.shrink2(vec2(1.0_f32.min(body.width() / 4.0), 0.0)) } else { body };
            let chosen = self.chosen.has(Thing::Clip(i));
            let text = format!("Segment {} of {}, {}, {} speed", i + 1, g.cuts.clips().len(), length(c.length()), times(c.speed));
            let mut hover = false;
            if !self.scissors {
                let r = ui.interact(body.intersect(row), ui.scope_id().with(("clip", i)), Sense::click());
                named(&r, &text, Some(chosen));
                hover = r.hovered();
                if r.clicked() {
                    self.strip = Strip::Screen;
                    if self.choose(ui, g, Thing::Clip(i)) {
                        clicked = Some(r.interact_pointer_pos().unwrap_or(body.center()));
                    }
                }
            }
            let fast = c.speed != 1.0;
            let fill = if fast { Color32::from_rgb(66, 60, 88) } else { Color32::from_rgb(58, 62, 72) };
            p.rect_filled(body, 7.0, if hover || chosen { fill.lerp_to_gamma(Color32::WHITE, 0.08) } else { fill });
            // Clicks, as far as single ones can be seen.
            let mut free = f32::MIN;
            let from = g.clicks.partition_point(|t| *t < c.start);
            for t in g.clicks[from..].iter().take_while(|t| **t < c.end) {
                let x = s.x(g.cuts.video_in(i, *t));
                if x > free && row.x_range().contains(x) {
                    p.circle_filled(pos2(x, row.bottom() - 8.0), 1.8, TEXT.gamma_multiply(0.75));
                    free = x + 4.0;
                }
            }
            if chosen {
                p.rect_stroke(body, 7.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
            }
            // The numbers stay in view while a part of the segment does.
            let seen = body.intersect(s.row);
            let galley = |t: String| p.layout_no_wrap(t, strong(12.0), TEXT);
            let (long, short) = (galley(if fast { format!("{} · {}", length(c.length()), times(c.speed)) } else { length(c.length()) }), galley(times(c.speed)));
            let fits = |g: &egui::Galley| g.size().x + 18.0 < seen.width();
            if let Some(g) = Some(long).filter(|g| fits(g)).or(Some(short).filter(|g| fast && fits(g))) {
                p.galley(pos2(seen.left() + 10.0, row.top() + 9.0), g, TEXT);
            }
        }
        clicked
    }

    /// The ends of the segments. They show under the mouse and on the chosen
    /// ones, and always at both ends of the video.
    fn grips(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, s: &Scale, g: &Given) -> Option<Act> {
        let mut act = None;
        let mut held = false;
        let last = g.cuts.clips().len() - 1;
        for (i, c) in g.cuts.clips().iter().enumerate() {
            let place = g.cuts.place(i);
            let (a, b) = (s.x(place.start), s.x(place.end));
            for start in [true, false] {
                let at = if start { a } else { b };
                let outer = if start { i == 0 } else { i == last };
                // Inside the segment, or beside it at both ends of the video.
                let width = if outer { 12.0 } else { 9.0f32.min((b - a) / 3.0) };
                let side = if start == outer { -1.0 } else { 1.0 };
                let grip = Rect::from_center_size(pos2(at + side * width / 2.0, row.center().y), vec2(width, row.height()));
                if !row.expand(SIDE).intersects(grip) {
                    continue;
                }
                let r = ui.interact(grip.expand2(vec2(if outer { 4.0 } else { 0.0 }, 0.0)), ui.scope_id().with(("grip", i, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = format!("{} of segment {}", if start { "Start" } else { "End" }, i + 1);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                let busy = r.hovered() || r.dragged();
                if outer || busy || self.chosen.has(Thing::Clip(i)) {
                    p.rect_filled(grip.shrink2(vec2(0.0, if outer { 0.0 } else { 6.0 })), 4.0, if busy { ACCENT } else { ACCENT.gamma_multiply(0.75) });
                    p.vline(grip.center().x, grip.center().y - 6.0..=grip.center().y + 6.0, Stroke::new(1.5, BG));
                }
                if r.drag_started() {
                    self.pull = Some(Pull { clip: i, start, fixed: if start { b } else { a } - s.row.left(), scale: s.k });
                }
                held |= r.dragged();
                if let Some(Pos2 { x: edge, .. }) = pulled(&r, pos2(at, 0.0)) {
                    let away = |from: f32| (f64::from(from) / f64::from(s.k) * f64::from(c.speed) * 1e9) as i64;
                    let to = if start { c.end - away(b - edge) } else { c.start + away(edge - a) };
                    // Markers, and the edge of what is missing.
                    let near = away(SNAP);
                    let missing = if start { g.cuts.missing(i).start } else { g.cuts.missing(i + 1).end };
                    let goal = g.markers.iter().map(|m| m.t).chain([missing]).filter(|t| (t - to).abs() < near).min_by_key(|t| (t - to).abs());
                    act = Some(Act::Edge { clip: i, start, to: goal.unwrap_or(to) });
                }
            }
        }
        if !held && self.pull.take().is_some() {
            // From here on, the row follows its new length again.
            act = act.or(Some(Act::To(g.now, false)));
        }
        act
    }

    /// How much was cut out, under each join. A click brings it back.
    fn joins(&self, ui: &Ui, p: &egui::Painter, row: Rect, clips: Rect, s: &Scale, g: &Given) -> Option<usize> {
        let mut clicked = None;
        let mut free = f32::MIN;
        for i in 0..=g.cuts.clips().len() {
            let gap = g.cuts.missing(i);
            let missing = gap.end - gap.start;
            if missing < 50_000_000 {
                continue;
            }
            let x = s.x(if i == 0 { 0 } else { g.cuts.place(i - 1).end });
            if !clips.x_range().expand(2.0).contains(x) {
                continue;
            }
            let text = p.layout_no_wrap(format!("−{}", length(missing)), FontId::proportional(11.0), TEXT);
            let half = text.size().x / 2.0 + 7.0;
            let middle = x.clamp(row.left() + half, row.right() - half);
            // Joins very close to each other only get a dot.
            let small = middle - half < free;
            let chip = if small { Rect::from_center_size(pos2(x, row.center().y), vec2(10.0, 14.0)) } else { Rect::from_center_size(pos2(middle, row.center().y), vec2(half * 2.0, 15.0)) };
            // Closer still, and it would hide the number before it.
            if small && chip.left() < free {
                continue;
            }
            free = free.max(chip.right() + 3.0);
            let r = ui.interact(chip, ui.scope_id().with(("join", i)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let say = format!("{} was cut out here. Click to bring it back", length(missing));
            named(&r, &say, None);
            let on = r.hovered() || r.has_focus();
            if small {
                p.circle_filled(chip.center(), if on { 4.0 } else { 3.0 }, if on { ACCENT } else { DIM });
            } else {
                p.rect_filled(chip, 5.0, if on { HOVER } else { RAISED });
                let color = if on { ACCENT } else { DIM };
                p.galley_with_override_text_color(chip.center() - text.size() / 2.0, text, color);
            }
            if r.on_hover_text(say).clicked() {
                clicked = Some(i);
            }
        }
        clicked
    }

    #[allow(clippy::too_many_arguments)]
    fn flags(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, clips: Rect, s: &Scale, g: &Given, snapping: bool) -> Option<Act> {
        let mut act = None;
        let at: Vec<Option<(i64, f32)>> = g.markers.iter().map(|m| g.cuts.video(m.t).map(|t| (t, s.x(t)))).collect();
        for (i, m) in g.markers.iter().enumerate() {
            let Some((t, x)) = at[i] else { continue };
            let name = p.layout_no_wrap(m.name.chars().take(24).collect(), FontId::proportional(10.5), BG);
            let full = name.size().x + 10.0;
            // A name that would run into the next flag is left out.
            let room = at.iter().flatten().map(|a| a.1 - x).filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
            let named_here = !m.name.is_empty() && full + 2.0 < room;
            let width = if named_here { full } else { FLAG };
            let flag = Rect::from_min_size(pos2(x, row.top() + 1.0), vec2(width, 13.0));
            if !row.intersects(flag) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Marker(i));
            let r = ui.interact(flag.expand(2.0), ui.scope_id().with(("flag", i)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
            named(&r, &format!("Marker {} at {}", m.name, clock(t)), Some(chosen));
            let color = if chosen || r.hovered() || r.has_focus() { YELLOW } else { YELLOW.gamma_multiply(0.8) };
            p.vline(x, row.top() + 1.0..=clips.bottom(), Stroke::new(if chosen { 2.0 } else { 1.0 }, color));
            p.rect_filled(flag, egui::CornerRadius { nw: 0, sw: 0, ne: 3, se: 3 }, color);
            if named_here {
                p.galley(flag.left_center() + vec2(5.0, -name.size().y / 2.0), name, BG);
            }
            if r.drag_started() {
                self.chosen.set(Thing::Marker(i));
            }
            if r.drag_started() || r.clicked() && self.choose(ui, g, Thing::Marker(i)) {
                act = Some(Act::To(t, false));
            }
            if let Some(at) = pulled(&r, pos2(x, 0.0)) {
                let to = s.t(at.x).clamp(0, g.cuts.length() - 1);
                let to = if snapping { snap(s, to, std::iter::once(g.now)).unwrap_or(to) } else { to };
                act = Some(Act::Marker(i, g.cuts.recording(to)));
            }
        }
        act
    }

    /// Z3. The zooms. Returns where one was clicked, or a change.
    fn zooms(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, s: &Scale, g: &Given, snapping: bool) -> Option<Result<Pos2, Act>> {
        let line = row.shrink2(vec2(SIDE, 0.0));
        p.rect_filled(line, 6.0, RAISED.gamma_multiply(0.45));
        let whole = g.cuts.length();
        let block = |r: &Range<i64>| Rect::from_x_y_ranges(s.x(r.start)..=s.x(r.end), row.y_range()).shrink2(vec2(0.5, 2.0));
        let mut out = None;
        // A free place: a zoom can be added there.
        if !self.scissors {
            let r = ui.interact(line, ui.scope_id().with("zoom row"), Sense::click());
            named(&r, "Zooms. Click a free place to add one", None);
            if self.menu && matches!(self.chosen.only(), Some(Thing::Zoom(_))) {
                // The first click only closes the menu.
                if r.clicked() {
                    self.menu = false;
                    self.chosen.clear();
                }
            } else if let Some(at) = r.interact_pointer_pos().or(r.hover_pos()).filter(|_| r.hovered() && !ui.input(|i| i.modifiers.command || i.modifiers.shift || i.pointer.is_decidedly_dragging())) {
                let t = s.t(at.x).clamp(0, whole - 1);
                if let Some(new) = g.zooms.free(t, 0, whole) {
                    let b = block(&new);
                    p.rect(b, 5.0, ACCENT.gamma_multiply(0.12), Stroke::new(1.0, ACCENT.gamma_multiply(0.45)), StrokeKind::Inside);
                    icon(p, Icon::Plus, b.intersect(line).center(), 13.0, ACCENT);
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    if r.clicked() {
                        out = Some(Err(Act::AddZoom(t)));
                    }
                }
            }
        }
        let goals: Vec<i64> = (0..g.cuts.clips().len()).map(|i| g.cuts.place(i).start).chain(g.markers.iter().filter_map(|m| g.cuts.video(m.t))).chain([g.now, whole]).collect();
        let near = |t: i64| if snapping { snap(s, t, goals.iter().copied()) } else { None };
        let mut busy = false;
        for (n, (i, place)) in g.zooms.shown.iter().enumerate() {
            let (b, z) = (block(place), &g.zooms.all[*i]);
            if !b.intersects(row) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Zoom(*i));
            let mut lit = chosen;
            // What is pulled, and where to.
            let mut to = None;
            if !self.scissors {
                let r = ui.interact(b.intersect(row), ui.scope_id().with(("zoom", n)), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
                named(&r, &format!("Zoom {} from {}: {}", n + 1, clock(place.start), times((z.level * 10.0).round() / 10.0)), Some(chosen));
                lit |= r.hovered() || r.dragged() || r.has_focus();
                if r.clicked() {
                    let open = self.menu && self.chosen.only() == Some(Thing::Zoom(*i));
                    if self.choose(ui, g, Thing::Zoom(*i)) {
                        self.menu = !open;
                        out = Some(Ok(r.interact_pointer_pos().unwrap_or(b.center())));
                    }
                }
                if r.drag_started() {
                    self.held = Some(g.zooms.clone());
                }
                busy |= r.dragged();
                if let (Some(at), Some(held)) = (pulled(&r, pos2(s.x(place.start), 0.0)), &self.held) {
                    let (long, room) = (held.shown[n].1.end - held.shown[n].1.start, held.room(n, whole));
                    let t = s.t(at.x);
                    // Either end can snap, the nearer one wins.
                    let by = [near(t).map(|v| v - t), near(t + long).map(|v| v - t - long)].into_iter().flatten().min_by_key(|v| v.abs()).unwrap_or(0);
                    let start = (t + by).clamp(room.start, room.end - long);
                    to = Some((start..start + long, true));
                }
                let width = 9.0f32.min(b.width() / 4.0);
                for start in [true, false] {
                    let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
                    let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
                    if !row.intersects(grip) {
                        continue;
                    }
                    let r = ui.interact(grip, ui.scope_id().with(("zoom end", n, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                    let name = format!("{} of zoom {}", if start { "Start" } else { "End" }, n + 1);
                    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                    lit |= r.hovered() || r.dragged();
                    if r.drag_started() {
                        self.held = Some(g.zooms.clone());
                    }
                    busy |= r.dragged();
                    if let (Some(at), Some(held)) = (pulled(&r, pos2(s.x(if start { place.start } else { place.end }), 0.0)), &self.held) {
                        let (was, room, t) = (held.shown[n].1.clone(), held.room(n, whole), s.t(at.x));
                        let t = near(t).unwrap_or(t);
                        let least = ZoomPart::LEAST.min(was.end - was.start);
                        to = Some(if start { (t.clamp(room.start, was.end - least)..was.end, true) } else { (was.start..t.clamp(was.start + least, room.end), false) });
                    }
                }
            }
            if let (Some((to, starts)), Some(held)) = (to, &self.held) {
                let (all, now) = held.moved(n, &to, g.cuts);
                self.chosen.set(Thing::Zoom(now));
                self.menu = false;
                out = Some(Err(Act::Zooms(all, starts.then_some(now))));
            }
            p.rect(b, 5.0, ACCENT.gamma_multiply(if lit { 0.36 } else { 0.24 }), Stroke::new(1.0, ACCENT.gamma_multiply(0.7)), StrokeKind::Inside);
            if chosen {
                p.rect_stroke(b, 5.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
            }
            if lit && b.width() > 26.0 {
                for x in [b.left() + 4.5, b.right() - 4.5] {
                    p.vline(x, b.center().y - 4.0..=b.center().y + 4.0, Stroke::new(1.5, TEXT.gamma_multiply(0.8)));
                }
            }
            let seen = b.intersect(line);
            if seen.width() > 34.0 {
                let mut text = times((z.level * 10.0).round() / 10.0);
                if z.stay && seen.width() > 84.0 {
                    text += " · stays";
                }
                p.text(seen.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.5), TEXT);
            }
        }
        if !busy {
            self.held = None;
        }
        if g.zooms.shown.is_empty() {
            let hidden = !g.zooms.auto && g.zooms.all.iter().any(|z| z.auto);
            let text = if hidden { "The automatic zooms are off, Shift+Z brings them back. Click here to add your own" } else { "No zooms. Click here to add one" };
            p.text(line.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, text, FontId::proportional(11.5), DIM);
        }
        if self.menu
            && let Some(Thing::Zoom(i)) = self.chosen.only()
        {
            let place = g.zooms.place(i).map(|r| block(r).intersect(line)).filter(|r| r.width() > 0.0);
            match place.zip(g.zooms.all.get(i)) {
                Some((r, z)) => {
                    let (change, over) = zoom::menu(ui, r.center().x, row.top(), z);
                    let elsewhere = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !row.contains(at)));
                    if elsewhere && !over {
                        self.menu = false;
                    }
                    match change {
                        Some(Change::Delete) => out = Some(Err(Act::Delete)),
                        Some(Change::To(mut new)) => {
                            // It stays with what shows right now, if it is there.
                            if new.stay && !z.stay
                                && let Some((spot, level)) = g.looks_at
                                && level > z.level * 0.98
                                && g.zooms.at(g.now) == Some(i)
                            {
                                (new.x, new.y) = spot;
                            }
                            let mut all = g.zooms.all.clone();
                            all[i] = new;
                            out = Some(Err(Act::Zooms(all, (z.stay && !new.stay).then_some(i))));
                        }
                        None => {}
                    }
                }
                None => self.menu = false,
            }
        }
        out
    }

    /// L5. The camera's strip. Returns where a part was clicked, or a change.
    #[allow(clippy::too_many_arguments)]
    fn parts(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, s: &Scale, g: &Given, track: &Track, snapping: bool) -> Option<Result<Pos2, Act>> {
        let mut out = None;
        let line = row.shrink2(vec2(SIDE, 0.0));
        let all = spans(track.parts, g.cuts);
        for (i, span) in &all {
            let view = track.parts[*i].view;
            let block = Rect::from_x_y_ranges(s.x(span.start)..=s.x(span.end), row.y_range());
            let block = block.shrink2(vec2(1.0_f32.min(block.width() / 4.0), 2.0));
            if !block.intersects(row) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Part(*i));
            let mut hover = false;
            if !self.scissors {
                let r = ui.interact(block.intersect(row), ui.scope_id().with(("part", *i, span.start)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
                named(&r, &format!("Camera part {} from {}: {}", i + 1, clock(span.start), camera::name(view)), Some(chosen));
                hover = r.hovered();
                if r.clicked() {
                    self.strip = Strip::Camera;
                    let open = self.menu && self.chosen.only() == Some(Thing::Part(*i));
                    if self.choose(ui, g, Thing::Part(*i)) {
                        self.menu = !open;
                        out = Some(Ok(r.interact_pointer_pos().unwrap_or(block.center())));
                    }
                }
            }
            let hidden = view == View::Screen;
            let color = if hidden { DIM } else { FILM };
            let strength = if hidden { 0.05 } else { 0.3 } + if hover || chosen { 0.12 } else { 0.0 };
            p.rect(block, 7.0, color.gamma_multiply(strength), Stroke::new(1.0, color.gamma_multiply(if hidden { 0.4 } else { 0.8 })), StrokeKind::Inside);
            if chosen {
                p.rect_stroke(block, 7.0, Stroke::new(2.0, ACCENT), StrokeKind::Inside);
            }
            let seen = block.intersect(line);
            let ink = if hidden { DIM } else { TEXT };
            let text = p.layout_no_wrap(if hidden { "Camera hidden" } else { camera::name(view) }.into(), FontId::proportional(12.0), ink);
            let full = text.size().x + 30.0;
            if seen.width() > full + 14.0 {
                camera::pictogram(p, pos2(seen.center().x - full / 2.0 + 11.0, seen.center().y), view, ink);
                p.galley(pos2(seen.center().x - full / 2.0 + 30.0, seen.center().y - text.size().y / 2.0), text, ink);
            } else if seen.width() > 32.0 {
                camera::pictogram(p, seen.center(), view, ink);
            }
        }
        // Where the camera was not on, only the screen can show.
        for (c, clip) in g.cuts.clips().iter().enumerate() {
            let mut from = clip.start;
            let ends = track.filmed.iter().map(|f| (f.start, f.end)).chain([(clip.end, clip.end)]);
            for (a, b) in ends {
                let to = a.min(clip.end);
                if to > from {
                    let gap = Rect::from_x_y_ranges(s.x(g.cuts.video_in(c, from))..=s.x(g.cuts.video_in(c, to)), row.y_range()).shrink2(vec2(0.0, 2.0));
                    p.rect_filled(gap, 3.0, BG.gamma_multiply(0.85));
                    if gap.intersect(line).width() > 80.0 {
                        p.text(gap.intersect(line).center(), Align2::CENTER_CENTER, "No camera", FontId::proportional(11.0), DIM);
                    }
                }
                from = from.max(b);
            }
        }
        if self.scissors {
            return out;
        }
        // Closes when the mouse is pressed anywhere else, or when its part has
        // gone. A click on a part above has just opened it.
        if self.menu
            && let Some(Thing::Part(i)) = self.chosen.only()
        {
            let place = all.iter().filter(|a| a.0 == i).map(|a| Rect::from_x_y_ranges(s.x(a.1.start)..=s.x(a.1.end), row.y_range()).intersect(line)).find(|r| r.width() > 0.0);
            match place {
                Some(r) => {
                    let (view, over) = camera::menu(ui, r.center().x, row.top(), track.parts[i].view);
                    if let Some(v) = view {
                        out = Some(Err(Act::Show(i, v)));
                    }
                    let elsewhere = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !row.contains(at)));
                    if view.is_some() || (elsewhere && !over) {
                        self.menu = false;
                    }
                }
                None => self.menu = false,
            }
        }
        // The borders between them, above everything else.
        for (n, w) in all.windows(2).enumerate() {
            let (i, t) = (w[1].0, w[1].1.start);
            let x = s.x(t);
            // A border that was cut away is not at its own moment any more.
            if i == 0 || g.cuts.video(track.parts[i].start) != Some(t) || !row.x_range().contains(x) {
                continue;
            }
            let grip = Rect::from_center_size(pos2(x, row.center().y), vec2(10.0, row.height()));
            let r = ui.interact(grip, ui.scope_id().with(("border", n)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Border between two camera parts"));
            if r.hovered() || r.dragged() {
                p.rect_filled(grip.shrink2(vec2(3.0, 1.0)), 2.0, ACCENT);
            }
            if let Some(at) = pulled(&r, pos2(x, 0.0)) {
                let to = s.t(at.x);
                let goals = (0..g.cuts.clips().len()).map(|i| g.cuts.place(i).start).chain(g.markers.iter().filter_map(|m| g.cuts.video(m.t))).chain([g.now]);
                let to = if snapping { snap(s, to, goals).unwrap_or(to) } else { to };
                // Not past the parts that show beside it.
                let (least, most) = (w[0].1.start + CameraLook::LEAST, w[1].1.end - CameraLook::LEAST);
                out = Some(Err(Act::Part { before: w[0].0, i, to: g.cuts.recording(to.min(most).max(least)) }));
            }
        }
        out
    }

    /// Moves along a video that is larger than the row.
    fn bar(&mut self, ui: &Ui, p: &egui::Painter, row: Rect, whole: i64) {
        if self.zoom <= 1.001 || self.pull.is_some() {
            return;
        }
        let seconds = whole as f64 / 1e9;
        let width = (row.width() / self.zoom).max(24.0);
        let k = (row.width() - width) / (seconds - seconds / f64::from(self.zoom)) as f32;
        let track = Rect::from_center_size(row.center() + vec2(0.0, 1.5), vec2(row.width(), 5.0));
        let handle = Rect::from_min_size(pos2(track.left() + self.left as f32 * k, track.top()), vec2(width, 5.0));
        let r = ui.interact(handle.expand2(vec2(0.0, 3.0)), ui.scope_id().with("bar"), Sense::drag());
        p.rect_filled(track, 2.5, RAISED.gamma_multiply(0.6));
        p.rect_filled(handle, 2.5, if r.hovered() || r.dragged() { DIM } else { LINE });
        if r.dragged() {
            self.left += f64::from(r.drag_delta().x / k);
            self.keep(whole);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1_000_000_000;

    #[test]
    fn the_ruler_stays_readable() {
        for seconds in [0.4, 7.0, 95.0, 1800.0, 20_000.0] {
            let s = step(seconds, 900.0);
            assert!(s / seconds * 900.0 >= 64.0, "{seconds}");
            assert!(seconds / s < 15.0, "{seconds}");
        }
        assert_eq!(clock(83_450_000_000), "01:23.4");
        assert_eq!(clock(-5), "00:00.0");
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
        use swoomo_project::Clip;
        let parts = [(0, View::Small), (5, View::Full), (8, View::Full)].map(|v| CameraPart::new(v.0 * S, v.1));
        let list = |cuts: &Cuts| spans(&parts, cuts).into_iter().map(|(i, r)| (i, r.start / S, r.end / S)).collect::<Vec<_>>();
        assert_eq!(list(&Cuts::new(&[], 10 * S)), [(0, 0, 5), (1, 5, 8), (2, 8, 10)]);
        let clip = |a: i64, b: i64, speed| Clip { start: a * S, end: b * S, speed };
        assert_eq!(list(&Cuts::new(&[clip(0, 2, 1.0), clip(3, 5, 2.0), clip(8, 10, 1.0)], 10 * S)), [(0, 0, 3), (2, 3, 5)]);
    }

    #[test]
    fn e6_it_snaps_only_to_what_is_near() {
        let s = Scale { row: Rect::from_min_size(pos2(14.0, 0.0), vec2(1000.0, 10.0)), left: 5.0, k: 100.0 };
        assert_eq!((s.x(6 * S), s.t(114.0)), (114.0, 6 * S));
        assert_eq!(snap(&s, 6 * S, [5 * S, 6 * S + S / 20, 9 * S].into_iter()), Some(6 * S + S / 20));
        assert_eq!(snap(&s, 6 * S, [5 * S, 6 * S + S / 10].into_iter()), None);
    }
}
