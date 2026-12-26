//! C10. Pressed shortcuts in the side panel: how all of them look, which ones
//! show, and one of them.

use super::panel::{Ask, body, notices, thing_head};
use super::timeline::{Lane, clock, length};
use crate::icons::{Icon, icon};
use crate::settings_window::Page;
use crate::theme::{PERCENT, SECONDS, button, colors, dim, focus_ring, heading, labelled_wide, medium, mix, named, segments, slider};
use crate::words::editor as w;
use eframe::egui::{Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use swoomo_export::{Movie, Press, Shortcut, sign};
use swoomo_project::{Cuts, Edit, KeyLook, KeyPlace, KeyStyle};

/// The shortcuts of a kind, and how often they were pressed in this video.
fn kinds<'a>(all: &'a [Press], cuts: &Cuts) -> Vec<(&'a [String], usize)> {
    let mut out: Vec<(&[String], usize)> = vec![];
    for p in all.iter().filter(|p| cuts.video(p.t).is_some()) {
        match out.iter_mut().find(|k| k.0 == p.keys) {
            Some(k) => k.1 += 1,
            None => out.push((&p.keys, 1)),
        }
    }
    out
}

/// For all of them together.
pub fn settings(ui: &mut Ui, edit: &mut Edit, movie: &Movie, cuts: &Cuts) -> Option<Ask> {
    if movie.presses().is_empty() {
        ui.label(dim(if movie.has_keys() { w().no_keys_pressed } else { w().no_keys_saved }));
        let open = !movie.has_keys() && button(ui, w().open_settings).clicked();
        return open.then_some(Ask::Settings(Page::Recording));
    }
    // The switch at the top says whether they are hidden.
    let mut rows = edit.rows;
    rows.keys.hidden = false;
    let locked = notices(ui, Lane::Keys, &mut rows);
    edit.rows.keys.locked = rows.keys.locked;
    ui.add_enabled_ui(!locked && !edit.rows.keys.hidden, |ui| {
        let k = &mut edit.keys;
        let before = k.style;
        segments(ui, &mut k.style, &[(KeyStyle::Drawn, w().drawn_keys), (KeyStyle::Label, w().key_label)]);
        if k.style != before {
            k.dark = k.style.is_dark();
        }
        segments(ui, &mut k.dark, &[(false, w().keys_light), (true, w().keys_dark)]);
        slider(ui, w().size, &mut k.size, KeyLook::SIZES, PERCENT, None);
        slider(ui, w().stays_for, &mut k.stays, KeyLook::STAYS, SECONDS, None);
        place(ui, &mut k.place);
        let kinds = kinds(movie.presses(), cuts);
        if !kinds.is_empty() {
            ui.add_space(2.0);
            heading(ui, w().which_keys);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (keys, times) in kinds {
                    let hidden = edit.pressed.hides(keys);
                    if kind(ui, keys, times, hidden) {
                        edit.pressed.hide(keys, !hidden);
                    }
                }
            });
        }
        ui.label(dim(w().keys_private));
    });
    None
}

fn place_name(p: KeyPlace) -> &'static str {
    match p {
        KeyPlace::TopLeft => w().top_left,
        KeyPlace::Top => w().top_middle,
        KeyPlace::TopRight => w().top_right,
        KeyPlace::BottomLeft => w().bottom_left,
        KeyPlace::Bottom => w().bottom_middle,
        KeyPlace::BottomRight => w().bottom_right,
    }
}

/// A small video with the six places in it, below each other with the sliders.
fn place(ui: &mut Ui, now: &mut KeyPlace) {
    const BOX: Vec2 = vec2(92.0, 54.0);
    let c = colors();
    let font = FontId::proportional(12.5);
    let name = ui.painter().layout_no_wrap(w().place.into(), font, c.text);
    let left = name.size().x.max(74.0) + 9.0;
    let room = (ui.available_width() - left - BOX.x - 12.0).max(40.0);
    let about = ui.painter().layout(place_name(*now).into(), FontId::proportional(12.0), c.dim, room);
    let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), BOX.y.max(about.size().y)), Sense::hover());
    let middle = |high: f32| row.center().y - high / 2.0;
    ui.painter().galley(pos2(row.left(), middle(name.size().y)), name, c.text);
    let field = Rect::from_min_size(pos2(row.left() + left, middle(BOX.y)), BOX);
    ui.painter().rect(field, 8.0, c.field, Stroke::new(1.0, c.line), StrokeKind::Inside);
    ui.painter().galley(pos2(field.right() + 12.0, middle(about.size().y)), about, c.dim);
    let cell = (BOX - vec2(8.0, 6.0)) / vec2(3.0, 2.0);
    for (i, p) in KeyPlace::ALL.into_iter().enumerate() {
        let at = Rect::from_min_size(field.min + vec2(4.0, 3.0) + cell * vec2((i % 3) as f32, (i / 3) as f32), cell);
        let b = ui.interact(at, r.id.with(i), Sense::click());
        if b.clicked() {
            *now = p;
        }
        let on = *now == p;
        let color = if on { c.accent } else if b.hovered() { c.dim } else { c.track };
        ui.painter().rect_filled(Rect::from_center_size(at.center(), if on { vec2(20.0, 9.0) } else { vec2(14.0, 7.0) }), 3.0, color);
        named(&b, place_name(p), Some(on));
        focus_ring(ui, &b, 5);
    }
}

/// One line of the list, with an eye at the right. True after a click on that.
fn kind(ui: &mut Ui, keys: &[String], times: usize, hidden: bool) -> bool {
    const EYE: f32 = 26.0;
    let c = colors();
    let faint = |v: Color32| if hidden { mix(c.panel, v, 0.42) } else { v };
    let (row, r) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let p = ui.painter();
    let times = p.layout_no_wrap(format!("{times}×"), FontId::proportional(12.0), faint(c.dim));
    let room = row.width() - EYE - times.size().x - 16.0;
    // Four long names need smaller letters.
    let sizes = [(11.5, 7.0), (10.5, 5.0), (9.5, 4.0), (8.5, 3.0)];
    let all = sizes.map(|(size, side)| (keys.iter().map(|k| p.layout_no_wrap(sign(k).into(), medium(size), faint(c.text))).collect::<Vec<_>>(), side));
    let width = |(caps, side): &(Vec<_>, f32)| caps.iter().map(|g: &std::sync::Arc<eframe::egui::Galley>| (g.size().x + 2.0 * side).max(22.0) + 5.0).sum::<f32>();
    let fits = all.iter().position(|a| width(a) <= room).unwrap_or(sizes.len() - 1);
    let (caps, side) = &all[fits];
    let mut x = row.left();
    for g in caps {
        let cap = Rect::from_min_size(pos2(x, row.center().y - 12.0), vec2((g.size().x + 2.0 * side).max(22.0), 24.0));
        p.rect_filled(cap, 6.0, faint(mix(c.raised, c.dim, 0.3)));
        let top = cap.with_max_y(cap.bottom() - 2.0);
        p.rect_filled(top, 6.0, faint(c.raised));
        p.galley(top.center() - g.size() / 2.0, g.clone(), c.text);
        x = cap.right() + 5.0;
    }
    p.galley(pos2(x + 3.0, row.center().y - times.size().y / 2.0), times, c.dim);
    let eye = Rect::from_center_size(pos2(row.right() - EYE / 2.0 + 5.0, row.center().y), Vec2::splat(EYE));
    let b = ui.interact(eye, r.id.with(keys), Sense::click());
    if b.hovered() {
        ui.painter().rect_filled(eye, 7.0, c.hover);
    }
    icon(ui.painter(), if hidden { Icon::EyeOff } else { Icon::Eye }, eye.center(), 17.0, if b.hovered() { c.text } else { c.dim });
    let name = if hidden { w().show_every } else { w().hide_every }(&keys.join("+"));
    named(&b, &name, None);
    focus_ring(ui, &b, 7);
    b.on_hover_text(name).clicked()
}

/// For the one with this number, which is there.
pub fn one(ui: &mut Ui, edit: &mut Edit, all: &[Shortcut], presses: &[Press], number: usize) -> Option<Ask> {
    let k = all.iter().find(|k| k.number == number)?;
    let press = &presses[number];
    let keys = press.keys.join("+");
    let mut ask = thing_head(ui, Icon::Press, colors().keys, &keys, None, true);
    body(ui, ("key", number), |ui| {
        ui.label(dim((w().zoom_time)(&clock(k.place.start), &length(k.place.end - k.place.start))));
        let (this, every) = (edit.pressed.part(press.t).hidden, edit.pressed.hides(&press.keys));
        let eye = |hidden: bool| if hidden { Icon::Eye } else { Icon::EyeOff };
        // While all of them are hidden, nobody would see the difference.
        if ui.add_enabled_ui(!every, |ui| labelled_wide(ui, eye(this), if this { w().show_key } else { w().hide_key })).inner.clicked() {
            ask = Some(Ask::HideKey(number, !this));
        }
        let name = if every { w().show_every } else { w().hide_every }(&keys);
        if labelled_wide(ui, eye(every), &name).clicked() {
            edit.pressed.hide(&press.keys, !every);
        }
        ui.label(dim((w().key_hint)(w().row_keys)));
    });
    ask
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    #[test]
    fn c10_the_list_counts_what_is_in_the_video() {
        let press = |t: i64, keys: &str| Press { t: t * 1_000_000_000, keys: keys.split('+').map(String::from).collect() };
        let all = [press(1, "Ctrl+S"), press(2, "Alt+Tab"), press(3, "Ctrl+S"), press(6, "Ctrl+S"), press(7, "Esc")];
        let list = |cuts: &Cuts| kinds(&all, cuts).into_iter().map(|(k, n)| (k.join("+"), n)).collect::<Vec<_>>();
        let of = |all: &[(&str, usize)]| all.iter().map(|(k, n)| ((*k).to_owned(), *n)).collect::<Vec<_>>();
        assert_eq!(list(&Cuts::new(&[], 10_000_000_000)), of(&[("Ctrl+S", 3), ("Alt+Tab", 1), ("Esc", 1)]));
        assert_eq!(list(&Cuts::new(&[Clip::new(1_500_000_000, 5_000_000_000, 1.0)], 10_000_000_000)), of(&[("Alt+Tab", 1), ("Ctrl+S", 1)]));
    }
}
