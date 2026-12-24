//! E6. Small pictures of the video in its segments, and one under the mouse.

use super::video::CORNERS;
use super::{Now, Timeline, clock, id};
use crate::theme::{colors, sign};
use eframe::egui::epaint::RectShape;
use eframe::egui::{self, Align2, Color32, Painter, Rect, Response, Role, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};

/// The picture under the mouse fits into this, usually and in a small window.
const UNDER: [egui::Vec2; 2] = [vec2(192.0, 120.0), vec2(128.0, 80.0)];
/// The mouse has to stay this long, in seconds.
const DELAY: f64 = 0.15;

/// The moment that shows for `t`: one of a few, so that the same pictures can
/// be used again when the timeline looks closer or moves. `step` is the time
/// from one picture to the next.
fn moment(t: i64, step: i64, start: i64, end: i64) -> i64 {
    let mut grid = 100_000_000;
    while grid * 2 <= step {
        grid *= 2;
    }
    // Nothing that was cut out may show.
    ((t + grid / 2) / grid * grid).clamp(start, (end - 1).max(start))
}

impl Timeline {
    /// Fills a segment with pictures, side by side. The first one begins at
    /// `origin`, a moment of the recording. Returns whether there are any.
    pub(super) fn pictures(&self, p: &Painter, body: Rect, n: &Now, i: usize, origin: i64) -> bool {
        let Some(little) = n.g.little else { return false };
        let clip = &n.g.cuts.clips()[i];
        let (width, height) = n.g.shape;
        let wide = (body.height() * width / height.max(1.0)).clamp(16.0, 600.0).round();
        // Time of the recording for each pixel.
        let time = f64::from(clip.speed) * 1e9 / f64::from(n.s.k);
        let step = (f64::from(wide) * time) as i64;
        // From the end that stays where it is while the other one is pulled.
        let place = n.g.cuts.place(i);
        let left = n.s.x(place.start) + ((origin - clip.start) as f64 / time) as f32;
        let seen = body.intersect(p.clip_rect());
        let number = |x: f32| ((x - left) / wide).floor() as i64;
        let mut any = false;
        for j in number(seen.left())..=number(seen.right()) {
            let r = Rect::from_min_size(pos2(left + j as f32 * wide, body.top()), vec2(wide, body.height()));
            let part = p.with_clip_rect(r.intersect(seen));
            if !part.clip_rect().is_positive() {
                continue;
            }
            let Some(t) = little.tile(moment(origin + j * step, step, clip.start, clip.end), step.max(500_000_000)) else { continue };
            any = true;
            // Another section of the recording can have another shape. It fills
            // the place then, and loses its edges.
            let k = t.aspect_ratio() / r.aspect_ratio();
            let (u, v) = (0.5 / k.max(1.0), 0.5 * k.min(1.0));
            let at = |x: f32| 0.5 + ((x - r.left()) / wide * 2.0 - 1.0) * u;
            // The whole segment each time, so that its corners are round.
            let uv = Rect::from_x_y_ranges(at(body.left())..=at(body.right()), 0.5 - v..=0.5 + v);
            part.add(RectShape::filled(body, CORNERS, Color32::WHITE).with_texture(t.id(), uv));
            part.vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, Color32::from_black_alpha(70)));
        }
        any
    }

    /// The picture that a click would show, above the timeline.
    pub(super) fn under_mouse(&mut self, ui: &Ui, back: &Response, n: &Now, area: Rect) {
        let (at, down, now) = ui.input(|i| (i.pointer.hover_pos(), i.pointer.any_down(), i.time));
        if down {
            self.clicked = at;
        } else if self.clicked.is_some_and(|c| at.is_none_or(|at| at.distance(c) > 6.0)) {
            self.clicked = None;
        }
        let over = at.filter(|at| area.contains(*at) && back.contains_pointer() && self.clicked.is_none() && n.s.t(at.x) <= n.g.cuts.length() && at.x >= n.s.x(0));
        // E20. A title card shows its colours and words by itself.
        let over = over.filter(|at| n.g.cuts.card_at(n.moment(*at)).is_none());
        let (Some(at), Some(little)) = (over, n.g.little) else {
            self.over = None;
            return;
        };
        let waited = now - *self.over.get_or_insert(now);
        let t = n.moment(at);
        let shape = vec2(n.g.shape.0, n.g.shape.1);
        let most = UNDER[usize::from(n.g.small)];
        let size = (shape * (most / shape).min_elem()).max(vec2(48.0, 24.0)).round();
        // As sharp as the screen.
        let rows = (size.y * ui.ctx().pixels_per_point()).round() as u32;
        let ready = little.under(n.g.cuts.recording(t.min(n.g.cuts.length() - 1)), rows);
        if waited < DELAY {
            ui.ctx().request_repaint_after_secs((DELAY - waited) as f32);
            return;
        }
        let Some(picture) = ready else { return };
        let x = n.s.x(t);
        ui.painter().with_clip_rect(area).vline(x, area.top() + 10.0..=area.bottom(), Stroke::new(1.0, colors().ink.gamma_multiply(0.45)));
        let window = ui.ctx().content_rect();
        let left = (x - size.x / 2.0).clamp(window.left() + 6.0, (window.right() - 6.0 - size.x).max(window.left() + 6.0));
        let place = Rect::from_min_size(pos2(left.round(), (area.top() - 8.0 - size.y).round()), size);
        egui::Area::new(id("under the mouse")).order(egui::Order::Tooltip).interactable(false).fixed_pos(place.min).show(ui.ctx(), |ui| {
            let (r, says) = ui.allocate_exact_size(size, egui::Sense::hover());
            let p = ui.painter();
            p.add(ui.ctx().global_style().visuals.popup_shadow.as_shape(r, 8.0));
            egui::Image::new((picture.id(), size)).corner_radius(8.0).paint_at(ui, r);
            p.rect_stroke(r, 8.0, Stroke::new(1.5, colors().panel), StrokeKind::Outside);
            p.rect_stroke(r.expand(1.5), 9.5, Stroke::new(1.0, colors().track), StrokeKind::Outside);
            let time = clock(t);
            sign(p, r.center_bottom() - vec2(0.0, 6.0), Align2::CENTER_BOTTOM, &time, 11.0);
            says.widget_info(|| WidgetInfo::labeled(Role::Image, true, (crate::words::editor().picture_at)(&time)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e6_the_same_pictures_are_used_again() {
        const S: i64 = 1_000_000_000;
        let all = |step: i64| (0..40).map(|j| moment(j * step, step, 0, 60 * S)).collect::<std::collections::BTreeSet<_>>();
        // A little closer or wider needs only few new ones.
        assert!(all(S * 21 / 20).intersection(&all(S)).count() > 20);
        for step in [S / 7, S, 3 * S] {
            let v: Vec<i64> = (0..9).map(|j| moment(j * step, step, 0, 60 * S)).collect();
            assert!(v.windows(2).all(|w| w[0] < w[1]), "each one shows another moment: {v:?}");
        }
        // Never what was cut out.
        assert_eq!((moment(5 * S, S, 5 * S + 7, 9 * S), moment(10 * S, S, 5 * S, 9 * S)), (5 * S + 7, 9 * S - 1));
    }
}
