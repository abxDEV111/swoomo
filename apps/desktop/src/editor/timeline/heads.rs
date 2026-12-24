//! U1. The left side of the timeline: the name of each row, its eye or
//! loudspeaker, and its lock. In a small window only icons, with a menu.

use super::super::tools::marker_beside;
use super::{Act, Given, Lane, id};
use crate::icons::{Icon, icon};
use crate::theme::{colors, cut_off, dim, entry, focus_ring, medium, named, small_button, toggle_at};
use crate::words::editor as w;
use eframe::egui::{Align, Layout, Popup, Rect, RectAlign, Sense, Ui, UiBuilder, Vec2, pos2, vec2};
use swoomo_project::Row;

pub const SMALL: f32 = 44.0;
/// An eye or a lock, with its icon in the middle.
const BUTTON: f32 = 24.0;
/// Where the name begins, and the free space at the right.
const NAME: f32 = 36.0;
const RIGHT: f32 = 6.0;

/// The switch for the automatic zooms, without its name.
const SWITCH: f32 = 27.0;

/// Wide enough for the longest name, within reason. The row for zooms has a switch
/// too, if there are automatic ones.
pub fn width(ui: &Ui, lanes: &[Lane], automatic: bool) -> f32 {
    let wide = |text: &str, size: f32| ui.painter().layout_no_wrap(text.into(), medium(size), colors().text).size().x;
    let row = |l: &Lane| wide(l.name(), 12.0) + if *l == Lane::Zoom && automatic { 6.0 + wide(w().auto, 11.0) + 7.0 + SWITCH } else { 0.0 };
    (NAME + lanes.iter().map(row).fold(0.0, f32::max) + 6.0 + 2.0 * BUTTON + RIGHT).clamp(180.0, 230.0)
}

pub fn show(ui: &mut Ui, g: &Given, placed: &[(Lane, Rect)], strip: &mut Lane) -> Option<Act> {
    let place = ui.max_rect();
    let mut act = None;
    for (lane, row) in placed {
        let r = Rect::from_x_y_ranges(place.x_range(), row.y_range());
        if !r.intersects(place) {
            continue;
        }
        // C cuts this one.
        if g.camera.is_some() && *strip == *lane {
            ui.painter().rect_filled(Rect::from_x_y_ranges(r.left()..=r.left() + 3.0, r.y_range().shrink(5.0)), 1.5, colors().accent);
        }
        act = if g.small { small(ui, g, *lane, r) } else { wide(ui, g, *lane, r, strip) }.or(act);
    }
    act
}

/// E22. Beside the ruler, where the flags are: from one marker to the next.
pub fn markers(ui: &mut Ui, g: &Given, r: Rect) -> Option<Act> {
    let (size, place) = if g.small { (20.0, r.shrink2(vec2(2.0, 0.0))) } else { (BUTTON, r.with_max_x(r.right() - RIGHT)) };
    let mut act = None;
    ui.scope_builder(UiBuilder::new().max_rect(place).layout(Layout::right_to_left(Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for (back, i, text) in [(false, Icon::On, w().marker_on), (true, Icon::Back, w().marker_back)] {
            let there = marker_beside(g.markers, g.cuts, g.now, g.playing, back).is_some();
            if ui.add_enabled_ui(there, |ui| small_button(ui, i, text, size, 15.0)).inner.clicked() {
                act = Some(Act::NextMarker(back));
            }
        }
        if !g.small {
            let c = colors();
            let (sign, ink) = if g.markers.is_empty() { (c.dim.gamma_multiply(0.62), c.dim) } else { (c.accent, c.text) };
            icon(ui.painter(), Icon::Flag, pos2(r.left() + 20.0, r.center().y), 15.0, sign);
            let name = cut_off(ui, w().row_markers, medium(12.0), ink, (ui.available_width() - NAME - 6.0).max(0.0));
            ui.painter().galley(pos2(r.left() + NAME, r.center().y - name.size().y / 2.0), name, ink);
        }
    });
    act
}

fn hide_icon(lane: Lane, hidden: bool) -> Icon {
    match (lane.is_sound(), hidden) {
        (true, false) => Icon::Speaker,
        (true, true) => Icon::SpeakerOff,
        (false, false) => Icon::Eye,
        (false, true) => Icon::EyeOff,
    }
}

/// What a click on the eye or loudspeaker does, and more about it.
fn hides(lane: Lane, hidden: bool) -> (&'static str, &'static str) {
    match (lane.is_sound(), hidden) {
        (true, false) => (w().mute, w().mute_hint),
        (true, true) => (w().unmute, w().unmute_hint),
        (false, false) => (w().hide, w().hide_hint),
        (false, true) => (w().show, w().show_hint),
    }
}

fn locks(locked: bool) -> (&'static str, &'static str) {
    if locked { (w().unlock, w().unlock_hint) } else { (w().lock, w().lock_hint) }
}

fn wide(ui: &mut Ui, g: &Given, lane: Lane, r: Rect, strip: &mut Lane) -> Option<Act> {
    let row = lane.of(&g.rows);
    let mut act = None;
    if matches!(lane, Lane::Video | Lane::Camera) && ui.interact(r, id(("head", lane)), Sense::click()).clicked() {
        *strip = lane;
    }
    let quiet = colors().dim.gamma_multiply(0.62);
    icon(ui.painter(), lane.icon(), pos2(r.left() + 20.0, r.center().y), 16.0, if row.hidden { quiet } else { lane.color() });
    let mut right = r.right() - RIGHT;
    let mut button = |ui: &Ui, i: Icon, (what, hint): (&str, &str), on: bool| {
        let at = Rect::from_center_size(pos2(right - BUTTON / 2.0, r.center().y), Vec2::splat(BUTTON));
        right = at.left();
        let b = ui.interact(at, id(("row", lane, matches!(i, Icon::Lock | Icon::Unlock))), Sense::click());
        if b.hovered() {
            ui.painter().rect_filled(at, 7.0, colors().hover);
        }
        icon(ui.painter(), i, at.center(), 15.0, if on || b.hovered() { colors().text } else { quiet });
        named(&b, &(w().for_row)(what, lane.name()), None);
        focus_ring(ui, &b, 7);
        b.on_hover_text(hint).clicked()
    };
    if button(ui, if row.locked { Icon::Lock } else { Icon::Unlock }, locks(row.locked), row.locked) {
        act = Some(Act::Row(lane, Row { locked: !row.locked, ..row }));
    }
    if lane != Lane::Video && button(ui, hide_icon(lane, row.hidden), hides(lane, row.hidden), row.hidden) {
        act = Some(Act::Row(lane, Row { hidden: !row.hidden, ..row }));
    }
    if lane == Lane::Zoom && g.automatic {
        let body = Rect::from_center_size(pos2(right - SWITCH + 12.0, r.center().y), vec2(24.0, 14.0));
        let on = g.zooms.auto;
        let text = ui.painter().layout_no_wrap(w().auto.into(), medium(11.0), colors().dim);
        let b = toggle_at(ui, body.expand2(vec2(3.0, 5.0)).union(Rect::from_min_size(pos2(body.left() - 6.0 - text.size().x, body.top()), text.size())), body, id("auto"), on, !row.locked, w().auto);
        right = body.left() - 6.0 - text.size().x;
        ui.painter().galley(pos2(right, r.center().y - text.size().y / 2.0), text, colors().dim);
        if b.on_hover_text(if on { w().auto_hide } else { w().auto_show }).clicked() {
            act = Some(Act::Automatic);
        }
    }
    let name = cut_off(ui, lane.name(), medium(12.0), if row.hidden { colors().dim } else { colors().text }, (right - 6.0 - r.left() - NAME).max(0.0));
    ui.painter().galley(pos2(r.left() + NAME, r.center().y - name.size().y / 2.0), name, colors().text);
    act
}

fn small(ui: &mut Ui, g: &Given, lane: Lane, r: Rect) -> Option<Act> {
    let row = lane.of(&g.rows);
    let b = ui.interact(Rect::from_center_size(r.center() + vec2(1.0, 0.0), vec2(32.0, r.height().min(32.0))), id(("head", lane)), Sense::click());
    if b.hovered() || Popup::is_id_open(ui.ctx(), Popup::default_response_id(&b)) {
        ui.painter().rect_filled(b.rect, 8.0, colors().hover);
    }
    let p = ui.painter();
    icon(p, lane.icon(), b.rect.center(), 17.0, if row.hidden { colors().dim.gamma_multiply(0.62) } else { lane.color() });
    // What is hidden or locked can be seen without opening the menu.
    for (on, i, x) in [(row.locked, Icon::Lock, 11.0), (row.hidden, hide_icon(lane, true), -11.0)] {
        if on {
            let at = b.rect.center() + vec2(x, 7.0);
            p.circle_filled(at, 6.5, colors().panel);
            icon(p, i, at, 10.0, colors().text);
        }
    }
    named(&b, &(w().row_menu)(lane.name()), None);
    focus_ring(ui, &b, 8);
    let mut act = None;
    let b = b.on_hover_text(lane.name());
    Popup::menu(&b).align(RectAlign::RIGHT_START).gap(6.0).show(|ui| {
        ui.set_min_width(160.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.horizontal(|ui| {
            ui.add_space(9.0);
            ui.label(dim(lane.name()));
        });
        if lane == Lane::Zoom && g.automatic && !row.locked {
            let (i, text) = if g.zooms.auto { (Icon::Close, w().auto_hide) } else { (Icon::Zoom, w().auto_show) };
            if entry(ui, i, text, colors().text).clicked() {
                act = Some(Act::Automatic);
            }
        }
        let (what, hint) = hides(lane, row.hidden);
        if lane != Lane::Video && entry(ui, hide_icon(lane, !row.hidden), what, colors().text).on_hover_text(hint).clicked() {
            act = Some(Act::Row(lane, Row { hidden: !row.hidden, ..row }));
        }
        let (what, hint) = locks(row.locked);
        if entry(ui, if row.locked { Icon::Unlock } else { Icon::Lock }, what, colors().text).on_hover_text(hint).clicked() {
            act = Some(Act::Row(lane, Row { locked: !row.locked, ..row }));
        }
    });
    act
}
