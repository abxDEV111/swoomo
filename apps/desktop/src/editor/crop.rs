//! E8. Hides the edges of the picture. While this is open, the preview shows
//! the whole recording, with what will be hidden in the dark.

use super::panel::{body, head};
use crate::icons::{Icon, icon};
use crate::theme::{self, PIXELS, button, colors, dim, heading, number, primary, segments, strong};
use crate::words::{editor as w, numbers};
use eframe::egui::{self, Color32, CursorIcon, FontId, Key, Painter, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use swoomo_project::Crop;

const WHOLE: Crop = Crop { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };

/// Width by height. None is free, and zero that of the recording.
fn shapes() -> [(&'static str, Option<f32>); 6] {
    [(w().free, None), (w().original, Some(0.0)), ("16:9", Some(16.0 / 9.0)), ("1:1", Some(1.0)), ("4:5", Some(0.8)), ("9:16", Some(9.0 / 16.0))]
}

pub struct Cropping {
    crop: Crop,
    shape: usize,
}

pub enum Done {
    Keep(Option<Crop>),
    Cancel,
}

/// Moves an edge or a corner: `side` is -1, 0 or 1 across and down. `form` is
/// the width by the height to keep, both as parts of the recording's size.
fn resized(c: Crop, side: (i8, i8), to: (f32, f32), form: Option<f32>, least: f32) -> Crop {
    let axis = |side: i8, at: f32, size: f32, to: f32| match side {
        -1 => { let a = to.clamp(0.0, at + size - least); (a, at + size - a) }
        1 => (at, (to - at).clamp(least, 1.0 - at)),
        _ => (at, size),
    };
    let (x, width) = axis(side.0, c.x, c.width, to.0);
    let (y, height) = axis(side.1, c.y, c.height, to.1);
    let Some(form) = form else { return Crop { x, y, width, height } };
    // The room there is, seen from the point that stays where it is.
    let room = |side: i8, at: f32, size: f32| match side {
        -1 => at + size,
        1 => 1.0 - at,
        _ => { let middle = at + size / 2.0; 2.0 * middle.min(1.0 - middle) }
    };
    let (across, down) = (room(side.0, c.x, c.width), room(side.1, c.y, c.height));
    let want = if side.0 == 0 { height * form } else if side.1 == 0 { width } else { width.max(height * form) };
    let width = want.min(across).min(down * form).max(least.max(least * form)).min(1.0f32.min(form));
    let height = width / form;
    let place = |side: i8, at: f32, old: f32, new: f32| {
        let a = match side { -1 => at + old - new, 1 => at, _ => at + (old - new) / 2.0 };
        a.clamp(0.0, 1.0 - new)
    };
    Crop { x: place(side.0, c.x, c.width, width), y: place(side.1, c.y, c.height, height), width, height }
}

/// The largest part of `c` in this form, with the same middle.
pub(super) fn fitted(c: Crop, form: f32, least: f32) -> Crop {
    let width = c.width.min(c.height * form).max(least.max(least * form)).min(1.0f32.min(form));
    let height = width / form;
    let place = |at: f32, old: f32, new: f32| (at + (old - new) / 2.0).clamp(0.0, 1.0 - new);
    Crop { x: place(c.x, c.width, width), y: place(c.y, c.height, height), width, height }
}

/// Where the mouse can take an edge or a corner. Half of it lies inside, but in
/// a small frame there must be room left for the others, and to move it.
pub(super) fn zone(now: Rect, side: (i8, i8)) -> Rect {
    let reach = |s: i8, from: f32, to: f32| {
        let out = 11.0;
        let inner = 11.0f32.min((to - from) / 4.0);
        match s {
            -1 => from - out..=from + inner,
            1 => to - inner..=to + out,
            _ => from + inner..=to - inner,
        }
    };
    Rect::from_x_y_ranges(reach(side.0, now.left(), now.right()), reach(side.1, now.top(), now.bottom()))
}

/// Lets the mouse move a part of the picture at `place`, and pull its edges and
/// corners. Returns where it is on the screen. `names` are for the whole of it, and
/// for an edge.
pub(super) fn handles(ui: &mut Ui, place: Rect, c: &mut Crop, form: Option<f32>, least: f32, names: (&str, &'static str)) -> Rect {
    let part = |p: Pos2| ((p.x - place.left()) / place.width(), (p.y - place.top()) / place.height());
    let rect = |c: Crop| Rect::from_min_size(place.min + vec2(c.x, c.y) * place.size(), vec2(c.width, c.height) * place.size());
    let now = rect(*c);

    // First the inside, so that the handles get the mouse before it.
    let inside = ui.interact(now, ui.scope_id().with("inside"), Sense::click_and_drag()).on_hover_cursor(CursorIcon::Move);
    theme::named(&inside, names.0, None);
    if let Some(p) = theme::pulled(&inside, now.min) {
        let to = (p - place.min) / place.size();
        (c.x, c.y) = (to.x.clamp(0.0, 1.0 - c.width), to.y.clamp(0.0, 1.0 - c.height));
    }
    let sides = [(0, -1), (0, 1), (-1, 0), (1, 0), (-1, -1), (1, 1), (1, -1), (-1, 1)];
    for side in sides {
        let at = |s: i8, from: f32, to: f32| match s { -1 => from, 1 => to, _ => (from + to) / 2.0 };
        let middle = pos2(at(side.0, now.left(), now.right()), at(side.1, now.top(), now.bottom()));
        let zone = zone(now, side);
        let look = match side {
            (0, _) => CursorIcon::ResizeVertical,
            (_, 0) => CursorIcon::ResizeHorizontal,
            (a, b) if a == b => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        };
        let r = ui.interact(zone, ui.scope_id().with(side), Sense::drag()).on_hover_cursor(look);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, names.1));
        if let Some(p) = theme::pulled(&r, middle) {
            *c = resized(*c, side, part(p), form, least);
        }
    }
    rect(*c)
}

/// White squares at the corners of what can be pulled.
pub(super) fn squares(p: &Painter, r: Rect) {
    for c in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
        square(p, c);
    }
}

pub(super) fn square(p: &Painter, c: Pos2) {
    p.rect(Rect::from_center_size(c, vec2(10.0, 10.0)), 2.0, Color32::WHITE, Stroke::new(1.5, colors().accent), StrokeKind::Outside);
}

impl Cropping {
    pub fn new(now: Option<Crop>) -> Self {
        Self { crop: now.unwrap_or(WHOLE), shape: 0 }
    }

    fn form(&self, (w, h): (f32, f32)) -> Option<f32> {
        shapes()[self.shape].1.map(|r| if r == 0.0 { 1.0 } else { r * h / w })
    }

    fn result(&self) -> Done {
        let c = self.crop;
        Done::Keep((c.width < 0.999 || c.height < 0.999).then_some(c))
    }

    /// The handles, over the picture at `place`. `size` is the recording's.
    pub fn over(&mut self, ui: &mut Ui, place: Rect, size: (f32, f32)) {
        let form = self.form(size);
        let now = handles(ui, place, &mut self.crop, form, Crop::LEAST, (w().crop_frame, w().crop_edge));
        let p = ui.painter();
        let dark = Color32::from_black_alpha(165);
        for r in [
            Rect::from_min_max(place.min, pos2(place.right(), now.top())),
            Rect::from_min_max(pos2(place.left(), now.bottom()), place.max),
            Rect::from_min_max(pos2(place.left(), now.top()), now.left_bottom()),
            Rect::from_min_max(now.right_top(), pos2(place.right(), now.bottom())),
        ] {
            p.rect_filled(r, 0.0, dark);
        }
        let thin = Stroke::new(1.0, Color32::from_white_alpha(70));
        for k in [1.0 / 3.0, 2.0 / 3.0] {
            p.vline(now.left() + now.width() * k, now.y_range(), thin);
            p.hline(now.x_range(), now.top() + now.height() * k, thin);
        }
        p.rect_stroke(now, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let (c, dx, dy) = (pos2(if x == 0 { now.left() } else { now.right() }, if y == 0 { now.top() } else { now.bottom() }), 1.0 - 2.0 * x as f32, 1.0 - 2.0 * y as f32);
            let thick = Stroke::new(4.0, colors().accent);
            p.line_segment([c - vec2(2.0 * dx, 0.0), c + vec2(16.0 * dx, 0.0)], thick);
            p.line_segment([c - vec2(0.0, 2.0 * dy), c + vec2(0.0, 16.0 * dy)], thick);
        }
    }

    /// U1. The settings in the side panel: shape, exact numbers and the
    /// buttons. `keys` is false while something else is in front.
    pub fn controls(&mut self, ui: &mut Ui, size: (f32, f32), keys: bool) -> Option<Done> {
        let mut done = None;
        head(ui, |ui| {
            ui.add_space(14.0);
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            icon(ui.painter(), Icon::Crop, r.center(), 18.0, colors().text);
            ui.label(RichText::new(w().crop).font(strong(14.0)));
        }, |_| {});
        body(ui, "crop", |ui| {
            ui.label(dim(w().crop_info));
            heading(ui, w().shape);
            let before = self.shape;
            let all: Vec<(usize, &str)> = shapes().iter().enumerate().map(|(i, s)| (i, s.0)).collect();
            segments(ui, &mut self.shape, &all[..3]);
            segments(ui, &mut self.shape, &all[3..]);
            if self.shape != before
                && let Some(f) = self.form(size)
            {
                self.crop = fitted(self.crop, f, Crop::LEAST);
            }
            heading(ui, w().in_pixels);
            self.numbers(ui, size);
            if ui.add_enabled_ui(self.crop != WHOLE, |ui| button(ui, w().show_everything)).inner.clicked() {
                (self.crop, self.shape) = (WHOLE, 0);
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if primary(ui, w().done).on_hover_text(numbers().enter).clicked() {
                    done = Some(self.result());
                }
                if button(ui, w().cancel).on_hover_text(numbers().escape).clicked() {
                    done = Some(Done::Cancel);
                }
            });
        });
        // Enter in a number field only finishes the number.
        if keys && !ui.ctx().text_edit_focused() {
            // U1. A button that Tab has reached gets it, such as Cancel, or the one
            // that has just opened this.
            let free = ui.memory(|m| m.focused()).is_none() || theme::steered(ui.ctx()).is_some();
            if free && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter)) {
                done = Some(self.result());
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
                done = Some(Done::Cancel);
            }
        }
        done
    }

    /// Recorded pixels, as the rest of the world counts them.
    fn numbers(&mut self, ui: &mut Ui, size: (f32, f32)) {
        let form = self.form(size);
        let c = self.crop;
        let mut now = [c.width * size.0, c.height * size.1, c.x * size.0, c.y * size.1].map(f32::round);
        let old = now;
        let names = [w().width, w().height, w().left, w().top];
        for line in [0, 2] {
            let (all, r) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            for i in [line, line + 1] {
                let half = (all.width() - 14.0) / 2.0;
                let place = Rect::from_min_size(all.min + vec2((half + 14.0) * (i % 2) as f32, 0.0), vec2(half, all.height()));
                let field = place.with_min_x(place.right() - 58.0);
                let name = theme::fitted(ui, names[i], &[12.5, 11.5, 10.5].map(FontId::proportional), colors().text, field.left() - place.left() - 4.0);
                ui.painter().galley(place.left_center() - vec2(0.0, name.size().y / 2.0), name, colors().text);
                let most = if i % 2 == 0 { size.0 } else { size.1 };
                let least = if i < 2 { (most * Crop::LEAST).ceil() } else { 0.0 };
                let middle = egui::Layout::centered_and_justified(egui::Direction::LeftToRight);
                ui.scope_builder(UiBuilder::new().max_rect(field).id_salt(r.id.with(i)).layout(middle), |ui| {
                    number(ui, field.size(), &mut now[i], least..=most, PIXELS, None).widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, names[i]));
                });
            }
        }
        if now != old {
            let [w, h, x, y] = now;
            if (w, h) != (old[0], old[1]) {
                let side = (i8::from(w != old[0]), i8::from(h != old[1]));
                self.crop = resized(c, side, (c.x + w / size.0, c.y + h / size.1), form, Crop::LEAST);
            } else {
                (self.crop.x, self.crop.y) = ((x / size.0).min(1.0 - c.width), (y / size.1).min(1.0 - c.height));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crop(x: f32, y: f32, width: f32, height: f32) -> Crop {
        Crop { x, y, width, height }
    }

    fn near(a: Crop, b: Crop) -> bool {
        [a.x - b.x, a.y - b.y, a.width - b.width, a.height - b.height].iter().all(|v| v.abs() < 1e-4)
    }

    #[test]
    fn e8_edges_move_alone_and_stop_at_the_picture() {
        let c = crop(0.2, 0.2, 0.6, 0.6);
        assert!(near(resized(c, (-1, 0), (0.4, 0.9), None, Crop::LEAST), crop(0.4, 0.2, 0.4, 0.6)));
        assert!(near(resized(c, (1, 1), (1.7, 0.5), None, Crop::LEAST), crop(0.2, 0.2, 0.8, 0.3)));
        assert!(near(resized(c, (-1, -1), (-3.0, 0.99), None, Crop::LEAST), crop(0.0, 0.75, 0.8, 0.05)));
    }

    #[test]
    fn e8_a_fixed_shape_stays_fixed() {
        // A square on a wide screen.
        let form = 9.0 / 16.0;
        let mut c = fitted(WHOLE, form, Crop::LEAST);
        assert!(near(c, crop(0.21875, 0.0, 0.5625, 1.0)));
        for (side, to) in [((1, 1), (0.6, 0.4)), ((-1, 0), (0.0, 0.0)), ((0, 1), (0.5, 1.5)), ((-1, -1), (0.9, 0.9)), ((1, -1), (2.0, -2.0)), ((0, -1), (0.1, 0.3))] {
            c = resized(c, side, to, Some(form), Crop::LEAST);
            assert!((c.width / c.height - form).abs() < 1e-3, "{side:?} {c:?}");
            assert!(c.x >= 0.0 && c.y >= 0.0 && c.x + c.width <= 1.0001 && c.y + c.height <= 1.0001, "{side:?} {c:?}");
            assert!(c.width >= Crop::LEAST * form && c.height >= Crop::LEAST - 1e-4, "{side:?} {c:?}");
        }
    }
}
