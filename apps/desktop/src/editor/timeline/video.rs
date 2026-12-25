//! E1, E2, E6, E20. The segments of the video and the title cards between them,
//! their ends, and what was cut out.

use super::super::chosen::Thing;
use super::{Act, GAP, Lane, Now, Pull, SNAP, Timeline, grips, id, length, times};
use crate::icons::{Icon, icon};
use crate::theme::{by_keys, colors, cut_off, gradient, medium, mix, named, on_background, pulled, pulled_along, sign, strong};
use crate::words::editor as w;
use eframe::egui::{self, Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use swoomo_project::Title;

pub const CORNERS: f32 = 9.0;

/// What a title card looks like: its background, its words as far as there is
/// room, and how long it shows. It is faint while it is pulled somewhere else.
fn look(ui: &Ui, p: &Painter, body: Rect, title: &Title, words: &str, long: &str, faint: bool) {
    gradient(p, body, CORNERS, title.background);
    let [r, g, b] = on_background(title.background);
    let ink = Color32::from_rgb(r, g, b);
    // They stay in view while a part of the card does.
    let seen = body.intersect(p.clip_rect());
    let fits = p.layout_no_wrap(long.into(), medium(11.0), ink).size().x + 32.0 < seen.width();
    let number = if fits { sign(p, seen.min + vec2(9.0, 6.0), Align2::LEFT_TOP, long, 11.0).right() } else { seen.left() };
    const SIGN: f32 = 15.0;
    let room = seen.width() - 2.0 * 14.0 - SIGN - 5.0;
    let text = (room > 24.0 && !words.is_empty()).then(|| cut_off(ui, words, strong(12.0), ink, room));
    let half = text.as_ref().map_or(SIGN, |t| SIGN + 5.0 + t.size().x) / 2.0;
    // In the middle, or below the length if that is in the way.
    let lower = if seen.center().x - half < number + 6.0 { 10.0 } else { 0.0 };
    let middle = pos2(seen.center().x, (body.center().y + lower).min(body.bottom() - 10.0));
    if seen.width() > 2.0 * half + 5.0 {
        icon(p, Icon::Title, pos2(middle.x - half + SIGN / 2.0, middle.y), SIGN, ink);
        if let Some(text) = text {
            p.galley(pos2(middle.x - half + SIGN + 5.0, middle.y - text.size().y / 2.0), text, ink);
        }
    }
    if faint {
        p.rect_filled(body, CORNERS, colors().panel.gamma_multiply(0.6));
    }
}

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
            if let Some(title) = &c.title {
                act = self.card(ui, body, n, i, title).or(act);
                continue;
            }
            let chosen = self.chosen.has(Thing::Clip(i));
            let (number, count) = g.cuts.number(i);
            let r = ui.interact(body, id(("clip", i)), if g.locked(Lane::Video) { Sense::hover() } else { Sense::click() });
            named(&r, &(w().segment_say)(number, count, &length(c.length()), &times(c.speed)), Some(chosen));
            let lit = chosen || (r.hovered() || r.has_focus()) && !g.locked(Lane::Video);
            if r.clicked() {
                self.strip = Lane::Video;
                if self.choose(ui, g, Thing::Clip(i)) {
                    act = Some(n.show(r.interact_pointer_pos().unwrap_or(body.center())));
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

    /// E20. A title card, in its own colours. It can be pulled to another place.
    fn card(&mut self, ui: &Ui, body: Rect, n: &Now, i: usize, title: &Title) -> Option<Act> {
        let (g, p, locked) = (n.g, ui.painter(), n.g.locked(Lane::Video));
        let mut act = None;
        let chosen = self.chosen.has(Thing::Clip(i));
        let words = title.text.words.split_whitespace().take(12).collect::<Vec<_>>().join(" ");
        let long = length(title.length);
        let r = ui.interact(body, id(("clip", i)), if locked { Sense::hover() } else { Sense::click_and_drag() });
        let (number, count) = g.cuts.number(i);
        named(&r, &(w().title_say)(number, count, &long, &words), Some(chosen));
        let lit = chosen || (r.hovered() || r.has_focus()) && !locked;
        if r.clicked() {
            self.strip = Lane::Video;
            if self.choose(ui, g, Thing::Clip(i)) {
                act = Some(n.show(r.interact_pointer_pos().unwrap_or(body.center())));
            }
        }
        // With the keys, it goes on from where it is, and takes the focus along.
        if self.follow && chosen && !r.has_focus() {
            r.request_focus();
        }
        if let Some(by) = by_keys(&r, true) {
            let place = g.cuts.place(i);
            let from = n.s.x(if by.x < 0.0 { place.start } else { place.end });
            self.chosen.set(Thing::Clip(i));
            self.follow = true;
            act = Some(Act::MoveTitle(i, n.s.t(from + by.x).clamp(0, g.cuts.length())));
        }
        let goes = pulled(&r, body.min).zip(ui.input(|i| i.pointer.interact_pos())).map(|(corner, at)| {
            let t = n.s.t(at.x).clamp(0, g.cuts.length());
            (corner, n.near(t, [g.now, g.cuts.length()].into_iter()).unwrap_or(t))
        });
        if goes.is_some() && !chosen {
            self.chosen.set(Thing::Clip(i));
        }
        if let Some((_, t)) = goes.filter(|_| r.drag_stopped()) {
            act = Some(Act::MoveTitle(i, t));
        }
        look(ui, p, body, title, &words, &long, goes.is_some());
        if lit {
            p.rect_filled(body, CORNERS, Color32::from_white_alpha(22));
        }
        p.rect_stroke(body, CORNERS, Stroke::new(1.0, colors().ink.gamma_multiply(0.16)), StrokeKind::Inside);
        if chosen {
            p.rect_stroke(body, CORNERS, Stroke::new(2.0, colors().accent), StrokeKind::Inside);
        }
        if lit && goes.is_none() && body.width() > 24.0 {
            for x in [body.left() + 5.5, body.right() - 5.5] {
                p.rect_filled(Rect::from_center_size(pos2(x, body.center().y), vec2(7.0, 24.0)), 3.5, Color32::from_black_alpha(170));
            }
            grips(p, body, 18.0, Color32::WHITE);
        }
        if let Some((corner, t)) = goes {
            // Above everything: the card in the hand, and where it would go.
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let mut front = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, id("card in the hand"))).with_clip_rect(ui.clip_rect());
            front.set_opacity(0.85);
            let hand = Rect::from_min_size(corner, body.size());
            look(ui, &front, hand, title, &words, &long, false);
            front.rect_stroke(hand, CORNERS, Stroke::new(2.0, colors().accent), StrokeKind::Inside);
            let place = g.cuts.place(i);
            if !(place.start..=place.end).contains(&t) {
                front.set_opacity(1.0);
                let line = Rect::from_center_size(pos2(n.s.x(t), body.center().y), vec2(4.0, body.height() + 2.0 * GAP));
                front.rect(line, 2.0, colors().accent, Stroke::new(1.5, colors().panel), StrokeKind::Outside);
            }
        }
        act
    }

    /// The ends of the segments and cards can be pulled, from inside each one.
    fn ends(&mut self, ui: &Ui, row: Rect, n: &Now) -> Option<Act> {
        let (g, s) = (n.g, &n.s);
        let mut act = None;
        let mut held = false;
        let last = g.cuts.clips().len() - 1;
        for (i, c) in g.cuts.clips().iter().enumerate().filter(|_| !g.locked(Lane::Video)) {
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
                let number = g.cuts.number(i).0;
                let name = match (c.is_card(), start) { (false, true) => w().segment_start, (false, false) => w().segment_end, (true, true) => w().title_start, (true, false) => w().title_end }(number);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &name));
                if r.hovered() || r.dragged() {
                    let line = Rect::from_center_size(pos2(if start { at + 3.0 } else { at - 3.0 }, row.center().y), vec2(4.0, row.height() - 10.0));
                    ui.painter().rect_filled(line, 2.0, colors().accent);
                }
                if r.drag_started() {
                    self.pull = Some(Pull { clip: i, start, fixed: if start { b } else { a } - s.line.left(), scale: s.k, from: c.start });
                }
                held |= r.dragged();
                if let Some(edge) = pulled_along(&r, at) {
                    let away = |from: f32| (f64::from(from) / f64::from(s.k) * f64::from(c.speed) * 1e9) as i64;
                    let near = if n.snapping { away(SNAP) } else { 0 };
                    if c.is_card() {
                        // Half and whole seconds are easy to find.
                        const HALF: i64 = 500_000_000;
                        let long = away(if start { b - edge } else { edge - a });
                        let goal = (long + HALF / 2) / HALF * HALF;
                        act = Some(Act::TitleLength(i, if (goal - long).abs() < near { goal } else { long }));
                        continue;
                    }
                    let to = if start { c.end - away(b - edge) } else { c.start + away(edge - a) };
                    // Markers, and the edge of what is missing.
                    let missing = if start { g.cuts.room(i).start } else { g.cuts.room(i).end };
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
        let free_to_change = !g.locked(Lane::Video);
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
