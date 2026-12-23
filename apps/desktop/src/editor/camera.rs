//! L5, L6. The camera in the editor: its views, its settings, and moving the
//! small box with the mouse.

use super::timeline::clock;
use crate::theme::{ACCENT, DIM, HOVER, LINE, PANEL, RAISED, TEXT, dim, heading, named, pulled, segments, slider, switch};
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use swoomo_export::{Movie, SmallBox};
use swoomo_project::{BoxShape, CameraLook, CameraPart, Cuts, Edit, View};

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

const MENU: Vec2 = vec2(304.0, 64.0);

/// The four views right above a part of the strip, whose middle is at `x`.
/// Returns the one that was clicked, and whether the menu is under the mouse.
pub fn menu(ui: &Ui, x: f32, bottom: f32, now: View) -> (Option<View>, bool) {
    let room = ui.ctx().content_rect().shrink(8.0);
    let left = (x - MENU.x / 2.0).clamp(room.left(), (room.right() - MENU.x).max(room.left()));
    let area = egui::Area::new(ui.scope_id().with("camera menu")).order(egui::Order::Foreground).fixed_pos(pos2(left, bottom - MENU.y - 9.0));
    let shown = area.show(ui.ctx(), |ui| {
        let tip = pos2(x.clamp(left + 16.0, left + MENU.x - 16.0), bottom - 3.0);
        let points = vec![tip, tip + vec2(-7.0, -7.0), tip + vec2(7.0, -7.0)];
        ui.painter().add(egui::Shape::convex_polygon(points, LINE, Stroke::NONE));
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(12.0).inner_margin(7.0).shadow(ui.visuals().popup_shadow);
        frame.show(ui, |ui| {
            ui.set_width(MENU.x - 16.0);
            buttons(ui, now)
        })
        .inner
    });
    (shown.inner, shown.response.contains_pointer())
}

/// What the settings show.
pub struct Shown {
    /// The part whose settings show.
    pub part: usize,
    /// It is chosen on the timeline, and not only under the white line.
    pub chosen: bool,
    /// The video is higher than wide.
    pub upright: bool,
}

/// The settings of one part, and then those of all.
pub fn settings(ui: &mut Ui, look: &mut CameraLook, cuts: &Cuts, s: &Shown) {
    let i = s.part.min(look.parts.len() - 1);
    let many = look.parts.len() > 1;
    ui.horizontal(|ui| {
        heading(ui, "CAMERA");
        if many {
            let from = cuts.video(look.parts[i].start).map_or(String::new(), |t| format!(" from {}", clock(t)));
            let text = egui::RichText::new(format!("Part {} of {}{from}", i + 1, look.parts.len())).size(12.5);
            ui.label(if s.chosen { text.color(ACCENT) } else { text.color(DIM) });
        }
    });
    let of = |v: f32| format!("{:.0}%", v * 100.0);
    let part = &mut look.parts[i];
    if let Some(view) = buttons(ui, part.view) {
        part.view = view;
    }
    match part.view {
        View::Small => {
            ui.label(dim("Drag the box in the picture to move it"));
            segments(ui, &mut part.shape, &[(BoxShape::Circle, "Circle"), (BoxShape::Square, "Square"), (BoxShape::Wide, "Wide")]);
            slider(ui, "Size", &mut part.size, CameraPart::SIZES, &of);
            if part.shape != BoxShape::Circle {
                slider(ui, "Corners", &mut part.corners, 0.0..=1.0, &of);
            }
            slider(ui, "Shadow", &mut part.shadow, 0.0..=1.0, &of);
            switch(ui, &mut part.shrink, "Smaller during zooms");
        }
        View::Split => {
            let sides = if s.upright { ["Camera on top", "Camera below"] } else { ["Camera left", "Camera right"] };
            segments(ui, &mut part.first, &[(true, sides[0]), (false, sides[1])]);
            slider(ui, if s.upright { "Height" } else { "Width" }, &mut part.share, CameraPart::SHARES, &of);
        }
        View::Full | View::Screen => {}
    }
    if i > 0 {
        switch(ui, &mut part.soft, "Glide in from the part before");
    }
    if many {
        ui.horizontal(|ui| {
            let boxed = matches!(look.parts[i].view, View::Small | View::Split);
            if boxed && ui.button("Use for all parts").on_hover_text("All parts get this place, size and shape. What they show stays").clicked() {
                look.use_for_all(i);
            }
            if i > 0 && ui.button("Remove cut").on_hover_text("The part before gets longer and takes this one's place").clicked() {
                look.join(i);
            }
        });
    } else {
        ui.label(dim("Click the camera's strip and press C to cut it. Each part can show something else."));
    }
    ui.add_space(4.0);
    ui.label(dim("In the whole video"));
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

/// The corners of the box, seen from its middle.
const SIDES: [(i8, i8); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

/// Moves and resizes the small box of part `i` in the picture at `place`.
/// `drawn` is where the picture shows it, in parts of the picture. Returns
/// whether the box was only clicked.
pub fn over(ui: &mut Ui, place: Rect, movie: &Movie, edit: &mut Edit, i: usize, drawn: Rect) -> bool {
    let Some(now) = movie.small_box(edit, i) else { return false };
    let canvas = movie.canvas(edit.crop);
    // Screen pixels for each unit of the canvas.
    let k = place.width() / canvas.0;
    let look = &edit.camera.parts[i];
    let id = ui.scope_id().with("camera box");
    // A zoom may have made it smaller. While someone pulls it, the picture is a
    // little behind, so this counts from before.
    let kept = id.with("by");
    let pulling = ui.ctx().is_being_dragged(id) || SIDES.iter().any(|s| ui.ctx().is_being_dragged(id.with(s)));
    let by = ui.data(|d| d.get_temp(kept)).filter(|_| pulling).unwrap_or((drawn.height() * canvas.1 / now.area(0.0, 0.0, 1.0).height).clamp(0.3, 1.0));
    ui.data_mut(|d| d.insert_temp(kept, by));
    let rect = |b: &SmallBox, l: &CameraPart| {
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
        let part = &mut edit.camera.parts[i];
        (part.x, part.y) = (guides.0.unwrap_or(x), guides.1.unwrap_or(y));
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
