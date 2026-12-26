//! Z3, L5. The rows with bars in them: zooms, camera parts and sounds.

use super::super::camera;
use super::super::chosen::Thing;
use super::super::item;
use super::super::note;
use super::super::music::Tune;
use super::super::mic;
use super::super::speak;
use super::{Act, BAR, GAP, Lane, Now, Plan, Song, Timeline, Track, clock, grips, id, spans, times};
use crate::icons::{Icon, icon};
use crate::theme::{STOP, colors, medium, mix, named, pulled_along, taken};
use crate::words::editor as w;
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Mesh, Painter, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::ops::Range;
use swoomo_export::Shortcut;
use swoomo_project::{CameraLook, Item, Take, View, ZoomPart};

const CORNERS: f32 = 7.0;
/// From one line of a wave to the next.
const EACH: f32 = 3.0;

/// Ears hear a tenth of the loudness as about half, so quiet words show too.
fn height(loud: f32) -> f32 {
    loud.powf(0.6)
}

/// How a bar stands out.
#[derive(Clone, Copy, Default)]
struct State {
    chosen: bool,
    lit: bool,
    /// Its row is hidden.
    faint: bool,
}

/// A bar in the colour of its row. Returns the colours for text and icon.
fn bar(p: &Painter, r: Rect, color: Color32, s: State) -> (Color32, Color32) {
    let c = colors();
    let (ground, edge) = c.bar(color);
    let faint = |v: Color32, k: f32| if s.faint { mix(c.row, v, k) } else { v };
    let ground = if s.lit { mix(ground, color, 0.14) } else { ground };
    p.rect(r, CORNERS, faint(ground, 0.35), Stroke::new(1.0, faint(edge, 0.35)), StrokeKind::Inside);
    if s.chosen {
        p.rect_stroke(r, CORNERS, Stroke::new(2.0, c.ink), StrokeKind::Inside);
    }
    if s.faint { (c.dim, c.dim) } else { (c.text, mix(color, c.ink, 0.2)) }
}

/// Text after an icon, as far as there is room for them.
fn label(p: &Painter, seen: Rect, room: f32, text: &str, (ink, tint): (Color32, Color32), draw: impl Fn(egui::Pos2, Color32), width: f32) {
    let text = p.layout_no_wrap(text.into(), medium(11.5), ink);
    let left = seen.left() + room;
    if seen.width() > room * 2.0 + width + 6.0 + text.size().x {
        draw(pos2(left + width / 2.0, seen.center().y), tint);
        p.galley(pos2(left + width + 6.0, seen.center().y - text.size().y / 2.0), text, ink);
    } else if seen.width() > width + 8.0 {
        draw(seen.center(), tint);
    }
}

/// Where a bar goes whose start is pulled to `t`, all in running time. Either end
/// can snap, and the nearer one wins.
fn moved(n: &Now, was: &Range<i64>, t: i64, room: &Range<i64>) -> Range<i64> {
    let long = was.end - was.start;
    let by = [n.near_run(t).map(|v| v - t), n.near_run(t + long).map(|v| v - t - long)].into_iter().flatten().min_by_key(|v| v.abs()).unwrap_or(0);
    let start = (t + by).clamp(room.start, room.end - long);
    start..start + long
}

/// C10. The longest part of a hidden shortcut's place where no other one stands.
/// It may be empty. Hidden ones come last in `all`.
fn free(all: &[Shortcut], i: usize) -> Range<i64> {
    let place = &all[i].place;
    let end = all.get(i + 1).map_or(place.end, |n| place.end.min(n.place.start)).max(place.start);
    let (mut best, mut from) = (place.start..place.start, place.start);
    for s in all.iter().filter(|s| !s.hidden).map(|s| &s.place).chain([&(end..end)]) {
        let to = s.start.clamp(from, end);
        if to - from > best.end - best.start {
            best = from..to;
        }
        from = from.max(s.end).min(end);
    }
    best
}

/// E6. How loud a sound is, and where it plays.
pub fn sound(ui: &Ui, lane: Lane, row: Rect, n: &Now) {
    let (c, p, off) = (colors(), ui.painter(), lane.of(&n.g.rows).hidden);
    let wave = n.g.waves[usize::from(lane == Lane::Sound)].as_deref();
    let volume = if lane == Lane::Sound { n.g.sound.system } else { n.g.sound.microphone };
    // E20. Title cards are silent.
    for (i, clip) in n.g.cuts.clips().iter().enumerate().filter(|c| !c.1.is_card()) {
        let place = n.g.cuts.place(i);
        let r = Rect::from_x_y_ranges(n.s.x(place.start)..=n.s.x(place.end), row.y_range());
        let r = r.shrink2(vec2(1.0_f32.min(r.width() / 4.0), 0.0));
        if !r.intersects(ui.clip_rect()) {
            continue;
        }
        // A1. As loud as in the video. Faster than this, nothing can be understood,
        // so it is left out.
        let loud = volume * clip.volume;
        // A8. Whether the recorded voice is heard at all.
        let old = lane == Lane::Sound || n.g.sound.recorded;
        let silent = off || clip.speed > 4.0 || loud == 0.0 || !old;
        p.rect_filled(r, CORNERS, mix(c.panel, lane.color(), if silent { 0.05 } else { 0.13 }));
        let color = if silent { c.track } else { mix(c.panel, lane.color(), 0.75) };
        if let Some(w) = wave.filter(|_| r.width() > 8.0) {
            // They keep their places in the segment while the timeline moves.
            let (first, seen) = (r.left() + 4.0, r.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
            let number = |x: f32| ((x - first) / EACH).floor().max(0.0) as u32;
            let mut all = Mesh::default();
            for i in number(seen.left())..number(seen.right()) {
                let x = first + i as f32 * EACH;
                let at = |x: f32| clip.start + ((n.s.t(x) - place.start) as f64 * f64::from(clip.speed)) as i64;
                let high = height((w.loudest(at(x), at(x + EACH)) * loud).min(1.0)) * (r.height() - 6.0);
                all.add_colored_rect(Rect::from_center_size(pos2(x + 1.0, r.center().y), vec2(2.0, high.max(2.0))), color);
            }
            p.add(all);
        } else if r.width() > 16.0 {
            p.hline(r.x_range().shrink(8.0), r.center().y, Stroke::new(2.0, color));
        }
    }
    if off {
        muted(ui, row, n);
    }
}

/// So nobody takes its silence for a mistake.
fn muted(ui: &Ui, row: Rect, n: &Now) {
    let (c, p) = (colors(), ui.painter());
    let at = pos2(n.s.line.left().max(ui.clip_rect().left()) + 8.0, row.center().y);
    let text = p.layout_no_wrap(w().muted.into(), medium(11.0), c.dim);
    p.rect_filled(Rect::from_min_size(at - vec2(0.0, text.size().y / 2.0), text.size()).expand2(vec2(6.0, 1.0)), 4.0, c.row);
    p.galley(at - vec2(0.0, text.size().y / 2.0), text, c.dim);
}

/// A3. How loud the music is, from when to when it plays, and where it begins
/// again. `row` is that of the timeline.
fn wave(ui: &Ui, b: Rect, n: &Now, song: &Song, off: bool) {
    let (c, p) = (colors(), ui.painter());
    let Tune::There(wave, round) = &song.tune else { return };
    let (from, round) = (song.course.place.start, *round);
    let color = if off { c.track } else { mix(c.panel, c.music, 0.88) };
    let (first, seen) = (b.left() + 4.0, b.shrink2(vec2(4.0, 0.0)).intersect(ui.clip_rect()));
    let number = |x: f32| ((x - first) / EACH).floor().max(0.0) as u32;
    let mut all = Mesh::default();
    for i in number(seen.left())..number(seen.right()) {
        let x = first + i as f32 * EACH;
        let (a, z) = (n.s.t(x), n.s.t(x + EACH));
        let on = (a - from).max(0) % round;
        let loud = wave.loudest(on, on + (z - a).min(round)) * song.volume * song.course.loud((a + z) / 2);
        let high = height(loud.min(1.0)) * (b.height() - 6.0);
        all.add_colored_rect(Rect::from_center_size(pos2(x + 1.0, b.center().y), vec2(2.0, high.max(2.0))), color);
    }
    p.add(all);
    // So close to each other, they would say nothing.
    if n.s.x(round) - n.s.x(0) > 14.0 {
        let line = Stroke::new(1.5, if off { c.dim } else { c.music });
        for k in (1..).map(|k| from + k * round).skip_while(|t| n.s.x(*t) < seen.left()).take_while(|t| *t < song.course.place.end && n.s.x(*t) <= seen.right()) {
            let x = n.s.x(k);
            p.extend(egui::Shape::dashed_line(&[pos2(x, b.top()), pos2(x, b.bottom())], line, 3.0, 3.0));
        }
    }
}

/// The lines of a wave in the part `b` of the row. `loud` says how loud it is from one
/// moment of the video to another. The lines stay at their places while `b` grows.
fn lines(ui: &Ui, b: Rect, first: f32, n: &Now, color: Color32, loud: impl Fn(i64, i64) -> f32) {
    let seen = b.intersect(ui.clip_rect());
    let number = |x: f32| ((x - first) / EACH).ceil().max(0.0) as u32;
    let mut all = Mesh::default();
    for i in number(seen.left())..number(seen.right() - 2.0) {
        let x = first + i as f32 * EACH;
        let high = height(loud(n.s.t(x), n.s.t(x + EACH)).min(1.0)) * (b.height() - 6.0);
        all.add_colored_rect(Rect::from_center_size(pos2(x + 1.0, b.center().y), vec2(2.0, high.max(2.0))), color);
    }
    ui.painter().add(all);
}

impl Timeline {
    /// A8. Voices that were recorded afterwards. They lie over the recorded one, and
    /// their ends can be pulled as far as there was spoken.
    pub(super) fn takes(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let locked = g.locked(Lane::Microphone);
        let (mut act, mut busy) = (None, false);
        for (k, (i, place, _)) in g.spoken.shown.iter().enumerate() {
            let b = Rect::from_x_y_ranges(s.x(place.start) + 0.5..=s.x(place.end) - 0.5, row.y_range());
            if !b.intersects(ui.clip_rect()) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Take(*i));
            let mut lit = chosen;
            let r = ui.interact(b, id(("take", i)), if locked { Sense::hover() } else { Sense::click() });
            named(&r, &(w().take_say)(k + 1, &clock(place.start)), Some(chosen));
            lit |= !locked && (r.hovered() || r.has_focus());
            if r.clicked() && self.choose(ui, g, Thing::Take(*i)) {
                act = Some(n.show(r.interact_pointer_pos().unwrap_or(b.center())));
            }
            let width = 9.0f32.min(b.width() / 4.0);
            for start in [true, false].into_iter().filter(|_| !locked) {
                let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
                let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
                if !grip.intersects(ui.clip_rect()) {
                    continue;
                }
                let r = ui.interact(grip, id(("take end", i, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = if start { w().take_start } else { w().take_end }(k + 1);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                lit |= r.hovered() || r.dragged() || r.has_focus();
                if taken(&r) {
                    self.held_item = Some((Lane::Microphone, place.clone()));
                }
                busy |= r.dragged();
                if let (Some(at), Some((_, was)), Some(room)) = (pulled_along(&r, s.x(if start { place.start } else { place.end })), &self.held_item, g.said.rooms.get(*i)) {
                    let t = s.t(at);
                    let t = n.near(t, [g.now, room.start, room.end].into_iter()).unwrap_or(t);
                    let least = Take::LEAST.max(speak::LEAST).min(was.end - was.start);
                    let to = if start { t.min(was.end - least).max(room.start)..was.end } else { was.start..t.max(was.start + least).min(room.end) };
                    self.chosen.set(Thing::Take(*i));
                    act = Some(Act::Take(*i, to));
                }
            }
            let off = g.rows.microphone.hidden;
            let volume = g.takes[*i].volume * g.sound.microphone;
            let silent = off || volume == 0.0;
            let k = if silent { 0.35 } else { 1.0 };
            p.rect(b, CORNERS, mix(c.row, mix(c.panel, c.microphone, 0.34), k), Stroke::new(1.0, mix(c.row, mix(c.panel, c.microphone, 0.8), k)), StrokeKind::Inside);
            let color = if silent { c.track } else { mix(c.microphone, c.ink, 0.45) };
            let wave = g.said.waves.get(*i).and_then(|w| w.as_deref());
            lines(ui, b.shrink2(vec2(5.0, 0.0)), b.left() + 5.0, n, color, |from, to| {
                let piece = g.said.pieces.iter().find(|v| v.take == *i && v.place.start < to && v.place.end > from);
                piece.zip(wave).map_or(0.0, |(v, w)| w.loudest(v.at(from.max(v.place.start)), v.at(to.min(v.place.end))) * volume)
            });
            if chosen {
                p.rect_stroke(b, CORNERS, Stroke::new(2.0, c.ink), StrokeKind::Inside);
            }
            if lit {
                grips(p, b, 14.0, c.ink);
            }
        }
        if !busy && g.said.plan.is_none() && self.held_item.as_ref().is_some_and(|h| h.0 == Lane::Microphone) {
            self.held_item = None;
        }
        act
    }

    /// A8. Where a new voice is to come, and how it grows.
    pub(super) fn plan(&mut self, ui: &Ui, row: Rect, n: &Now, plan: &Plan) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let b = Rect::from_x_y_ranges(s.x(plan.place.start) + 0.5..=s.x(plan.place.end) - 0.5, row.y_range());
        if let Some(grown) = &plan.grown {
            p.rect(b, CORNERS, c.row, Stroke::new(1.5, STOP), StrokeKind::Inside);
            let done = b.with_max_x(s.x(grown.to).clamp(b.left(), b.right()));
            p.rect_filled(done, CORNERS, mix(c.panel, STOP, 0.42));
            p.rect_stroke(b, CORNERS, Stroke::new(1.5, STOP), StrokeKind::Inside);
            lines(ui, done.shrink2(vec2(5.0, 0.0)), b.left() + 5.0, n, mix(STOP, c.ink, 0.45), |from, to| {
                let Some(first) = grown.first else { return 0.0 };
                let at = |t: i64| ((t - first).max(0) / mic::STEP) as usize;
                let all = grown.wave.get(at(from)..(at(to) + 1).min(grown.wave.len()).max(at(from))).unwrap_or_default();
                f32::from(all.iter().copied().max().unwrap_or(0)) / 255.0
            });
            return None;
        }
        let (mut act, mut busy, mut lit) = (None, false, false);
        let width = 9.0f32.min(b.width() / 4.0);
        for start in [true, false].into_iter().filter(|_| plan.pulls) {
            let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
            let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
            if !grip.intersects(ui.clip_rect()) {
                continue;
            }
            let r = ui.interact(grip, id(("plan end", start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, if start { w().plan_start } else { w().plan_end }));
            lit |= r.hovered() || r.dragged() || r.has_focus();
            if taken(&r) {
                self.held_item = Some((Lane::Microphone, plan.place.clone()));
            }
            busy |= r.dragged();
            if let (Some(at), Some((_, was))) = (pulled_along(&r, s.x(if start { plan.place.start } else { plan.place.end })), &self.held_item) {
                let whole = g.cuts.length();
                let t = s.t(at).clamp(0, whole);
                // The white line goes along, so it is nothing to snap to.
                let t = n.near(t, [whole].into_iter()).unwrap_or(t);
                let least = speak::LEAST.min(was.end - was.start);
                let to = if start { t.clamp(0, was.end - least)..was.end } else { was.start..t.clamp(was.start + least, whole) };
                let at = if start { to.start } else { to.end };
                act = Some(Act::Plan(to, at));
            }
        }
        if !busy && plan.pulls {
            self.held_item = None;
        }
        // The old wave shows through a little.
        p.rect_filled(b, CORNERS, mix(c.panel, c.microphone, 0.2).gamma_multiply(0.88));
        p.rect_stroke(b, CORNERS, Stroke::new(if plan.pulls { 2.0 } else { 1.0 }, if plan.pulls { c.ink } else { c.microphone }), StrokeKind::Inside);
        if plan.pulls {
            grips(p, b, if lit { 16.0 } else { 14.0 }, c.ink);
        }
        label(p, b.intersect(ui.clip_rect()), 14.0, w().speak_here, (c.text, mix(c.microphone, c.ink, 0.2)), |at, c| icon(p, Icon::Microphone, at, 15.0, c), 15.0);
        act
    }

    /// A3. The music. Its ends can be pulled, and a click on it is one on any
    /// sound.
    pub(super) fn song(&mut self, ui: &Ui, row: Rect, n: &Now, song: &Song) -> Option<Act> {
        const LEAST: i64 = 500_000_000;
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let (place, whole) = (&song.course.place, g.cuts.length());
        let (locked, off) = (g.locked(Lane::Music), g.rows.music.hidden);
        let b = Rect::from_x_y_ranges(s.x(place.start) + 0.5..=s.x(place.end) - 0.5, row.y_range());
        if place.is_empty() || !b.intersects(ui.clip_rect()) {
            return None;
        }
        let silent = off || song.volume == 0.0;
        p.rect(b, CORNERS, mix(c.panel, c.music, if silent { 0.05 } else { 0.12 }), Stroke::new(1.0, mix(c.panel, c.music, if silent { 0.3 } else { 0.7 })), StrokeKind::Inside);
        wave(ui, b, n, song, silent);
        let (mut act, mut busy) = (None, false);
        let lit = !locked && ui.rect_contains_pointer(b);
        let mut pulled = false;
        let width = 9.0f32.min(b.width() / 4.0);
        for start in [true, false].into_iter().filter(|_| !locked) {
            let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
            let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
            if !grip.intersects(ui.clip_rect()) {
                continue;
            }
            let r = ui.interact(grip, id(("music end", start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, if start { w().music_start } else { w().music_end }));
            pulled |= r.hovered() || r.dragged() || r.has_focus();
            if taken(&r) {
                self.held_item = Some((Lane::Music, place.clone()));
            }
            busy |= r.dragged();
            if let (Some(at), Some((_, was))) = (pulled_along(&r, s.x(if start { place.start } else { place.end })), &self.held_item) {
                let t = s.t(at).clamp(0, whole);
                let t = n.near(t, [g.now, whole].into_iter()).unwrap_or(t);
                let least = LEAST.min(was.end - was.start);
                act = Some(Act::Music(if start { t.clamp(0, was.end - least)..was.end } else { was.start..t.clamp(was.start + least, whole) }));
            }
        }
        if !busy && self.held_item.as_ref().is_some_and(|h| h.0 == Lane::Music) {
            self.held_item = None;
        }
        if lit || pulled {
            grips(p, b, 14.0, c.ink);
        }
        if off {
            muted(ui, row, n);
        }
        act
    }

    /// Z3. The zooms, and a free place for a new one under the mouse.
    pub(super) fn zooms(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let whole = g.cuts.length();
        let locked = g.locked(Lane::Zoom);
        let line = row.intersect(s.line.expand2(vec2(4.0, 0.0)));
        let block = |r: &Range<i64>| Rect::from_x_y_ranges(s.x(r.start) + 0.5..=s.x(r.end) - 0.5, row.y_range());
        let mut act = None;
        let r = ui.interact(line, id("zoom row"), if locked { Sense::hover() } else { Sense::click() });
        named(&r, w().zoom_row, None);
        let keys = ui.input(|i| i.modifiers.command || i.modifiers.shift || i.pointer.is_decidedly_dragging());
        if !locked && let Some(at) = r.interact_pointer_pos().or(r.hover_pos()).filter(|_| r.hovered() && !keys) {
            let t = s.t(at.x).clamp(0, whole - 1);
            if let Some(new) = g.zooms.free(t, 0, g.cuts) {
                let b = block(&new);
                p.rect(b, CORNERS, c.zoom.gamma_multiply(0.1), Stroke::new(1.0, c.zoom.gamma_multiply(0.5)), StrokeKind::Inside);
                icon(p, Icon::Plus, b.intersect(line).center(), 14.0, c.zoom);
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                if r.clicked() {
                    act = Some(Act::AddZoom(t));
                }
            }
        }
        let mut busy = false;
        for (k, (i, place)) in g.zooms.shown.iter().enumerate() {
            let (b, z) = (block(place), &g.zooms.all[*i]);
            if !b.intersects(ui.clip_rect()) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Zoom(*i));
            let mut lit = chosen;
            // What is pulled, and where to in running time.
            let mut to = None;
            let r = ui.interact(b, id(("zoom", k)), if locked { Sense::hover() } else { Sense::click_and_drag() });
            named(&r, &(w().zoom_say)(k + 1, &clock(place.start), &times((g.zooms.times(z) * 10.0).round() / 10.0)), Some(chosen));
            lit |= !locked && (r.hovered() || r.dragged() || r.has_focus());
            if r.clicked() && self.choose(ui, g, Thing::Zoom(*i)) {
                act = Some(n.show(r.interact_pointer_pos().unwrap_or(b.center())));
            }
            if taken(&r) {
                self.held = Some(g.zooms.clone());
            }
            busy |= r.dragged();
            if let (Some(at), Some(held)) = (pulled_along(&r, s.x(place.start)), &self.held) {
                let (was, room, t) = (g.cuts.run_of(&held.shown[k].1), held.room(k, g.cuts), g.cuts.run(s.t(at)));
                to = Some((moved(n, &was, t, &room), true));
            }
            if !locked {
                r.on_hover_cursor(CursorIcon::Grab);
            }
            let width = 9.0f32.min(b.width() / 4.0);
            for start in [true, false].into_iter().filter(|_| !locked) {
                let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
                let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
                if !grip.intersects(ui.clip_rect()) {
                    continue;
                }
                let r = ui.interact(grip, id(("zoom end", k, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = if start { (w().zoom_start)(k + 1) } else { (w().zoom_end)(k + 1) };
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                lit |= r.hovered() || r.dragged();
                if taken(&r) {
                    self.held = Some(g.zooms.clone());
                }
                busy |= r.dragged();
                if let (Some(at), Some(held)) = (pulled_along(&r, s.x(if start { place.start } else { place.end })), &self.held) {
                    let (was, room, t) = (g.cuts.run_of(&held.shown[k].1), held.room(k, g.cuts), g.cuts.run(s.t(at)));
                    let t = n.near_run(t).unwrap_or(t);
                    let least = ZoomPart::LEAST.min(was.end - was.start);
                    to = Some(if start { (t.clamp(room.start, was.end - least)..was.end, true) } else { (was.start..t.clamp(was.start + least, room.end), false) });
                }
            }
            if let (Some((to, starts)), Some(held)) = (to, &self.held) {
                let (all, now) = held.moved(k, &g.cuts.place_of(&to), g.cuts);
                self.chosen.set(Thing::Zoom(now));
                act = Some(Act::Zooms(all, starts.then_some(now)));
            }
            let ink = bar(p, b, c.zoom, State { chosen, lit, faint: g.rows.zoom.hidden });
            if lit {
                grips(p, b, 12.0, c.ink);
            }
            let seen = b.intersect(ui.clip_rect());
            let mut text = times((g.zooms.times(z) * 10.0).round() / 10.0);
            if z.stay && seen.width() > 110.0 {
                text = format!("{text} · {}", w().stays);
            }
            label(p, seen, if lit { 12.0 } else { 9.0 }, &text, ink, |at, c| icon(p, Icon::Zoom, at, 14.0, c), 14.0);
        }
        if !busy {
            self.held = None;
        }
        if g.zooms.shown.is_empty() {
            let hidden = !g.zooms.auto && g.automatic;
            let text = if locked { w().no_zooms_locked } else if hidden { w().zooms_hidden } else { w().no_zooms };
            let text = crate::theme::cut_off(ui, text, FontId::proportional(11.5), c.dim, line.width() - 20.0);
            p.galley(line.left_center() + vec2(12.0, -text.size().y / 2.0), text, c.dim);
        }
        act
    }

    /// E9, E10, E18, E19. Highlights and masks, or texts and shapes. Two at the
    /// same time stand in two lines.
    pub(super) fn stack(&mut self, ui: &Ui, lane: Lane, row: Rect, n: &Now) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let whole = g.cuts.run(g.cuts.length());
        let locked = g.locked(lane);
        let notes = lane == Lane::Notes;
        let thing = if notes { Thing::Note } else { Thing::Item };
        let mut act = None;
        let mut busy = false;
        for (i, place, line) in &(if notes { g.written } else { g.items }).shown {
            let top = row.top() + *line as f32 * (BAR + GAP);
            let b = Rect::from_x_y_ranges(s.x(place.start) + 0.5..=s.x(place.end) - 0.5, top..=top + BAR);
            if !b.intersects(ui.clip_rect()) {
                continue;
            }
            // On the bar stands less than what a screen reader says.
            let (sign, name, short) = if notes {
                let l = note::look(&g.notes[*i]);
                (l.0, l.1.clone(), l.1)
            } else {
                let l = item::look(g.kinds[*i].kind);
                (l.0, l.1.to_owned(), item::on_bar(&g.kinds[*i]))
            };
            let chosen = self.chosen.has(thing(*i));
            let mut lit = chosen;
            let r = ui.interact(b, id((lane, i)), if locked { Sense::hover() } else { Sense::click_and_drag() });
            named(&r, &(w().item_say)(&name, i + 1, &clock(place.start)), Some(chosen));
            lit |= !locked && (r.hovered() || r.dragged() || r.has_focus());
            if r.clicked() && self.choose(ui, g, thing(*i)) {
                act = Some(n.show(r.interact_pointer_pos().unwrap_or(b.center())));
            }
            // Where it is pulled to, in running time.
            let mut to = None;
            if taken(&r) {
                self.held_item = Some((lane, g.cuts.run_of(place)));
            }
            busy |= r.dragged();
            if let (Some(at), Some((_, was))) = (pulled_along(&r, s.x(place.start)), &self.held_item) {
                to = Some(moved(n, was, g.cuts.run(s.t(at)), &(0..whole)));
            }
            if !locked {
                r.on_hover_cursor(CursorIcon::Grab);
            }
            let width = 9.0f32.min(b.width() / 4.0);
            for start in [true, false].into_iter().filter(|_| !locked) {
                let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
                let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
                if !grip.intersects(ui.clip_rect()) {
                    continue;
                }
                let r = ui.interact(grip, id((lane, i, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = match (notes, start) { (true, true) => w().note_start, (true, false) => w().note_end, (false, true) => w().item_start, (false, false) => w().item_end }(i + 1);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                lit |= r.hovered() || r.dragged();
                if taken(&r) {
                    self.held_item = Some((lane, g.cuts.run_of(place)));
                }
                busy |= r.dragged();
                if let (Some(at), Some((_, was))) = (pulled_along(&r, s.x(if start { place.start } else { place.end })), &self.held_item) {
                    let t = g.cuts.run(s.t(at));
                    let t = n.near_run(t).unwrap_or(t);
                    let least = Item::LEAST.min(was.end - was.start);
                    to = Some(if start { t.clamp(0, was.end - least)..was.end } else { was.start..t.clamp(was.start + least, whole) });
                }
            }
            if let Some(to) = to.map(|to| g.cuts.place_of(&to)) {
                self.chosen.set(thing(*i));
                act = Some(if notes { Act::Note(*i, to) } else { Act::Item(*i, to) });
            }
            let ink = bar(p, b, lane.color(), State { chosen, lit, faint: lane.of(&g.rows).hidden });
            if lit {
                grips(p, b, 12.0, c.ink);
            }
            label(p, b.intersect(ui.clip_rect()), if lit { 12.0 } else { 9.0 }, &short, ink, |at, c| icon(p, sign, at, 14.0, c), 14.0);
        }
        if !busy && self.held_item.as_ref().is_some_and(|h| h.0 == lane) {
            self.held_item = None;
        }
        act
    }

    /// C10. The pressed shortcuts. Only their ends can be pulled: when somebody
    /// pressed them stays as it is. Hidden ones are faint, and stand where the
    /// others leave room. Without any, a small mark is left to click on.
    pub(super) fn shortcuts(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let whole = g.cuts.run(g.cuts.length());
        let locked = g.locked(Lane::Keys);
        let (mut act, mut busy) = (None, false);
        for (i, k) in g.keys.iter().enumerate() {
            const MARK: f32 = 23.0;
            let (place, number) = (&k.place, k.number);
            let mut b = Rect::from_x_y_ranges(s.x(place.start) + 0.5..=s.x(place.end) - 0.5, row.y_range());
            if k.hidden {
                let r = free(g.keys, i);
                let left = s.x(if r.is_empty() { place.start } else { r.start }) + 0.5;
                let least = b.width().min(MARK);
                b = Rect::from_x_y_ranges(left..=(s.x(r.end) - 0.5).max(left + least), row.y_range());
            }
            if !b.intersects(ui.clip_rect()) {
                continue;
            }
            let keys = g.presses[number].keys.join("+");
            let chosen = self.chosen.has(Thing::Key(number));
            let mut lit = chosen;
            let r = ui.interact(b, id(("key", number)), if locked { Sense::hover() } else { Sense::click() });
            named(&r, &(w().key_say)(&keys, &clock(place.start), k.hidden), Some(chosen));
            lit |= !locked && (r.hovered() || r.has_focus());
            if r.clicked() && self.choose(ui, g, Thing::Key(number)) {
                act = Some(n.show(r.interact_pointer_pos().unwrap_or(b.center())));
            }
            let width = 9.0f32.min(b.width() / 4.0);
            for start in [true, false].into_iter().filter(|_| !locked && !k.hidden) {
                let x = if start { b.left() + width / 2.0 } else { b.right() - width / 2.0 };
                let grip = Rect::from_center_size(pos2(x, b.center().y), vec2(width, b.height()));
                if !grip.intersects(ui.clip_rect()) {
                    continue;
                }
                let r = ui.interact(grip, id(("key end", number, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = if start { w().key_start } else { w().key_end }(i + 1);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                lit |= r.hovered() || r.dragged();
                if taken(&r) {
                    self.held_item = Some((Lane::Keys, g.cuts.run_of(place)));
                }
                busy |= r.dragged();
                if let (Some(at), Some((_, was))) = (pulled_along(&r, s.x(if start { place.start } else { place.end })), &self.held_item) {
                    let t = g.cuts.run(s.t(at));
                    let t = n.near_run(t).unwrap_or(t);
                    let least = Item::LEAST.min(was.end - was.start);
                    let to = if start { t.clamp(0, was.end - least)..was.end } else { was.start..t.clamp(was.start + least, whole) };
                    self.chosen.set(Thing::Key(number));
                    act = Some(Act::Key(number, g.cuts.place_of(&to)));
                }
            }
            let ink = bar(p, b, c.keys, State { chosen, lit, faint: g.rows.keys.hidden || k.hidden });
            if lit && !k.hidden {
                grips(p, b, 12.0, c.ink);
            }
            label(p, b.intersect(ui.clip_rect()), if lit { 12.0 } else { 9.0 }, &keys, ink, |at, c| icon(p, if k.hidden { Icon::EyeOff } else { Icon::Press }, at, 14.0, c), 14.0);
        }
        if !busy && self.held_item.as_ref().is_some_and(|h| h.0 == Lane::Keys) {
            self.held_item = None;
        }
        act
    }

    /// L5. What the camera shows, from when to when.
    pub(super) fn parts(&mut self, ui: &Ui, row: Rect, n: &Now, track: &Track) -> Option<Act> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let locked = g.locked(Lane::Camera);
        let mut act = None;
        let all = spans(track.parts, g.cuts);
        for (i, span) in &all {
            let view = track.parts[*i].view;
            let block = Rect::from_x_y_ranges(s.x(span.start)..=s.x(span.end), row.y_range());
            let block = block.shrink2(vec2(1.0_f32.min(block.width() / 4.0), 0.0));
            if !block.intersects(ui.clip_rect()) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Part(*i));
            let mut lit = chosen;
            let r = ui.interact(block, id(("part", *i, span.start)), if locked { Sense::hover() } else { Sense::click() });
            named(&r, &(w().part_say)(i + 1, &clock(span.start), camera::name(view)), Some(chosen));
            lit |= !locked && (r.hovered() || r.has_focus());
            if r.clicked() {
                self.strip = Lane::Camera;
                if self.choose(ui, g, Thing::Part(*i)) {
                    act = Some(n.show(r.interact_pointer_pos().unwrap_or(block.center())));
                }
            }
            let hidden = view == View::Screen;
            let faint = g.rows.camera.hidden || hidden;
            let ink = bar(p, block, c.camera, State { chosen, lit, faint });
            let seen = block.intersect(ui.clip_rect());
            label(p, seen, 10.0, if hidden { w().camera_hidden } else { camera::name(view) }, ink, |at, c| camera::pictogram(p, at, view, c), 22.0);
        }
        // Where the camera was not on, only the screen can show.
        for (k, clip) in g.cuts.clips().iter().enumerate() {
            let mut from = clip.start;
            let ends = track.filmed.iter().map(|f| (f.start, f.end)).chain([(clip.end, clip.end)]);
            for (a, b) in ends {
                let to = a.min(clip.end);
                if to > from {
                    let gap = Rect::from_x_y_ranges(s.x(g.cuts.video_in(k, from))..=s.x(g.cuts.video_in(k, to)), row.y_range());
                    p.rect_filled(gap, 3.0, c.ground.gamma_multiply(0.88));
                    if gap.intersect(ui.clip_rect()).width() > 80.0 {
                        p.text(gap.intersect(ui.clip_rect()).center(), Align2::CENTER_CENTER, w().no_camera, FontId::proportional(11.0), c.dim);
                    }
                }
                from = from.max(b);
            }
        }
        if locked {
            return act;
        }
        // The borders between them, above everything else.
        for (k, two) in all.windows(2).enumerate() {
            let (i, t) = (two[1].0, two[1].1.start);
            let x = s.x(t);
            // A border that was cut away is not at its own moment any more.
            if i == 0 || g.cuts.video(track.parts[i].start) != Some(t) || !row.x_range().contains(x) {
                continue;
            }
            let grip = Rect::from_center_size(pos2(x, row.center().y), vec2(10.0, row.height()));
            let r = ui.interact(grip, id(("border", k)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, w().part_border));
            if r.hovered() || r.dragged() {
                p.rect_filled(grip.shrink2(vec2(3.0, 1.0)), 2.0, c.accent);
            }
            if let Some(at) = pulled_along(&r, x) {
                let to = g.cuts.run(s.t(at));
                let to = n.near_run(to).unwrap_or(to);
                // Not past the parts that show beside it.
                let (least, most) = (g.cuts.run(two[0].1.start) + CameraLook::LEAST, g.cuts.run(two[1].1.end) - CameraLook::LEAST);
                act = Some(Act::Part { before: two[0].0, i, to: g.cuts.recording_start(g.cuts.wait(to.min(most).max(least))) });
            }
        }
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_hidden_shortcuts_stand_where_there_is_room() {
        let all: Vec<Shortcut> = [(0..30, false), (50..80, false), (10..40, true), (35..90, true), (60..75, true)].into_iter().enumerate().map(|(number, (place, hidden))| Shortcut { number, place, presses: vec![], hidden }).collect();
        // Up to the next hidden one, before one that shows, and nowhere at all.
        assert_eq!((free(&all, 2), free(&all, 3)), (30..35, 35..50));
        assert!(free(&all, 4).is_empty());
    }
}
