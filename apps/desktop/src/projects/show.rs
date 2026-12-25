//! U8. The projects themselves, as cards with large pictures or as a list. Only
//! those that can be seen are drawn, so thousands of them are as quick as ten.

use super::list::One;
use super::{Act, Projects, card_id, length};
use crate::engine::lock;
use crate::icons::{Icon, icon};
use crate::manage::Said;
use crate::settings_window::{amount, waiting};
use crate::theme::{BESIDE_PICTURE, ON_PICTURE, colors, cut_off, entry, entry_with, focus_ring, medium, named, sign, small_button, strong};
use crate::words::{bar, editor, numbers, projects as w};
use eframe::egui::{self, Align2, Color32, CornerRadius, EventFilter, FontId, Popup, PointerButton, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

/// Around all of them.
const SIDE: f32 = 22.0;
const ABOVE: f32 = 20.0;
/// Between two cards.
const GAP: Vec2 = vec2(18.0, 20.0);
/// A card is never narrower, and in a large window not much narrower than this.
const CARD: std::ops::RangeInclusive<f32> = 205.0..=300.0;
/// The part of a card below its picture.
const TEXT: f32 = 56.0;
const ROUND: u8 = 13;
/// A line of the list, its picture, and the names above them.
const LINE: f32 = 70.0;
const SMALL: Vec2 = vec2(104.0, 58.0);
const HEAD: f32 = 30.0;
/// Between two columns of the list.
const APART: f32 = 14.0;

/// Where everything is, counted from the top of all projects.
enum Plan {
    Cards { columns: usize, size: Vec2 },
    List(Columns),
}

/// How wide the columns are after the picture and the name.
struct Columns {
    width: f32,
    date: f32,
    length: f32,
    size: f32,
}

impl Plan {
    fn cards(width: f32) -> Self {
        let room = width - 2.0 * SIDE + GAP.x;
        let least = (width / 5.4).clamp(*CARD.start(), *CARD.end());
        let columns = ((room / (least + GAP.x)) as usize).max(1);
        let wide = (room / columns as f32 - GAP.x).floor();
        Self::Cards { columns, size: vec2(wide, (wide * 9.0 / 16.0).round() + TEXT) }
    }

    fn columns(&self) -> usize {
        if let Self::Cards { columns, .. } = self { *columns } else { 1 }
    }

    fn place(&self, i: usize) -> Rect {
        match self {
            Self::Cards { columns, size } => Rect::from_min_size(pos2(SIDE, ABOVE) + vec2((i % columns) as f32, (i / columns) as f32) * (*size + GAP), *size),
            Self::List(c) => Rect::from_min_size(pos2(SIDE - 10.0, 10.0 + HEAD + i as f32 * LINE), vec2(c.width - 2.0 * SIDE + 20.0, LINE)),
        }
    }

    fn height(&self, count: usize) -> f32 {
        if count == 0 { 0.0 } else { self.place(count - 1).bottom() + ABOVE }
    }

    /// Those that lie between these two heights.
    fn between(&self, top: f32, bottom: f32, count: usize) -> std::ops::Range<usize> {
        let first = self.place(0);
        let step = self.place(self.columns()).top() - first.top();
        let row = |y: f32| ((y - first.top()) / step).floor().max(0.0) as usize;
        let of = |row: usize| (row * self.columns()).min(count);
        of(row(top))..of(row(bottom) + 1)
    }
}

/// The picture in its place: all of it, with something dark beside it.
fn picture(ui: &Ui, place: Rect, round: CornerRadius, t: Option<&egui::TextureHandle>) {
    ui.painter().rect_filled(place, round, if t.is_some() { BESIDE_PICTURE } else { colors().field });
    let Some(t) = t else { return icon(ui.painter(), Icon::Screen, place.center(), 20.0, colors().dim.gamma_multiply(0.5)) };
    let size = t.resolution_vec2();
    let k = (place.width() / size.x).min(place.height() / size.y);
    let mut own = Rect::from_center_size(place.center(), size * k);
    // The size of a video has whole pixels, so it is never exactly 16 to 9.
    if (own.width() - place.width()).abs() < 1.5 && (own.height() - place.height()).abs() < 1.5 {
        own = place;
    }
    let round = if own == place { round } else { CornerRadius::ZERO };
    egui::Image::new((t.id(), size)).corner_radius(round).paint_at(ui, own);
}

/// R17. Says that the video comes from another program.
fn film(ui: &Ui, corner: egui::Pos2, id: egui::Id) {
    let r = Rect::from_min_size(corner, vec2(24.0, 22.0));
    ui.painter().rect_filled(r, 6.0, ON_PICTURE);
    icon(ui.painter(), Icon::Video, r.center(), 14.0, Color32::WHITE);
    ui.interact(r, id.with("film"), Sense::hover()).on_hover_text(w().from_computer);
}

fn menu(ui: &mut Ui) -> Option<Act> {
    let c = colors();
    ui.set_min_width(200.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut out = None;
    let all = [(Act::Open, Icon::Play, bar().open_it, numbers().enter), (Act::Rename, Icon::Pen, w().rename, "F2"), (Act::Folder, Icon::Folder, editor().show_in_folder, ""), (Act::Trash, Icon::Bin, w().to_trash, w().delete_key)];
    for (act, i, text, key) in all {
        let color = if act == Act::Trash { c.red } else { c.text };
        let r = if key.is_empty() { entry(ui, i, text, color) } else { entry_with(ui, i, text, key, color) };
        if r.clicked() {
            out = Some(act);
        }
    }
    out
}

/// "Today, 14:02 · 84 MB"
fn about(o: &One) -> String {
    let when = o.when();
    o.size.map_or(when.clone(), |s| format!("{when} · {}", amount(s)))
}

impl Projects {
    pub(super) fn content(&mut self, ui: &mut Ui) {
        if self.from.is_none() {
            let r = Rect::from_center_size(ui.max_rect().center(), vec2(200.0, 24.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| waiting(ui, bar().looking));
            return;
        }
        if self.shown.is_empty() {
            self.list.show(vec![]);
            let text = if self.wanted.trim().is_empty() { w().empty } else { w().nothing_found };
            let g = ui.painter().layout(text.into(), FontId::proportional(14.0), colors().dim, ui.available_width() - 2.0 * SIDE);
            let r = Rect::from_center_size(ui.max_rect().center(), g.size());
            ui.interact(r, ui.scope_id().with("nothing"), Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
            ui.painter().galley(r.min, g, colors().dim);
            return;
        }
        let as_list = lock(&self.settings).projects_list;
        let plan = if as_list { Plan::List(self.measure(ui)) } else { Plan::cards(ui.available_width()) };
        self.columns = plan.columns();
        // A click beside all cards. The keyboard has nothing to do there.
        let ground = ui.interact(ui.max_rect(), ui.scope_id().with("ground"), Sense::CLICK);
        if ground.clicked() {
            self.chosen = None;
        }
        let mut act = None;
        ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, seen| {
            let count = self.shown.len();
            ui.set_min_size(vec2(seen.width(), plan.height(count)));
            let corner = ui.min_rect().min.to_vec2();
            if let Plan::List(c) = &plan {
                heads(ui, corner, c);
            }
            let visible = plan.between(seen.top(), seen.bottom(), count);
            // Their neighbours too, so that they are there when someone scrolls.
            let more = plan.between(seen.top() - seen.height() / 2.0, seen.bottom() + seen.height() / 2.0, count);
            self.list.show(self.shown[visible.clone()].iter().chain(&self.shown[more.start..visible.start]).chain(&self.shown[visible.end..more.end]).cloned().collect());
            // The chosen one keeps the keyboard, also where nobody sees it.
            let chosen = self.place();
            let before = chosen.filter(|i| *i < visible.start);
            let after = chosen.filter(|i| *i >= visible.end);
            for i in before.into_iter().chain(visible).chain(after) {
                let place = plan.place(i).translate(corner);
                let one = self.shown[i].clone();
                let on = chosen == Some(i);
                let r = ui.interact(place, card_id(&one.path), Sense::click());
                named(&r, &format!("{}, {}, {}", one.name, about(&one), length(one.seconds)), Some(on));
                if on && std::mem::take(&mut self.go_there) {
                    ui.scroll_to_rect(place.expand2(vec2(0.0, ABOVE)), None);
                    r.request_focus();
                }
                if r.has_focus() {
                    // Without this, egui would go on to another control.
                    ui.memory_mut(|m| m.set_focus_lock_filter(r.id, EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() }));
                }
                if r.gained_focus() || r.clicked() || r.secondary_clicked() {
                    if r.clicked() || r.secondary_clicked() {
                        r.request_focus();
                    } else {
                        ui.scroll_to_rect(place.expand2(vec2(0.0, ABOVE)), None);
                    }
                    self.chosen = Some(one.path.clone());
                }
                let mouse = ui.input(|i| i.pointer.button_released(PointerButton::Primary));
                if r.double_clicked() || r.clicked() && !mouse {
                    act = Some((Act::Open, one.path.clone()));
                }
                let asked = match &plan {
                    Plan::Cards { .. } => self.card(ui, place, &one, on, &r),
                    Plan::List(c) => self.line(ui, place, c, &one, on, &r),
                };
                let asked = asked.or_else(|| Popup::context_menu(&r).show(menu).and_then(|m| m.inner));
                if let Some(a) = asked {
                    act = Some((a, one.path));
                }
            }
        });
        if let Some((a, path)) = act {
            self.act(a, &path);
        }
    }

    /// The button with three dots, and the menu below it.
    fn more(&mut self, ui: &mut Ui, middle: egui::Pos2, one: &One) -> Option<Act> {
        let place = Rect::from_center_size(middle, Vec2::splat(30.0));
        let b = ui.scope_builder(egui::UiBuilder::new().id_salt(("more", &one.path)).max_rect(place), |ui| small_button(ui, Icon::More, &(w().more)(&one.name), 30.0, 18.0)).inner;
        if b.clicked() {
            self.chosen = Some(one.path.clone());
        }
        Popup::menu(&b).gap(6.0).align(egui::RectAlign::BOTTOM_END).show(menu).and_then(|m| m.inner)
    }

    /// The name, or the field to change it. `left` is the middle of its left side.
    fn name(&mut self, ui: &mut Ui, left: egui::Pos2, room: f32, one: &One, size: f32) {
        let Some((_, n)) = self.naming.as_mut().filter(|(p, _)| *p == one.path) else {
            let g = cut_off(ui, &one.name, strong(size), colors().text, room);
            let r = Rect::from_min_size(left - vec2(0.0, g.size().y / 2.0), g.size());
            if g.elided {
                ui.interact(r, card_id(&one.path).with("name"), Sense::hover()).on_hover_text(&one.name);
            }
            ui.painter().galley(r.min, g, colors().text);
            return;
        };
        let place = Rect::from_min_size(left - vec2(8.0, 13.0), vec2(room + 8.0, 26.0));
        match n.field(ui, place, size) {
            Some(Said::New(new)) => self.rename(&one.path, &new),
            Some(Said::Nothing) => (self.naming, self.message, self.go_there) = (None, None, true),
            None => {}
        }
    }

    fn card(&mut self, ui: &mut Ui, place: Rect, one: &One, on: bool, r: &Response) -> Option<Act> {
        let c = colors();
        let over = r.hovered() && !on;
        ui.painter().rect(place, ROUND, c.panel, Stroke::new(1.0, if over { c.dim } else { c.line }), StrokeKind::Outside);
        let shot = place.with_max_y(place.bottom() - TEXT);
        picture(ui, shot, CornerRadius { nw: ROUND, ne: ROUND, sw: 0, se: 0 }, self.list.picture(&one.path).as_ref());
        sign(ui.painter(), shot.right_bottom() - vec2(8.0, 8.0), Align2::RIGHT_BOTTOM, &length(one.seconds), 11.0);
        if one.import {
            film(ui, shot.min + vec2(8.0, 8.0), r.id);
        }
        if on {
            ui.painter().rect_stroke(place, ROUND, Stroke::new(2.0, c.accent), StrokeKind::Outside);
        }
        let (left, room) = (place.left() + 13.0, place.width() - 13.0 - 40.0);
        let renames = self.naming.as_ref().is_some_and(|(p, _)| *p == one.path);
        self.name(ui, pos2(left, shot.bottom() + if renames { 18.0 } else { 20.0 }), room, one, 13.0);
        // The date says more than the size.
        let all = [about(one), one.when()].map(|t| cut_off(ui, &t, FontId::proportional(12.0), c.dim, room));
        let [whole, date] = all;
        let g = if whole.elided { date } else { whole };
        ui.painter().galley(pos2(left, shot.bottom() + 38.0 - g.size().y / 2.0), g, c.dim);
        self.more(ui, pos2(place.right() - 23.0, shot.bottom() + TEXT / 2.0), one)
    }

    /// How wide the columns have to be for all that is in them.
    fn measure(&self, ui: &Ui) -> Columns {
        let wide = |t: &str, f: FontId| ui.painter().layout_no_wrap(t.into(), f, Color32::WHITE).size().x;
        let head = |t: &str| wide(t, medium(11.5));
        let small = || FontId::proportional(12.0);
        // Letters hardly differ, so the longest text is about the widest one.
        let longest = |all: &mut dyn Iterator<Item = String>| all.max_by_key(|t| t.chars().count()).map_or(0.0, |t| wide(&t, small()) + 8.0);
        Columns {
            width: ui.available_width(),
            date: longest(&mut self.shown.iter().map(One::when)).max(head(w().date)),
            length: longest(&mut self.shown.iter().map(|o| length(o.seconds))).max(head(w().length)),
            size: longest(&mut self.shown.iter().filter_map(|o| o.size).map(amount)).max(head(w().size)),
        }
    }

    fn line(&mut self, ui: &mut Ui, place: Rect, c: &Columns, one: &One, on: bool, r: &Response) -> Option<Act> {
        let k = colors();
        if on || r.hovered() {
            ui.painter().rect_filled(place.shrink2(vec2(0.0, 1.0)), 11.0, if on { k.raised } else { k.hover.gamma_multiply(0.5) });
        }
        focus_ring(ui, r, 11);
        let shot = Rect::from_min_size(pos2(place.left() + 10.0, place.center().y - SMALL.y / 2.0), SMALL);
        picture(ui, shot, CornerRadius::same(8), self.list.picture(&one.path).as_ref());
        if one.import {
            film(ui, shot.min + vec2(6.0, 6.0), r.id);
        }
        let at = c.at(place.left());
        self.name(ui, pos2(at.name, place.center().y), at.date - APART - at.name, one, 13.0);
        let y = place.center().y;
        let put = |x: f32, a: Align2, t: String, color: Color32| ui.painter().text(pos2(x, y), a, t, FontId::proportional(12.0), color);
        put(at.date, Align2::LEFT_CENTER, one.when(), k.dim);
        put(at.length, Align2::RIGHT_CENTER, length(one.seconds), k.text);
        put(at.size, Align2::RIGHT_CENTER, one.size.map_or(String::new(), amount), k.dim);
        self.more(ui, pos2(place.right() - 25.0, y), one)
    }
}

/// Where the columns begin, and where the last two end.
struct At {
    name: f32,
    date: f32,
    length: f32,
    size: f32,
}

impl Columns {
    fn at(&self, left: f32) -> At {
        let right = left + self.width - 2.0 * SIDE + 20.0;
        let size = right - 10.0 - 30.0 - APART;
        let length = size - self.size - APART;
        let date = length - self.length - APART - self.date;
        At { name: left + 10.0 + SMALL.x + APART, date, length, size }
    }
}

fn heads(ui: &Ui, corner: Vec2, c: &Columns) {
    let at = c.at(corner.x + SIDE - 10.0);
    let y = corner.y + 10.0 + HEAD / 2.0;
    for (x, a, t) in [(at.name, Align2::LEFT_CENTER, w().name), (at.date, Align2::LEFT_CENTER, w().date), (at.length, Align2::RIGHT_CENTER, w().length), (at.size, Align2::RIGHT_CENTER, w().size)] {
        ui.painter().text(pos2(x, y), a, t, medium(11.5), colors().dim);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u8_cards_fill_every_window() {
        let of = |width: f32| { let p = Plan::cards(width); let Plan::Cards { columns, size } = p else { panic!() }; (columns, size.x) };
        // The approved window, the smallest one, and large screens.
        assert_eq!(of(1120.0), (4, 255.0));
        assert_eq!(of(720.0).0, 3);
        for width in (720..5200).step_by(7) {
            let (columns, wide) = of(width as f32);
            let used = columns as f32 * (wide + GAP.x) - GAP.x + 2.0 * SIDE;
            assert!(wide >= *CARD.start() && wide < 420.0 && used <= width as f32 && used > width as f32 - columns as f32 - 1.0, "{width}: {columns} of {wide}");
        }
    }

    #[test]
    fn u8_only_what_can_be_seen_is_drawn() {
        for plan in [Plan::cards(1120.0), Plan::List(Columns { width: 1120.0, date: 100.0, length: 40.0, size: 50.0 })] {
            for top in (0..9000).step_by(37) {
                let (top, bottom) = (top as f32, top as f32 + 600.0);
                let range = plan.between(top, bottom, 200);
                for i in 0..200 {
                    let r = plan.place(i);
                    assert!(range.contains(&i) || r.bottom() <= top || r.top() >= bottom, "{i} at {top}");
                }
                assert!(range.len() <= 24);
            }
            assert_eq!(plan.between(0.0, 100.0, 0), 0..0);
        }
    }
}
