//! E1, E2, E6. The segments of the video, their ends, and what was cut out
//! between them.

use super::super::chosen::Thing;
use super::{Act, Lane, Now, Pull, SNAP, Timeline, grips, id, length, times};
use crate::theme::{colors, medium, mix, named, pulled, sign};
use crate::words::editor as w;
use eframe::egui::{self, Align2, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

pub const CORNERS: f32 = 9.0;

impl Timeline {
    pub(super) fn video(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let act = self.clips(ui, row, n);
        let act = self.ends(ui, row, n).or(act);
        self.joins(ui, row, n).map(Act::BringBack).or(act)
    }

    fn clips(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s, p) = (n.g, &n.s, ui.painter());
        let mut act = None;
        let all = g.cuts.clips();
        for (i, c) in all.iter().enumerate() {
            let place = g.cuts.place(i);
            let body = Rect::from_x_y_ranges(s.x(place.start)..=s.x(place.end), row.y_range());
            if !body.intersects(ui.clip_rect()) {
                continue;
            }
            let body = if all.len() > 1 { body.shrink2(vec2(1.0_f32.min(body.width() / 4.0), 0.0)) } else { body };
            let chosen = self.chosen.has(Thing::Clip(i));
            let mut lit = chosen;
            if !self.scissors {
                let r = ui.interact(body, id(("clip", i)), if g.locked(Lane::Video) { Sense::hover() } else { Sense::click() });
                named(&r, &(w().segment_say)(i + 1, all.len(), &length(c.length()), &times(c.speed)), Some(chosen));
                lit |= (r.hovered() || r.has_focus()) && !g.locked(Lane::Video);
                if r.clicked() {
                    self.strip = Lane::Video;
                    if self.choose(ui, g, Thing::Clip(i)) {
                        act = Some(n.show(r.interact_pointer_pos().unwrap_or(body.center())));
                    }
                }
            }
            p.rect_filled(body, CORNERS, if lit { mix(colors().clip, colors().ink, 0.06) } else { colors().clip });
            let origin = self.pull.as_ref().filter(|p| p.clip == i).map_or(c.start, |p| p.from);
            let pictures = self.pictures(p, body, n, i, origin);
            if lit && pictures {
                p.rect_filled(body, CORNERS, Color32::from_white_alpha(22));
            }
            p.rect_stroke(body, CORNERS, Stroke::new(1.0, colors().ink.gamma_multiply(0.16)), StrokeKind::Inside);
            // Clicks, as far as single ones can be seen.
            let mut free = f32::MIN;
            let from = g.clicks.partition_point(|t| *t < c.start);
            for t in g.clicks[from..].iter().take_while(|t| **t < c.end) {
                let x = s.x(g.cuts.video_in(i, *t));
                if x > free && row.x_range().contains(x) {
                    let at = pos2(x, row.bottom() - 7.0);
                    if pictures {
                        // They must be seen on any picture.
                        p.circle_filled(at, 3.2, Color32::from_black_alpha(170));
                        p.circle_filled(at, 1.8, Color32::WHITE);
                    } else {
                        p.circle_filled(at, 1.8, colors().text.gamma_multiply(0.7));
                    }
                    free = x + 4.0;
                }
            }
            if chosen {
                p.rect_stroke(body, CORNERS, Stroke::new(2.0, colors().accent), StrokeKind::Inside);
            }
            if lit && pictures && body.width() > 24.0 {
                for x in [body.left() + 5.5, body.right() - 5.5] {
                    p.rect_filled(Rect::from_center_size(pos2(x, body.center().y), vec2(7.0, 24.0)), 3.5, Color32::from_black_alpha(170));
                }
            }
            if lit {
                grips(p, body, 18.0, if pictures { Color32::WHITE } else { colors().ink });
            }
            // The numbers stay in view while a part of the segment does.
            let seen = body.intersect(ui.clip_rect());
            let long = length(c.length());
            let texts = if c.speed == 1.0 { vec![long] } else { vec![format!("{} · {long}", times(c.speed)), times(c.speed)] };
            let fits = |t: &String| p.layout_no_wrap(t.clone(), medium(11.0), colors().text).size().x + 32.0 < seen.width();
            if let Some(t) = texts.iter().find(|t| fits(t)) {
                sign(p, seen.min + vec2(9.0, 6.0), Align2::LEFT_TOP, t, 11.0);
            }
        }
        act
    }

    /// The ends of the segments can be pulled, from inside each segment.
    fn ends(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s) = (n.g, &n.s);
        let mut act = None;
        let mut held = false;
        let last = g.cuts.clips().len() - 1;
        for (i, c) in g.cuts.clips().iter().enumerate().filter(|_| !self.scissors && !g.locked(Lane::Video)) {
            let place = g.cuts.place(i);
            let (a, b) = (s.x(place.start), s.x(place.end));
            for start in [true, false] {
                let at = if start { a } else { b };
                let width = 10.0f32.min((b - a) / 3.0);
                // Both ends of the video can also be caught from beside them.
                let more = if start && i == 0 || !start && i == last { 7.0 } else { 0.0 };
                let x = if start { at - more..=at + width } else { at - width..=at + more };
                let grip = Rect::from_x_y_ranges(x, row.y_range());
                if !grip.intersects(ui.clip_rect()) {
                    continue;
                }
                let r = ui.interact(grip, id(("grip", i, start)), Sense::drag()).on_hover_cursor(CursorIcon::ResizeHorizontal);
                let name = if start { (w().segment_start)(i + 1) } else { (w().segment_end)(i + 1) };
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                if r.hovered() || r.dragged() {
                    let line = Rect::from_center_size(pos2(if start { at + 3.0 } else { at - 3.0 }, row.center().y), vec2(4.0, row.height() - 10.0));
                    ui.painter().rect_filled(line, 2.0, colors().accent);
                }
                if r.drag_started() {
                    self.pull = Some(Pull { clip: i, start, fixed: if start { b } else { a } - s.line.left(), scale: s.k, from: c.start });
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

    /// How much was cut out, at the foot of each join. A click brings it back.
    fn joins(&self, ui: &Ui, row: Rect, n: &Now) -> Option<usize> {
        let (g, s, p, c) = (n.g, &n.s, ui.painter(), colors());
        let free_to_change = !self.scissors && !g.locked(Lane::Video);
        let mut clicked = None;
        let mut free = f32::MIN;
        for i in 0..=g.cuts.clips().len() {
            let gap = g.cuts.missing(i);
            let missing = gap.end - gap.start;
            if missing < 50_000_000 {
                continue;
            }
            let x = s.x(if i == 0 { 0 } else { g.cuts.place(i - 1).end });
            if !row.x_range().contains(x) {
                continue;
            }
            let text = p.layout_no_wrap(format!("−{}", length(missing)), medium(10.5), c.text);
            let half = text.size().x / 2.0 + 6.0;
            let y = row.bottom() - 11.0;
            let middle = x.clamp(row.left() + half + 2.0, s.line.right() - half + 6.0);
            // Joins very close to each other only get a dot.
            let small = middle - half < free;
            let chip = if small { Rect::from_center_size(pos2(x, y), vec2(10.0, 14.0)) } else { Rect::from_center_size(pos2(middle, y), vec2(half * 2.0, 16.0)) };
            // Closer still, and it would hide the number before it.
            if small && chip.left() < free {
                continue;
            }
            free = free.max(chip.right() + 3.0);
            let r = ui.interact(chip, id(("join", i)), if free_to_change { Sense::click() } else { Sense::hover() });
            let say = (w().cut_out)(&length(missing));
            named(&r, &say, None);
            let on = free_to_change && (r.hovered() || r.has_focus());
            if small {
                p.circle(chip.center(), if on { 4.5 } else { 3.5 }, if on { c.accent } else { c.dim }, Stroke::new(1.5, c.panel));
            } else {
                p.rect(chip, 6.0, if on { c.accent } else { c.panel }, Stroke::new(1.0, if on { c.accent } else { c.track }), StrokeKind::Inside);
                p.galley_with_override_text_color(chip.center() - text.size() / 2.0, text, if on { c.on_accent } else { c.text });
            }
            if free_to_change && r.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(say).clicked() {
                clicked = Some(i);
            }
        }
        clicked
    }
}
