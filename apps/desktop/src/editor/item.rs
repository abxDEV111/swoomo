//! E9, E10. Highlights and masks in the editor: where they stand on the
//! timeline, the settings of one, and choosing its place in the picture.

use super::crop::{fitted, handles, squares};
use super::panel::{COLORS, swatches};
use crate::icons::Icon;
use crate::theme::{PERCENT, PIXELS, colors, dim, heading, named, pulled, segments, slider, switch};
use crate::words::editor as w;
use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, StrokeKind, Ui, vec2};
use std::ops::Range;
use swoomo_export::{COMES, Held, in_video_between};
use swoomo_project::{Comes, Crop, Cuts, Form, Item, Kind};

pub fn look(kind: Kind) -> (Icon, &'static str) {
    match kind {
        Kind::Highlight => (Icon::Light, w().highlight),
        Kind::Blur => (Icon::Dots, w().blur),
        Kind::Pixels => (Icon::Pixels, w().pixels),
        Kind::Cover => (Icon::Cover, w().cover),
    }
}

/// Those that are left after the cuts.
#[derive(Clone, Default)]
pub struct Items {
    /// The number, from when to when it shows in the video, and its line. Two at
    /// the same time stand below each other.
    pub shown: Vec<(usize, Range<i64>, usize)>,
    /// How many lines there are, at least one.
    pub lines: usize,
}

impl Items {
    pub fn new(all: &[Item], cuts: &Cuts) -> Self {
        Self::of(all.iter().map(|i| (i.start, i.end)), cuts)
    }

    /// Anything with these starts and ends in the recording.
    pub fn of(all: impl Iterator<Item = (i64, i64)>, cuts: &Cuts) -> Self {
        let mut shown: Vec<(usize, Range<i64>, usize)> = vec![];
        for (i, place) in all.enumerate().filter_map(|(i, (a, b))| Some((i, in_video_between(a, b, cuts)?))) {
            // The first line with room, so the ones before never move.
            let free = |line: &usize| shown.iter().all(|s| s.2 != *line || s.1.end <= place.start || place.end <= s.1.start);
            let line = (0..).find(free).unwrap_or(0);
            shown.push((i, place, line));
        }
        Self { lines: shown.iter().map(|s| s.2 + 1).max().unwrap_or(1), shown }
    }

    pub fn place(&self, i: usize) -> Option<&Range<i64>> {
        self.shown.iter().find(|s| s.0 == i).map(|s| &s.1)
    }
}

/// Where a new one goes, for the white line at `now`: a highlight is all there
/// at that moment.
pub fn new_place(kind: Kind, now: i64, length: i64) -> Range<i64> {
    let long = Item::LENGTH.min(length);
    let start = if kind.hides() { now } else { now - COMES };
    // At the very end there would be nothing left of it.
    let start = if length - start < 5 * Item::LEAST { length - long } else { start }.max(0);
    start..(start + long).min(length)
}

/// The moment at which a highlight is all there.
pub fn arrives(kind: Kind, place: &Range<i64>) -> i64 {
    if kind.hides() { place.start } else { place.start + COMES.min((place.end - place.start) / 3) }
}

/// The settings of one. `shape` is the recorded picture's width and height.
pub fn settings(ui: &mut Ui, i: &mut Item, shape: (f32, f32)) {
    segments(ui, &mut i.kind, &[Kind::Highlight, Kind::Blur, Kind::Pixels, Kind::Cover].map(|k| (k, look(k).1)));
    if i.kind.hides() {
        ui.label(dim(w().mask_hint));
        if i.kind == Kind::Cover {
            swatches(ui, &mut i.color, &COLORS, w().cover_colour);
            ui.label(dim(w().cover_hint));
        } else {
            slider(ui, if i.kind == Kind::Blur { w().strength } else { w().blocks }, &mut i.blocks, Item::BLOCKS, PIXELS, None);
            ui.label(dim(w().password_hint));
        }
        return;
    }
    heading(ui, w().shape);
    let before = i.form;
    segments(ui, &mut i.form, &[(Form::Box, w().form_box), (Form::Round, w().form_round), (Form::Circle, w().circle)]);
    if i.form == Form::Circle && before != Form::Circle {
        set(i, fitted(area(i), shape.1 / shape.0, Item::SMALLEST));
    }
    slider(ui, w().dim_rest, &mut i.dim, 0.0..=1.0, PERCENT, None);
    if i.form == Form::Round {
        slider(ui, w().corners, &mut i.corners, Item::CORNERS, PIXELS, None);
    }
    slider(ui, w().soft_edge, &mut i.soft, Item::SOFT, PIXELS, None);
    switch(ui, &mut i.edge, w().bright_edge);
    heading(ui, w().comes);
    segments(ui, &mut i.comes, &[(Comes::Fade, w().fade), (Comes::Grow, w().grow), (Comes::AtOnce, w().comes_at_once)]);
    switch(ui, &mut i.follow, w().follows);
    ui.label(dim(if i.follow { w().follows_hint } else { w().light_hint }));
}

fn area(i: &Item) -> Crop {
    Crop { x: i.x, y: i.y, width: i.width, height: i.height }
}

fn set(i: &mut Item, c: Crop) {
    (i.x, i.y, i.width, i.height) = (c.x, c.y, c.width, c.height);
}

/// The frame around it, over the picture at `place`. It can be moved, and its
/// edges and corners change the size.
pub fn over(ui: &mut Ui, place: Rect, held: &Held, shape: (f32, f32), i: &mut Item) {
    let part = |x: f32, y: f32| place.min + vec2(x, y) * place.size();
    let h = held.whole;
    let whole = Rect::from_min_max(part(h.x, h.y), part(h.x + h.width, h.y + h.height));
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("item"));
    ui.shrink_clip_rect(place);
    let form = (i.kind == Kind::Highlight && i.form == Form::Circle).then_some(shape.1 / shape.0);
    let now = match held.mouse.filter(|_| i.follow && !i.kind.hides()) {
        Some(m) => around_mouse(&mut ui, whole, m, form, i),
        None => {
            let mut c = area(i);
            let now = handles(&mut ui, whole, &mut c, form, Item::SMALLEST, (w().item_frame, w().item_edge));
            if c != area(i) {
                set(i, c);
            }
            now
        }
    };
    let p = ui.painter();
    p.rect_stroke(now, 0.0, Stroke::new(1.5, colors().accent), StrokeKind::Middle);
    squares(p, now);
}

/// While it goes along with the mouse, only the size can be changed, and its
/// middle stays where it is.
fn around_mouse(ui: &mut Ui, whole: Rect, mouse: (f32, f32), form: Option<f32>, i: &mut Item) -> Rect {
    let middle = whole.min + vec2(mouse.0, mouse.1) * whole.size();
    let frame = |i: &Item| Rect::from_center_size(middle, vec2(i.width, i.height) * whole.size());
    let now = frame(i);
    for (n, corner) in [now.left_top(), now.right_top(), now.left_bottom(), now.right_bottom()].into_iter().enumerate() {
        let look = if n == 0 || n == 3 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
        let r = ui.interact(Rect::from_center_size(corner, vec2(22.0, 22.0)), ui.scope_id().with(("corner", n)), Sense::drag()).on_hover_cursor(look);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, w().item_edge));
        if let Some(p) = pulled(&r, corner) {
            let (dx, dy) = ((p.x - middle.x).abs() * 2.0 / whole.width(), (p.y - middle.y).abs() * 2.0 / whole.height());
            let c = Crop { width: dx.clamp(Item::SMALLEST, 1.0), height: dy.clamp(Item::SMALLEST, 1.0), ..area(i) };
            let c = form.map_or(c, |f| fitted(c, f, Item::SMALLEST));
            // Its own place, for when it stays again, keeps its middle as well.
            let keep = |at: f32, old: f32, new: f32| (at + (old - new) / 2.0).clamp(0.0, 1.0 - new);
            let old = *i;
            set(i, Crop { x: keep(old.x, old.width, c.width), y: keep(old.y, old.height, c.height), ..c });
        }
    }
    named(&ui.interact(now, ui.scope_id().with("body"), Sense::hover()), w().item_frame, None);
    frame(i)
}

/// The middle of the picture that shows now, for a new one.
pub fn in_view(((x, y), level): ((f32, f32), f32)) -> Item {
    let usual = Item::default();
    let (width, height) = (usual.width / level.max(1.0), usual.height / level.max(1.0));
    let at = |v: f32, size: f32| (v - size / 2.0).clamp(0.0, 1.0 - size);
    Item { x: at(x, width), y: at(y, height), width, height, ..usual }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;
    use swoomo_project::Clip;

    const S: i64 = 1_000_000_000;

    fn item(a: i64, b: i64) -> Item {
        Item { start: a * S, end: b * S, ..Item::default() }
    }

    #[test]
    fn e9_two_at_the_same_time_stand_below_each_other() {
        let lines = |all: &[Item], cuts: &Cuts| { let i = Items::new(all, cuts); (i.shown.iter().map(|s| (s.0, s.2)).collect::<Vec<_>>(), i.lines) };
        let whole = Cuts::new(&[], 20 * S);
        assert_eq!(lines(&[], &whole), (vec![], 1));
        assert_eq!(lines(&[item(0, 3), item(3, 5), item(2, 4), item(1, 9), item(6, 7)], &whole), (vec![(0, 0), (1, 0), (2, 1), (3, 2), (4, 0)], 3));
        // One that was cut out takes no line.
        let cut = Cuts::new(&[Clip { start: 0, end: 5 * S, speed: 1.0 }, Clip { start: 8 * S, end: 20 * S, speed: 1.0 }], 20 * S);
        assert_eq!(lines(&[item(6, 7), item(4, 9), item(9, 10)], &cut), (vec![(1, 0), (2, 0)], 1));
    }

    #[test]
    fn e10_a_new_one_shows_at_the_white_line() {
        for kind in [Kind::Highlight, Kind::Blur] {
            for (now, length) in [(0, 60 * S), (30 * S, 60 * S), (60 * S, 60 * S), (59 * S, 60 * S), (0, S / 2), (S / 2, S / 2)] {
                let p = new_place(kind, now, length);
                assert!(p.start >= 0 && p.end <= length && p.end - p.start >= (Item::LEAST * 5).min(length), "{kind:?} {now} {length}: {p:?}");
                assert!(p.start <= now && now <= p.end);
            }
        }
        assert_eq!(new_place(Kind::Highlight, 30 * S, 60 * S).start, 30 * S - COMES);
        assert_eq!(arrives(Kind::Highlight, &(30 * S - COMES..40 * S)), 30 * S);
        // In the middle of what shows, also at an edge of the picture.
        let i = in_view(((0.6, 0.3), 2.0));
        assert!((pos2(i.x + i.width / 2.0, i.y + i.height / 2.0) - pos2(0.6, 0.3)).length() < 1e-6 && i.width == 0.15);
        assert_eq!(in_view(((1.0, 0.0), 1.0)).x, 0.7);
    }
}
