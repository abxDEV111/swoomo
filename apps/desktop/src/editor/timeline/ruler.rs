//! The ruler with its numbers, the white line, and the markers.

use super::super::chosen::Thing;
use super::{Act, Now, RULER, Timeline, clock, id};
use crate::icons::{Icon, icon};
use crate::theme::{colors, named, pulled_along, strong, taken};
use crate::words::editor as w;
use eframe::egui::{CornerRadius, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// How wide the flag of a marker is without a name.
pub const FLAG: f32 = 16.0;

/// The flag of a marker.
pub struct Flag {
    i: usize,
    /// In video time.
    t: i64,
    rect: Rect,
    named: bool,
}

fn name_of(name: &str) -> String {
    name.chars().take(24).collect()
}

/// Where the flags are. A name that would run into the next flag is left out.
pub fn places(ui: &Ui, field: Rect, n: &Now) -> Vec<Flag> {
    let at: Vec<(usize, i64, f32)> = n.g.markers.iter().enumerate().filter_map(|(i, m)| n.g.cuts.video(m.t).map(|t| (i, t, n.s.x(t)))).collect();
    at.iter().map(|(i, t, x)| {
        let name = name_of(&n.g.markers[*i].name);
        let full = ui.painter().layout_no_wrap(name.clone(), strong(10.5), colors().on_accent).size().x + 12.0;
        let room = at.iter().map(|a| a.2 - x).filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
        let named = !name.is_empty() && full + 2.0 < room;
        Flag { i: *i, t: *t, rect: Rect::from_min_size(pos2(*x, field.top() + 5.0), vec2(if named { full } else { FLAG }, 16.0)), named }
    }).collect()
}

/// Seconds between two numbers.
fn step(seconds: f32, width: f32) -> f32 {
    let steps = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 1800.0, 3600.0];
    steps.into_iter().find(|s| s / seconds.max(0.01) * width >= 64.0).unwrap_or(7200.0)
}

pub fn numbers(ui: &Ui, field: Rect, n: &Now, flags: &[Flag]) {
    let (s, p) = (&n.s, ui.painter());
    let seconds = n.g.cuts.length() as f32 / 1e9;
    let step = step(s.line.width() / s.k, s.line.width());
    let first = (s.left / f64::from(step)).floor().max(0.0) as u32;
    for i in first..=(seconds / step) as u32 {
        let at = i as f32 * step;
        let x = s.x((f64::from(i) * f64::from(step) * 1e9) as i64);
        let text = if step < 1.0 { clock((f64::from(at) * 1e9).round() as i64) } else { format!("{}:{:02}", at as u32 / 60, at as u32 % 60) };
        let text = p.layout_no_wrap(text, FontId::proportional(10.5), colors().dim);
        // The first one would leave the row.
        let left = if i == 0 { x } else { x - text.size().x / 2.0 };
        let place = Rect::from_min_size(pos2(left, field.top() + 6.0), text.size());
        if place.left() > field.right() {
            break;
        }
        p.vline(x, field.top() + RULER - 4.0..=field.top() + RULER - 1.0, Stroke::new(1.0, colors().track));
        if place.left() < field.left() + 2.0 || place.right() > field.right() - 2.0 || flags.iter().any(|f| f.rect.expand(4.0).intersects(place)) {
            continue;
        }
        p.galley(place.min, text, colors().dim);
    }
}

pub fn white_line(ui: &Ui, field: Rect, bottom: f32, x: f32) {
    let (p, ink) = (ui.painter(), colors().ink);
    // With an edge, because a title card or a picture can be as bright.
    p.vline(x, field.top() + 10.0..=bottom, Stroke::new(4.0, colors().panel.gamma_multiply(0.6)));
    p.vline(x, field.top() + 10.0..=bottom, Stroke::new(2.0, ink));
    p.rect_filled(Rect::from_min_size(pos2(x - 6.0, field.top() + 4.0), vec2(12.0, 14.0)), CornerRadius { nw: 4, ne: 4, sw: 6, se: 6 }, ink);
}

impl Timeline {
    /// The markers. A click goes to one, and they can be pulled.
    pub(super) fn flags(&mut self, ui: &mut Ui, video: Rect, n: &Now, flags: &[Flag]) -> Option<Act> {
        let mut act = None;
        for f in flags {
            let (g, i) = (n.g, f.i);
            if !ui.clip_rect().intersects(f.rect) {
                continue;
            }
            let chosen = self.chosen.has(Thing::Marker(i));
            let r = ui.interact(f.rect.expand2(vec2(0.0, 3.0)), id(("flag", i)), if g.frozen { Sense::hover() } else { Sense::click_and_drag() });
            let r = if g.frozen { r } else { r.on_hover_cursor(CursorIcon::Grab) };
            named(&r, &(w().marker_say)(&g.markers[i].name, &clock(f.t)), Some(chosen));
            let p = ui.painter();
            if video.bottom() > f.rect.bottom() {
                p.vline(f.rect.left() + 0.5, f.rect.top() + 6.0..=video.bottom(), Stroke::new(1.0, colors().accent.gamma_multiply(0.75)));
            }
            p.rect_filled(f.rect, CornerRadius { nw: 2, sw: 2, ne: 5, se: 5 }, colors().accent);
            if f.named {
                let name = p.layout_no_wrap(name_of(&g.markers[i].name), strong(10.5), colors().on_accent);
                p.galley(f.rect.left_center() + vec2(6.0, -name.size().y / 2.0), name, colors().on_accent);
            } else {
                icon(p, Icon::Flag, f.rect.center(), 11.0, colors().on_accent);
            }
            if chosen || !g.frozen && (r.hovered() || r.has_focus()) {
                p.rect_stroke(f.rect, CornerRadius { nw: 2, sw: 2, ne: 5, se: 5 }, Stroke::new(if chosen { 2.0 } else { 1.0 }, colors().ink), StrokeKind::Outside);
            }
            // It has another number once it has passed another one.
            if self.follow && chosen && !r.has_focus() {
                r.request_focus();
            }
            let (taken, by_key) = (taken(&r), !r.drag_started());
            if taken {
                self.follow = by_key;
                self.chosen.set(Thing::Marker(i));
            }
            if r.drag_started() || r.clicked() && self.choose(ui, g, Thing::Marker(i)) {
                act = Some(Act::To(f.t, false));
            }
            if let Some(at) = pulled_along(&r, n.s.x(f.t)) {
                let to = n.s.t(at).clamp(0, g.cuts.length() - 1);
                // It snaps to the white line, and to nothing else.
                let to = if n.snapping { super::snap(&n.s, to, std::iter::once(g.now)).unwrap_or(to) } else { to };
                act = Some(Act::Marker(i, g.cuts.recording_start(to)));
            }
        }
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ruler_stays_readable() {
        for seconds in [0.4, 7.0, 95.0, 1800.0, 20_000.0] {
            let s = step(seconds, 900.0);
            assert!(s / seconds * 900.0 >= 64.0, "{seconds}");
            assert!(seconds / s < 15.0, "{seconds}");
        }
    }
}
