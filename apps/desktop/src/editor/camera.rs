//! L5, L6. The camera in the editor: its views, its settings, and moving the
//! small box with the mouse.

use super::panel::card;
use super::timeline::clock;
use crate::theme::{ACCENT, DIM, HOVER, RAISED, TEXT, dim, heading, named, pulled, segments, slider, switch};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use swoomo_export::{Movie, SmallBox};
use swoomo_project::{BoxShape, CameraLook, Cuts, Edit, View};

/// In the order of the keys 1 to 4.
pub const VIEWS: [(View, &str, &str); 4] = [
    (View::Small, "Small box", "The camera in a small box over the screen (1)"),
    (View::Full, "Camera", "Only the camera (2)"),
    (View::Split, "Side by side", "Screen and camera side by side (3)"),
    (View::Screen, "Screen", "Only the screen (4)"),
];

pub fn name(view: View) -> &'static str {
    VIEWS.iter().find(|v| v.0 == view).map_or("", |v| v.1)
}

/// A tiny drawing of a view.
pub fn pictogram(p: &Painter, c: Pos2, view: View, color: Color32) {
    let r = Rect::from_center_size(c, vec2(22.0, 14.0));
    let line = Stroke::new(1.4, color);
    let person = |c: Pos2, s: f32| {
        p.circle_filled(c - vec2(0.0, 1.7 * s), 1.8 * s, color);
        let round = (2.0 * s) as u8;
        p.rect_filled(Rect::from_min_max(c + vec2(-3.0 * s, 0.9 * s), c + vec2(3.0 * s, 3.4 * s)), egui::CornerRadius { nw: round, ne: round, sw: 0, se: 0 }, color);
    };
    p.rect_stroke(r, 2.5, line, StrokeKind::Inside);
    match view {
        View::Small => drop(p.circle_filled(r.right_bottom() - vec2(5.4, 5.0), 2.6, color)),
        View::Full => person(c + vec2(0.0, 0.6), 1.35),
        View::Split => {
            p.vline(r.right() - 9.0, r.y_range(), line);
            person(pos2(r.right() - 4.6, c.y + 0.4), 0.75);
        }
        View::Screen => drop(p.hline(r.left() + 5.0..=r.right() - 5.0, c.y + 0.5, line)),
    }
}

/// Four buttons in a row. Returns the one that was clicked.
fn buttons(ui: &mut Ui, now: View) -> Option<View> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let width = ((ui.available_width() - 15.0) / 4.0).floor();
        for (view, name, hint) in VIEWS {
            let (r, b) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
            let on = view == now;
            let p = ui.painter();
            p.rect_filled(r, 9.0, if b.hovered() { HOVER } else { RAISED });
            if on || b.has_focus() {
                p.rect_stroke(r, 9.0, Stroke::new(if on { 2.0 } else { 1.0 }, ACCENT), StrokeKind::Inside);
            }
            let color = if on { TEXT } else { DIM };
            pictogram(p, r.center() - vec2(0.0, 7.0), view, color);
            p.text(pos2(r.center().x, r.bottom() - 11.0), Align2::CENTER_CENTER, name, FontId::proportional(10.5), color);
            named(&b, hint, Some(on));
            if b.on_hover_text(hint).clicked() {
                clicked = Some(view);
            }
        }
    });
    clicked
}

/// The settings. `now` is the white line's moment in the recording. Without
/// it, a view is chosen and has the same buttons already.
pub fn settings(ui: &mut Ui, look: &mut CameraLook, now: Option<i64>) {
    heading(ui, "CAMERA");
    if let Some(now) = now {
        ui.label(dim("From the white line on"));
        if let Some(view) = buttons(ui, look.views[look.at(now)].view) {
            look.show(now, view);
        }
    }
    let of = |v: f32| format!("{:.0}%", v * 100.0);
    if look.views.iter().any(|v| v.view == View::Small) {
        ui.label(dim("Small box. Drag it in the picture to move it"));
        segments(ui, &mut look.shape, &[(BoxShape::Circle, "Circle"), (BoxShape::Square, "Square"), (BoxShape::Wide, "Wide")]);
        slider(ui, "Size", &mut look.size, CameraLook::SIZES, &of);
        if look.shape != BoxShape::Circle {
            slider(ui, "Corners", &mut look.corners, 0.0..=1.0, &of);
        }
        slider(ui, "Shadow", &mut look.shadow, 0.0..=1.0, &of);
        switch(ui, &mut look.shrink, "Smaller during zooms");
    }
    switch(ui, &mut look.mirror, "Mirror");
    let mut delay = look.delay as f32;
    let most = CameraLook::MOST_DELAY as f32;
    slider(ui, "Delay", &mut delay, -most..=most, &|v| if v.abs() < 5.0 { "Off".into() } else { format!("{:+.0} ms", (v / 10.0).round() * 10.0) });
    if delay != look.delay as f32 {
        look.delay = (delay / 10.0).round() as i32 * 10;
    }
    if look.delay != 0 {
        ui.label(dim("Move it until the lips match the voice."));
    }
}

/// The view that is chosen on the timeline. False when it was deleted.
pub fn chosen(ui: &mut Ui, look: &mut CameraLook, cuts: &Cuts, i: usize) -> bool {
    let mut stays = true;
    card(ui, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "CAMERA VIEW");
            if let Some(t) = cuts.video(look.views[i].start) {
                ui.label(dim(format!("from {}", clock(t))));
            }
        });
        if let Some(view) = buttons(ui, look.views[i].view) {
            look.change(i, view);
            stays = false;
        } else if ui.add_enabled(look.views.len() > 1, egui::Button::new("Delete")).on_hover_text("Delete or X").clicked() {
            look.remove(i);
            stays = false;
        }
    });
    stays
}

/// The corners of the box, seen from its middle.
const SIDES: [(i8, i8); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

/// Moves and resizes the small box in the picture at `place`. `drawn` is where
/// the picture shows it, in parts of the picture. Returns whether the box was
/// only clicked.
pub fn over(ui: &mut Ui, place: Rect, movie: &Movie, edit: &mut Edit, drawn: Rect) -> bool {
    let Some(now) = movie.small_box(edit) else { return false };
    let canvas = movie.canvas(edit.crop);
    // Screen pixels for each unit of the canvas.
    let k = place.width() / canvas.0;
    let look = &edit.camera;
    let id = ui.scope_id().with("camera box");
    // A zoom may have made it smaller. While someone pulls it, the picture is a
    // little behind, so this counts from before.
    let kept = id.with("by");
    let pulling = ui.ctx().is_being_dragged(id) || SIDES.iter().any(|s| ui.ctx().is_being_dragged(id.with(s)));
    let by = ui.data(|d| d.get_temp(kept)).filter(|_| pulling).unwrap_or((drawn.height() * canvas.1 / now.area(0.0, 0.0, 1.0).height).clamp(0.3, 1.0));
    ui.data_mut(|d| d.insert_temp(kept, by));
    let rect = |b: &SmallBox, l: &CameraLook| {
        let a = b.area(l.x, l.y, by);
        Rect::from_min_size(place.min + vec2(a.x, a.y) * k, vec2(a.width, a.height) * k)
    };
    let at = rect(&now, look);
    let body = ui.interact(at, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
    named(&body, "The camera's box. Drag it to move it", None);
    let snapping = !ui.input(|i| i.modifiers.alt);
    let mut guides = (None, None);
    if let Some(corner) = pulled(&body, at.min) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let corner = (corner - place.min) / k;
        let (x, y) = now.place(corner.x, corner.y, by);
        let free = now.free(by);
        let near = |v: f32, free: f32| {
            // Adding zero turns -0.0 into 0.0.
            let s = (v * 2.0).round().clamp(0.0, 2.0) / 2.0 + 0.0;
            (snapping && (v - s).abs() * free * k < 12.0).then_some(s)
        };
        guides = (near(x, free.0), near(y, free.1));
        (edit.camera.x, edit.camera.y) = (guides.0.unwrap_or(x), guides.1.unwrap_or(y));
    }
    let mut busy = body.hovered() || body.dragged() || body.has_focus();
    for s in SIDES {
        let side = vec2(s.0.into(), s.1.into());
        let corner = at.center() + at.size() / 2.0 * side;
        let look = if s.0 == s.1 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
        let r = ui.interact(Rect::from_center_size(corner, vec2(18.0, 18.0)), id.with(s), Sense::drag()).on_hover_cursor(look);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Corner of the camera's box"));
        busy |= r.hovered() || r.dragged();
        if let Some(m) = pulled(&r, corner) {
            // The corner on the other side stays where it is.
            let still = at.center() - at.size() / 2.0 * side;
            let pull = (m - still) * side;
            let grown = ((pull.x / at.width() + pull.y / at.height()) / 2.0).max(0.05);
            edit.camera.size = (edit.camera.size * grown).clamp(*CameraLook::SIZES.start(), *CameraLook::SIZES.end());
            if let Some(new) = movie.small_box(edit) {
                let size = rect(&new, &edit.camera).size();
                let min = pos2(if s.0 < 0 { still.x - size.x } else { still.x }, if s.1 < 0 { still.y - size.y } else { still.y });
                let min = (min - place.min) / k;
                (edit.camera.x, edit.camera.y) = new.place(min.x, min.y, by);
            }
        }
    }
    if busy {
        let at = movie.small_box(edit).map_or(at, |b| rect(&b, &edit.camera));
        let p = ui.painter().with_clip_rect(place);
        let dashed = Stroke::new(1.0, ACCENT);
        if let Some(v) = guides.0 {
            p.vline([at.left(), at.center().x, at.right()][(v * 2.0) as usize], place.y_range(), dashed);
        }
        if let Some(v) = guides.1 {
            p.hline(place.x_range(), [at.top(), at.center().y, at.bottom()][(v * 2.0) as usize], dashed);
        }
        p.rect_stroke(at, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for c in [at.left_top(), at.right_top(), at.left_bottom(), at.right_bottom()] {
            p.rect(Rect::from_center_size(c, vec2(9.0, 9.0)), 2.0, Color32::WHITE, Stroke::new(1.5, ACCENT), StrokeKind::Outside);
        }
    }
    body.clicked()
}
