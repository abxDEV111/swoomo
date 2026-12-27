//! Chooses an area (R3), a window (R2) or a screen (R1) on a still picture of
//! the screen.

use crate::settings::Area;
use crate::theme::{colors, dim, primary, strong};
use crate::wayland::next_covers;
use crate::words::bar as w;
use eframe::egui::{self, Color32, CursorIcon, Key, Pos2, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use swoomo_capture::Still;
use swoomo_capture::x11::{self, Monitor, WindowInfo};
use swoomo_project::Rect;
use winit::platform::wayland::LayerRoom;

/// Smaller than this is a slip of the hand, and too small for a video.
const LEAST: u32 = 64;
/// How close the pointer must be to an edge, in window points.
const GRIP: f32 = 9.0;

/// Which edges move: -1 left or top, 1 right or bottom, 0 neither.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Drag {
    New(Pos2),
    Edge(i8, i8),
    /// The whole area, held at this offset.
    Move(Vec2),
}

pub struct Picker {
    picture: egui::TextureHandle,
    screen: (u32, u32),
    /// In screen pixels, always inside the screen.
    area: Rect,
    chosen: bool,
    drag: Option<Drag>,
    /// The monitor, on X11.
    place: Option<Place>,
    /// Its window was made.
    open: bool,
}

/// Which monitor a full-screen window belongs on.
#[derive(Clone, Copy)]
pub struct Place {
    corner: Pos2,
    index: Option<usize>,
}

impl Place {
    /// `scale` is the number of pixels for each point.
    pub fn of(m: &Monitor, scale: f32) -> Self {
        Self { corner: pos2(m.area.x as f32, m.area.y as f32) / scale, index: x11::output_index(m.area) }
    }
}

/// Covers one monitor. Asking for full screen alone would cover the one with
/// the pointer.
fn cover(title: &str, place: Option<Place>) -> egui::ViewportBuilder {
    let b = egui::ViewportBuilder::default().with_title(title).with_app_id("swoomo").with_decorations(false);
    match place {
        Some(Place { corner, index: Some(i) }) => b.with_position(corner).with_monitor(i),
        Some(p) => b.with_position(p.corner).with_fullscreen(true),
        None => b.with_fullscreen(true),
    }
}

pub enum Answer {
    Area(Area),
    Cancel,
}

/// Puts any two corners in order, inside the screen.
fn between(a: Pos2, b: Pos2, screen: (u32, u32)) -> Rect {
    let clamp = |v: f32, most: u32| (v.round().max(0.0) as u32).min(most);
    let (x0, x1) = (clamp(a.x.min(b.x), screen.0), clamp(a.x.max(b.x), screen.0));
    let (y0, y1) = (clamp(a.y.min(b.y), screen.1), clamp(a.y.max(b.y), screen.1));
    Rect { x: x0, y: y0, width: x1 - x0, height: y1 - y0 }
}

/// Keeps size and position inside the screen. Used for typed numbers.
fn fit(r: Rect, screen: (u32, u32)) -> Rect {
    let least = (LEAST.min(screen.0), LEAST.min(screen.1));
    let (width, height) = (r.width.clamp(least.0, screen.0), r.height.clamp(least.1, screen.1));
    Rect { x: r.x.min(screen.0 - width), y: r.y.min(screen.1 - height), width, height }
}

/// The same size, around the middle of the old area.
fn resized(r: Rect, width: u32, height: u32, screen: (u32, u32)) -> Rect {
    let (cx, cy) = (r.x + r.width / 2, r.y + r.height / 2);
    fit(Rect { x: cx.saturating_sub(width / 2), y: cy.saturating_sub(height / 2), width, height }, screen)
}

impl Picker {
    pub fn new(ctx: &egui::Context, still: &Still, last: Option<Area>, place: Option<Place>) -> Self {
        let size = [still.width as usize, still.height as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &still.rgba);
        let screen = (still.width, still.height);
        // An area from another screen size would lie in the wrong place.
        let last = last.filter(|a| a.screen == screen);
        let half = Rect { x: screen.0 / 4, y: screen.1 / 4, width: screen.0 / 2, height: screen.1 / 2 };
        Self {
            picture: ctx.load_texture("still", image, egui::TextureOptions::LINEAR),
            screen,
            area: fit(last.map_or(half, |a| a.rect), screen),
            chosen: last.is_some(),
            drag: None,
            place,
            open: false,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Answer> {
        let b = cover(w().area_window, self.place);
        if !std::mem::replace(&mut self.open, true) {
            // Hyprland would tile it.
            next_covers(LayerRoom::Everything);
        }
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("area"), b, |ui, _| {
            let closed = ui.input(|i| i.viewport().close_requested());
            if closed { Some(Answer::Cancel) } else { self.ui(ui) }
        })
    }

    fn ui(&mut self, ui: &mut Ui) -> Option<Answer> {
        let room = ui.max_rect();
        let (sw, sh) = (self.screen.0 as f32, self.screen.1 as f32);
        let k = (room.width() / sw).min(room.height() / sh);
        let view = egui::Rect::from_center_size(room.center(), vec2(sw, sh) * k);
        let to_view = |x: u32, y: u32| view.min + vec2(x as f32, y as f32) * k;
        let to_screen = |p: Pos2| pos2((p.x - view.left()) / k, (p.y - view.top()) / k);

        let r = ui.interact(room, ui.scope_id().with("area"), Sense::click_and_drag());
        self.follow(&r, to_screen, k);

        let p = ui.painter();
        p.rect_filled(room, 0.0, colors().ground);
        p.image(self.picture.id(), view, egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let a = self.area;
        let sel = egui::Rect::from_min_max(to_view(a.x, a.y), to_view(a.x + a.width, a.y + a.height));
        let shade = Color32::from_black_alpha(150);
        for part in [
            egui::Rect::from_min_max(view.min, pos2(view.right(), sel.top())),
            egui::Rect::from_min_max(pos2(view.left(), sel.bottom()), view.max),
            egui::Rect::from_min_max(pos2(view.left(), sel.top()), sel.left_bottom()),
            egui::Rect::from_min_max(sel.right_top(), pos2(view.right(), sel.bottom())),
        ] {
            p.rect_filled(part, 0.0, shade);
        }
        p.rect_stroke(sel, 0.0, Stroke::new(1.5, colors().accent), StrokeKind::Outside);
        for (x, y) in [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (0.0, 0.5), (1.0, 0.5), (0.0, 1.0), (0.5, 1.0), (1.0, 1.0)] {
            let c = sel.min + sel.size() * vec2(x, y);
            p.circle(c, 5.0, Color32::WHITE, Stroke::new(1.5, colors().accent));
        }

        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        // Out of the way while dragging.
        let asked = if self.drag.is_none() { self.tools(ui, room, sel) } else { None };
        if escape {
            return Some(Answer::Cancel);
        }
        // U1. Enter on a button is a click on that, such as Cancel.
        if enter && asked.is_none() {
            return Some(self.answer());
        }
        asked
    }

    fn answer(&self) -> Answer {
        Answer::Area(Area { rect: self.area, screen: self.screen })
    }

    fn follow(&mut self, r: &egui::Response, to_screen: impl Fn(Pos2) -> Pos2, k: f32) {
        let a = self.area;
        let (x0, y0) = (a.x as f32, a.y as f32);
        let (x1, y1) = (x0 + a.width as f32, y0 + a.height as f32);
        let grip = GRIP / k;
        let hit = |p: Pos2| {
            let near = |v: f32, low: f32, high: f32| if (v - low).abs() <= grip { -1 } else { i8::from((v - high).abs() <= grip) };
            let reach = egui::Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
            if !reach.expand(grip).contains(p) {
                return Drag::New(p);
            }
            match (near(p.x, x0, x1), near(p.y, y0, y1)) {
                (0, 0) => Drag::Move(p - pos2(x0, y0)),
                (x, y) => Drag::Edge(x, y),
            }
        };
        if let Some(p) = r.hover_pos() {
            r.ctx.set_cursor_icon(match self.drag.unwrap_or_else(|| hit(to_screen(p))) {
                Drag::New(_) => CursorIcon::Crosshair,
                Drag::Move(_) => CursorIcon::Move,
                Drag::Edge(0, _) => CursorIcon::ResizeVertical,
                Drag::Edge(_, 0) => CursorIcon::ResizeHorizontal,
                Drag::Edge(x, y) if x == y => CursorIcon::ResizeNwSe,
                Drag::Edge(..) => CursorIcon::ResizeNeSw,
            });
        }
        if r.drag_started()
            && let Some(p) = r.ctx.input(|i| i.pointer.press_origin())
        {
            self.drag = Some(hit(to_screen(p)));
        }
        if let (Some(d), Some(p)) = (self.drag, r.interact_pointer_pos()) {
            let p = to_screen(p);
            self.area = match d {
                Drag::New(from) => between(from, p, self.screen),
                Drag::Move(by) => {
                    let at = (p - by).max(Pos2::ZERO);
                    fit(Rect { x: at.x.round() as u32, y: at.y.round() as u32, ..a }, self.screen)
                }
                Drag::Edge(x, y) => {
                    // The opposite corner stays. Crossing it turns the area over.
                    let (fx, fy) = (if x < 0 { x1 } else { x0 }, if y < 0 { y1 } else { y0 });
                    let (tx, ty) = (if x == 0 { x1 } else { p.x }, if y == 0 { y1 } else { p.y });
                    if x < 0 && p.x > x1 || x > 0 && p.x < x0 || y < 0 && p.y > y1 || y > 0 && p.y < y0 {
                        self.drag = Some(Drag::New(pos2(fx, fy)));
                    }
                    between(pos2(fx, fy), pos2(tx, ty), self.screen)
                }
            };
            self.chosen = true;
        }
        if r.drag_stopped() {
            self.drag = None;
            self.area = fit(self.area, self.screen);
        }
    }

    fn tools(&mut self, ui: &mut Ui, room: egui::Rect, sel: egui::Rect) -> Option<Answer> {
        const HIGH: f32 = 54.0;
        let y = if sel.bottom() + HIGH + 16.0 < room.bottom() { sel.bottom() + 14.0 } else { (sel.top() - HIGH - 14.0).max(room.top() + 14.0) };
        let mut answer = None;
        // Its width depends on the words, so egui centres it.
        let under = egui::Area::new(ui.scope_id().with("tools")).pivot(egui::Align2::CENTER_TOP).fixed_pos(pos2(sel.center().x, y));
        under.constrain_to(room.shrink(14.0)).order(egui::Order::Foreground).show(ui.ctx(), |ui| {
            let frame = egui::Frame::new().fill(colors().panel).stroke(Stroke::new(1.0, colors().line)).corner_radius(12.0).inner_margin(10.0);
            frame.show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.set_height(34.0);
                    let mut a = self.area;
                    let number = |ui: &mut Ui, name: &str, v: &mut u32, most: u32| {
                        ui.label(dim(name));
                        ui.add(egui::DragValue::new(v).range(0..=most).speed(1.0)).changed()
                    };
                    let (wide, high) = self.screen;
                    let changed = [
                        number(ui, w().width, &mut a.width, wide),
                        number(ui, w().height, &mut a.height, high),
                        number(ui, "X", &mut a.x, wide),
                        number(ui, "Y", &mut a.y, high),
                    ];
                    if changed.contains(&true) {
                        self.area = fit(a, self.screen);
                    }
                    ui.menu_button(w().size, |ui| {
                        for (name, wide, high) in [("1920 × 1080", 1920, 1080), ("1280 × 720", 1280, 720), (w().square, 1080, 1080), (w().tall, 608, 1080), (w().whole_screen, self.screen.0, self.screen.1)] {
                            if wide <= self.screen.0 && high <= self.screen.1 && ui.button(name).clicked() {
                                self.area = resized(self.area, wide, high, self.screen);
                                ui.close();
                            }
                        }
                    });
                    if ui.button(w().cancel).clicked() {
                        answer = Some(Answer::Cancel);
                    }
                    if primary(ui, w().use_area).clicked() {
                        answer = Some(self.answer());
                    }
                });
            });
        });
        if !self.chosen {
            let at = pos2(room.center().x, room.top() + 36.0);
            let g = ui.painter().layout_no_wrap(w().area_hint.into(), egui::FontId::proportional(15.0), colors().text);
            let back = egui::Rect::from_center_size(at, g.size() + vec2(28.0, 16.0));
            ui.painter().rect_filled(back, 10.0, colors().panel);
            ui.painter().galley(back.center() - g.size() / 2.0, g, colors().text);
        }
        answer
    }
}

/// Something on the screen to point at.
struct Spot {
    area: x11::Area,
    name: String,
    what: Pointed,
}

#[derive(Clone)]
pub enum Pointed {
    Window(WindowInfo),
    Screen(String),
    /// Show a list instead.
    List,
    Cancel,
}

/// The screen dims, and what is under the pointer lights up.
pub struct Pointing {
    screens: Vec<(Monitor, egui::TextureHandle, Place)>,
    /// The front one first.
    spots: Vec<Spot>,
    lit: Option<usize>,
    /// Where the pointer was, so that arrow keys win while it rests.
    last: Option<(usize, Pos2)>,
    windows: bool,
}

/// The front spot at a place, in pixels of the desktop.
fn under(spots: &[Spot], (x, y): (i32, i32)) -> Option<usize> {
    spots.iter().position(|s| s.area.holds(x, y))
}

impl Pointing {
    pub fn windows(ctx: &egui::Context, stills: Vec<(Monitor, Still)>, windows: Vec<WindowInfo>, scale: f32) -> Self {
        let spots = windows.into_iter().filter_map(|w| Some(Spot { area: w.area?, name: crate::app::app_name(&w), what: Pointed::Window(w) }));
        Self::new(ctx, stills, spots.collect(), scale, true)
    }

    pub fn screens(ctx: &egui::Context, stills: Vec<(Monitor, Still)>, scale: f32) -> Self {
        let spots = stills.iter().map(|(m, _)| Spot { area: m.area, name: m.name.clone(), what: Pointed::Screen(m.name.clone()) }).collect();
        Self::new(ctx, stills, spots, scale, false)
    }

    fn new(ctx: &egui::Context, stills: Vec<(Monitor, Still)>, spots: Vec<Spot>, scale: f32, windows: bool) -> Self {
        let screens = stills
            .into_iter()
            .map(|(m, s)| {
                let image = egui::ColorImage::from_rgba_unmultiplied([s.width as usize, s.height as usize], &s.rgba);
                let t = ctx.load_texture(format!("still {}", m.name), image, egui::TextureOptions::LINEAR);
                let place = Place::of(&m, scale);
                (m, t, place)
            })
            .collect();
        Self { screens, spots, lit: None, last: None, windows }
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Pointed> {
        let mut answer = None;
        for i in 0..self.screens.len() {
            let b = cover(w().point_window, Some(self.screens[i].2));
            let one = ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("point", i)), b, |ui, _| {
                let closed = ui.input(|i| i.viewport().close_requested());
                if closed { Some(Pointed::Cancel) } else { self.ui(ui, i) }
            });
            answer = answer.or(one);
        }
        answer
    }

    fn ui(&mut self, ui: &mut Ui, screen: usize) -> Option<Pointed> {
        let room = ui.max_rect();
        let (m, picture, _) = self.screens[screen].clone();
        let k = room.width() / m.area.width as f32;
        let to_view = |x: i32, y: i32| room.min + vec2((x - m.area.x) as f32, (y - m.area.y) as f32) * k;
        let everything = egui::Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));

        let r = ui.interact(room, ui.scope_id().with("point"), Sense::click());
        if let Some(p) = r.hover_pos().filter(|p| self.last != Some((screen, *p)) || r.clicked()) {
            self.last = Some((screen, p));
            let at = (p - room.min) / k;
            self.lit = under(&self.spots, (m.area.x + at.x as i32, m.area.y + at.y as i32));
        }
        if self.lit.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }

        let p = ui.painter();
        p.rect_filled(room, 0.0, colors().ground);
        p.image(picture.id(), room, everything, Color32::WHITE);
        p.rect_filled(room, 0.0, Color32::from_black_alpha(150));
        if let Some(s) = self.lit.and_then(|i| self.spots.get(i)) {
            let a = s.area;
            let lit = egui::Rect::from_min_max(to_view(a.x, a.y), to_view(a.x + a.width as i32, a.y + a.height as i32)).intersect(room);
            if lit.is_positive() {
                let part = |v: Pos2| pos2((v.x - room.left()) / room.width(), (v.y - room.top()) / room.height());
                p.image(picture.id(), lit, egui::Rect::from_min_max(part(lit.min), part(lit.max)), Color32::WHITE);
                p.rect_stroke(lit, 4.0, Stroke::new(3.0, colors().accent), StrokeKind::Inside);
                self.label(ui, lit, s);
            }
        }
        let asked = self.tools(ui, room);
        let (next, back, enter, escape) = ui.input(|i| {
            let any = |keys: &[Key]| keys.iter().any(|k| i.key_pressed(*k));
            (any(&[Key::ArrowRight, Key::ArrowDown]), any(&[Key::ArrowLeft, Key::ArrowUp]), any(&[Key::Enter]), any(&[Key::Escape]))
        });
        let n = self.spots.len();
        if n > 0 && (next || back) {
            self.lit = Some(self.lit.map_or(0, |i| if next { (i + 1) % n } else { (i + n - 1) % n }));
        }
        if escape {
            return Some(Pointed::Cancel);
        }
        if asked.is_some() {
            return asked;
        }
        if r.clicked() || enter { self.lit.map(|i| self.spots[i].what.clone()) } else { None }
    }

    /// Name and size in the middle of what is lit.
    fn label(&self, ui: &Ui, lit: egui::Rect, s: &Spot) {
        let p = ui.painter();
        let name = egui::WidgetText::from(egui::RichText::new(&s.name).font(strong(17.0)).color(colors().text));
        let name = name.into_galley(ui, Some(egui::TextWrapMode::Truncate), 420.0, egui::TextStyle::Body);
        let size = p.layout_no_wrap(format!("{} × {}", s.area.width, s.area.height), egui::FontId::proportional(13.0), colors().dim);
        let back = egui::Rect::from_center_size(lit.center(), vec2(name.size().x.max(size.size().x) + 44.0, 66.0));
        p.rect(back, 14.0, colors().panel, Stroke::new(1.0, colors().line), StrokeKind::Inside);
        p.galley(pos2(back.center().x - name.size().x / 2.0, back.top() + 12.0), name, colors().text);
        p.galley(pos2(back.center().x - size.size().x / 2.0, back.bottom() - 14.0 - size.size().y), size, colors().dim);
    }

    fn tools(&self, ui: &mut Ui, room: egui::Rect) -> Option<Pointed> {
        let mut answer = None;
        let text = match (self.windows, self.spots.is_empty()) {
            (true, false) => w().click_window,
            (true, true) => w().nothing_here,
            (false, _) => w().click_screen,
        };
        let area = egui::Area::new(ui.scope_id().with("tools")).order(egui::Order::Foreground);
        area.anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -40.0)).constrain_to(room).show(ui.ctx(), |ui| {
            let frame = egui::Frame::new().fill(colors().panel).stroke(Stroke::new(1.0, colors().line)).corner_radius(14.0).inner_margin(egui::Margin::symmetric(16, 9));
            frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    ui.label(egui::RichText::new(text).size(14.0));
                    ui.add_space(8.0);
                    if self.windows && ui.button(w().show_list).clicked() {
                        answer = Some(Pointed::List);
                    }
                    if ui.button(w().cancel).clicked() {
                        answer = Some(Pointed::Cancel);
                    }
                });
            });
        });
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: (u32, u32) = (1920, 1080);

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    #[test]
    fn r3_areas_stay_inside_the_screen() {
        // Dragged from the bottom right to the top left, past the edge.
        assert_eq!(between(pos2(500.4, 400.0), pos2(-30.0, 100.6), SCREEN), rect(0, 101, 500, 299));
        assert_eq!(between(pos2(1900.0, 1000.0), pos2(5000.0, 5000.0), SCREEN), rect(1900, 1000, 20, 80));
        assert_eq!(fit(rect(1900, 1000, 20, 80), SCREEN), rect(1856, 1000, 64, 80));
        assert_eq!(fit(rect(9000, 9000, 9000, 0), SCREEN), rect(0, 1016, 1920, 64));
        assert_eq!(fit(rect(5, 5, 100, 100), (40, 30)), rect(0, 0, 40, 30));
    }

    #[test]
    fn r2_the_front_window_is_found_first() {
        let spot = |name: &str, x, y, width, height| Spot { area: x11::Area { x, y, width, height }, name: name.into(), what: Pointed::Cancel };
        let all = [spot("front", 100, 100, 200, 200), spot("behind", 50, 50, 1000, 800), spot("other screen", 1920, 0, 500, 500)];
        assert_eq!(under(&all, (150, 150)), Some(0));
        assert_eq!(under(&all, (300, 150)), Some(1));
        assert_eq!(under(&all, (60, 60)), Some(1));
        assert_eq!(under(&all, (1920, 0)), Some(2));
        assert_eq!(under(&all, (5, 5)), None);
    }

    #[test]
    fn a_chosen_size_keeps_the_middle() {
        assert_eq!(resized(rect(400, 300, 200, 200), 1280, 720, SCREEN), rect(0, 40, 1280, 720));
        assert_eq!(resized(rect(900, 500, 100, 100), 1280, 720, SCREEN), rect(310, 190, 1280, 720));
        assert_eq!(resized(rect(1800, 1000, 100, 80), 1920, 1080, SCREEN), rect(0, 0, 1920, 1080));
    }
}
