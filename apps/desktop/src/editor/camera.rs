//! L5, L6. The camera in the editor: its views, its settings, and moving the
//! small box with the mouse.

use crate::theme::{MILLISECONDS, PERCENT, Unit, button, colors, dim, fitted, heading, named, pulled, segments, slider, snaps, steers, switch};
use crate::words::editor as w;
use eframe::egui::{self, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use swoomo_export::{Movie, SmallBox};
use swoomo_project::{BoxShape, CameraLook, CameraPart, Edit, View};

/// In the order of the keys 1 to 4: a view, its name, and what it does.
pub fn views() -> [(View, &'static str, &'static str); 4] {
    [
        (View::Small, w().view_small, w().view_small_hint),
        (View::Full, w().view_full, w().view_full_hint),
        (View::Split, w().view_split, w().view_split_hint),
        (View::Screen, w().view_screen, w().view_screen_hint),
    ]
}

pub fn name(view: View) -> &'static str {
    views().into_iter().find(|v| v.0 == view).map_or("", |v| v.1)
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
        for (view, name, hint) in views() {
            let (r, b) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
            let on = view == now;
            let p = ui.painter();
            p.rect_filled(r, 9.0, if b.hovered() { colors().hover } else { colors().raised });
            if on || b.has_focus() {
                p.rect_stroke(r, 9.0, Stroke::new(if on { 2.0 } else { 1.0 }, colors().accent), StrokeKind::Inside);
            }
            let color = if on { colors().text } else { colors().dim };
            pictogram(p, r.center() - vec2(0.0, 7.0), view, color);
            let name = fitted(ui, name, &[11.0, 10.5, 10.0, 9.5].map(egui::FontId::proportional), color, width - 4.0);
            p.galley(pos2(r.center().x - name.size().x / 2.0, r.bottom() - 11.0 - name.size().y / 2.0), name, color);
            named(&b, hint, Some(on));
            if b.on_hover_text(hint).clicked() {
                clicked = Some(view);
            }
        }
    });
    clicked
}

/// The settings of part `i`. `upright` is a video that is higher than wide.
pub fn part(ui: &mut Ui, look: &mut CameraLook, i: usize, upright: bool) {
    let many = look.parts.len() > 1;
    let part = &mut look.parts[i];
    if let Some(view) = buttons(ui, part.view) {
        part.view = view;
    }
    match part.view {
        View::Small => {
            ui.label(dim(w().drag_box));
            segments(ui, &mut part.shape, &[(BoxShape::Circle, w().circle), (BoxShape::Square, w().square), (BoxShape::Wide, w().wide)]);
            slider(ui, w().size, &mut part.size, CameraPart::SIZES, PERCENT, None);
            if part.shape != BoxShape::Circle {
                slider(ui, w().corners, &mut part.corners, 0.0..=1.0, PERCENT, None);
            }
            slider(ui, w().shadow, &mut part.shadow, 0.0..=1.0, PERCENT, None);
            switch(ui, &mut part.shrink, w().shrink);
        }
        View::Split => {
            let sides = if upright { [w().camera_top, w().camera_below] } else { [w().camera_left, w().camera_right] };
            segments(ui, &mut part.first, &[(true, sides[0]), (false, sides[1])]);
            slider(ui, if upright { w().height } else { w().width }, &mut part.share, CameraPart::SHARES, PERCENT, None);
        }
        View::Full | View::Screen => {}
    }
    if i > 0 {
        switch(ui, &mut part.soft, w().soft);
    }
    if many {
        ui.horizontal_wrapped(|ui| {
            let boxed = matches!(look.parts[i].view, View::Small | View::Split);
            if boxed && button(ui, w().use_for_all).on_hover_text(w().use_for_all_hint).clicked() {
                look.use_for_all(i);
            }
            if i > 0 && button(ui, w().remove_cut).on_hover_text(w().remove_cut_hint).clicked() {
                look.join(i);
            }
        });
    }
}

/// The settings that all parts share.
pub fn whole(ui: &mut Ui, look: &mut CameraLook) {
    if look.parts.len() == 1 {
        ui.label(dim(w().cut_camera));
    }
    heading(ui, w().whole_video);
    switch(ui, &mut look.mirror, w().mirror);
    let mut delay = look.delay as f32;
    let most = CameraLook::MOST_DELAY as f32;
    slider(ui, w().delay, &mut delay, -most..=most, Unit { zero: Some(w().off), ..MILLISECONDS }, None);
    if delay != look.delay as f32 {
        look.delay = (delay / 10.0).round() as i32 * 10;
    }
    if look.delay != 0 {
        ui.label(dim(w().delay_hint));
    }
}

/// The corners of the box, seen from its middle.
const SIDES: [(i8, i8); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

/// Moves and resizes the small box of part `i` in the picture at `place`.
/// `drawn` is where the picture shows it, in parts of the picture. Returns
/// whether the box was only clicked.
pub fn over(ui: &mut Ui, place: Rect, movie: &Movie, edit: &mut Edit, i: usize, drawn: Rect) -> bool {
    let Some(now) = movie.small_box(edit, i) else { return false };
    let canvas = movie.canvas(edit);
    // Screen pixels for each unit of the canvas.
    let k = place.width() / canvas.0;
    let look = &edit.camera.parts[i];
    let id = ui.scope_id().with("camera box");
    // A zoom may have made it smaller. While someone pulls it, the picture is a
    // little behind, so this counts from before. Letting go is a movement too.
    let kept = id.with("by");
    let pulling = [ui.ctx().dragged_id(), ui.ctx().drag_stopped_id(), steers(ui.ctx())].into_iter().flatten().any(|d| d == id || SIDES.iter().any(|s| d == id.with(s)));
    let by = ui.data(|d| d.get_temp(kept)).filter(|_| pulling).unwrap_or((drawn.height() * canvas.1 / now.area(0.0, 0.0, 1.0).height).clamp(0.3, 1.0));
    ui.data_mut(|d| d.insert_temp(kept, by));
    let rect = |b: &SmallBox, l: &CameraPart| {
        let a = b.area(l.x, l.y, by);
        Rect::from_min_size(place.min + vec2(a.x, a.y) * k, vec2(a.width, a.height) * k)
    };
    let at = rect(&now, look);
    let body = ui.interact(at, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::Grab);
    named(&body, w().camera_box, None);
    let snapping = snaps(ui.ctx());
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
        let part = &mut edit.camera.parts[i];
        (part.x, part.y) = (guides.0.unwrap_or(x), guides.1.unwrap_or(y));
    }
    let mut busy = body.hovered() || body.dragged() || body.has_focus();
    for s in SIDES {
        let side = vec2(s.0.into(), s.1.into());
        let corner = at.center() + at.size() / 2.0 * side;
        let look = if s.0 == s.1 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
        let r = ui.interact(Rect::from_center_size(corner, vec2(18.0, 18.0)), id.with(s), Sense::drag()).on_hover_cursor(look);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, w().camera_corner));
        busy |= r.hovered() || r.dragged() || r.has_focus();
        if let Some(m) = pulled(&r, corner) {
            // The corner on the other side stays where it is.
            let still = at.center() - at.size() / 2.0 * side;
            let pull = (m - still) * side;
            let grown = ((pull.x / at.width() + pull.y / at.height()) / 2.0).max(0.05);
            let part = &mut edit.camera.parts[i];
            part.size = (part.size * grown).clamp(*CameraPart::SIZES.start(), *CameraPart::SIZES.end());
            if let Some(new) = movie.small_box(edit, i) {
                let size = rect(&new, &edit.camera.parts[i]).size();
                let min = pos2(if s.0 < 0 { still.x - size.x } else { still.x }, if s.1 < 0 { still.y - size.y } else { still.y });
                let min = (min - place.min) / k;
                let part = &mut edit.camera.parts[i];
                (part.x, part.y) = new.place(min.x, min.y, by);
            }
        }
    }
    if busy {
        let at = movie.small_box(edit, i).map_or(at, |b| rect(&b, &edit.camera.parts[i]));
        let p = ui.painter().with_clip_rect(place);
        let dashed = Stroke::new(1.0, colors().accent);
        if let Some(v) = guides.0 {
            p.vline([at.left(), at.center().x, at.right()][(v * 2.0) as usize], place.y_range(), dashed);
        }
        if let Some(v) = guides.1 {
            p.hline(place.x_range(), [at.top(), at.center().y, at.bottom()][(v * 2.0) as usize], dashed);
        }
        p.rect_stroke(at, 0.0, Stroke::new(1.5, Color32::WHITE), StrokeKind::Middle);
        for c in [at.left_top(), at.right_top(), at.left_bottom(), at.right_bottom()] {
            p.rect(Rect::from_center_size(c, vec2(9.0, 9.0)), 2.0, Color32::WHITE, Stroke::new(1.5, colors().accent), StrokeKind::Outside);
        }
    }
    body.clicked()
}
