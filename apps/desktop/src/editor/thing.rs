//! U1, E17. The settings of what is chosen on the timeline. They take the place
//! of a group in the side panel, with a way back.

use super::camera;
use super::item::{self, Items};
use super::note;
use super::chosen::{Chosen, Thing};
use super::press;
use super::panel::{Ask, Panel, body, thing_head};
use super::hearing::Hearing;
use super::sound;
use super::speak;
use super::timeline::{clock, length, times};
use super::title;
use super::zoom::{self, Zooms};
use crate::icons::Icon;
use crate::theme::{TIMES, Unit, button, colors, dim, segments, slider};
use crate::words::editor as w;
use eframe::egui::{self, Ui, vec2};
use swoomo_export::{Press, Shortcut};
use swoomo_project::{Cuts, Edit, Kind, NoteKind, SPEEDS};

/// What the settings need to know about the video.
pub struct About<'a> {
    pub zooms: &'a Zooms,
    pub items: &'a Items,
    /// E18, E19. Where the texts and shapes are, and what their settings need.
    pub written: &'a Items,
    pub note: note::About<'a>,
    /// C10. Where the shortcuts are, and what was pressed.
    pub keys: &'a [Shortcut],
    pub presses: &'a [Press],
    /// It is higher than wide.
    pub upright: bool,
    /// Width and height of the whole recorded picture.
    pub shape: (f32, f32),
    /// The recording has some.
    pub sound: bool,
    /// Z5. It is known where the mouse was.
    pub pointer: bool,
    /// A8. The recording has a voice, and the files of the others.
    pub voice: bool,
    pub hearing: &'a Hearing,
}

pub fn show(ui: &mut Ui, panel: &mut Panel, chosen: &Chosen, edit: &mut Edit, cuts: &mut Cuts, about: &About) -> Option<Ask> {
    let (c, &About { zooms, items, written, ref note, keys, presses, upright, shape, sound, pointer, voice, hearing }) = (colors(), about);
    match chosen.only() {
        Some(Thing::Clip(i)) if i < cuts.clips().len() => {
            let (clip, (n, count)) = (cuts.clips()[i].clone(), cuts.number(i));
            if let Some(was) = clip.title {
                let ask = thing_head(ui, Icon::Title, c.text, &(w().title_of)(n, count), Some(w().delete_title), true);
                let mut new = was.clone();
                body(ui, ("title", i), |ui| title::settings(ui, panel, &mut new, note.notes));
                if new != was {
                    cuts.set_title(i, new);
                }
                return ask;
            }
            let ask = thing_head(ui, Icon::Video, c.text, &(w().segment_of)(n, count), Some(w().delete_segment), count > 1);
            body(ui, ("segment", i), |ui| {
                let recorded = length(clip.end - clip.start);
                ui.label(dim(if clip.speed == 1.0 { recorded } else { (w().segment_long)(&length(clip.length()), &recorded) }));
                speed(ui, cuts, &[i]);
                let now = cuts.clips()[i].speed;
                let same = cuts.clips().iter().all(|c| c.is_card() || c.speed == now);
                if count > 1 && ui.add_enabled_ui(!same, |ui| button(ui, w().same_for_all)).inner.clicked() {
                    (0..cuts.clips().len()).for_each(|k| cuts.set_speed(k, now));
                }
                if sound {
                    ui.add_space(2.0);
                    volume(ui, cuts, &[i]);
                }
            });
            ask
        }
        Some(Thing::Marker(i)) if i < edit.markers.len() => marker(ui, panel, edit, cuts, i),
        Some(Thing::Zoom(i)) if i < zooms.all.len() => {
            let n = zooms.shown.iter().position(|s| s.0 == i).unwrap_or(0);
            let ask = thing_head(ui, Icon::Zoom, c.zoom, &(w().zoom_of)(n + 1, zooms.shown.len()), Some(w().delete_zoom), true);
            let mut new = zooms.all[i];
            body(ui, ("zoom", i), |ui| {
                if let Some(r) = zooms.place(i) {
                    ui.label(dim((w().zoom_time)(&clock(r.start), &length(r.end - r.start))));
                }
                zoom::settings(ui, &mut new, zooms.closer, panel.knows_pointer);
            });
            ask.or((new != zooms.all[i]).then_some(Ask::Zoom(i, new)))
        }
        Some(Thing::Item(i)) if i < edit.items.len() => {
            let (icon, name) = item::look(edit.items[i].kind);
            let bin = match edit.items[i].kind {
                Kind::Highlight => w().delete_highlight,
                Kind::Magnify => w().delete_glass,
                Kind::Blur | Kind::Pixels | Kind::Cover => w().delete_mask,
            };
            let ask = thing_head(ui, icon, c.items, name, Some(bin), true);
            body(ui, ("item", i), |ui| {
                if let Some(r) = items.place(i).filter(|_| edit.items[i].kind != Kind::Magnify) {
                    ui.label(dim((w().zoom_time)(&clock(r.start), &length(r.end - r.start))));
                }
                item::settings(ui, &mut edit.items[i], shape, pointer);
            });
            ask
        }
        Some(Thing::Note(i)) if i < edit.notes.len() => {
            let n = &mut edit.notes[i];
            let is_text = n.kind == NoteKind::Text;
            let (icon, mut name) = note::look(n);
            if is_text {
                name = w().text.into();
            }
            let bin = if is_text { w().delete_text } else { w().delete_shape };
            let ask = thing_head(ui, icon, c.notes, &name, Some(bin), true);
            let more = body(ui, ("note", i), |ui| {
                let more = note::settings(ui, panel, n, note);
                if let Some(r) = written.place(i) {
                    ui.label(dim((w().zoom_time)(&clock(r.start), &length(r.end - r.start))));
                }
                more
            });
            ask.or(more)
        }
        Some(Thing::Take(i)) if i < edit.takes.len() => {
            let gone = hearing.is_gone(&edit.takes[i].file);
            speak::settings(ui, edit, cuts, i, voice, gone)
        }
        Some(Thing::Key(i)) if keys.iter().any(|k| k.number == i) => press::one(ui, edit, keys, presses, i),
        Some(Thing::Part(i)) if i < edit.camera.parts.len() => {
            let ask = thing_head(ui, Icon::Camera, c.camera, &(w().camera_part)(i + 1, edit.camera.parts.len()), Some(w().hide_camera_there), chosen.can_go(edit, cuts));
            body(ui, ("part", i), |ui| {
                if let Some(t) = cuts.video(edit.camera.parts[i].start) {
                    ui.label(dim((w().camera_part_from)(&clock(t))));
                }
                camera::part(ui, &mut edit.camera, i, upright);
            });
            ask
        }
        _ => several(ui, edit, cuts, chosen, sound),
    }
}

fn marker(ui: &mut Ui, panel: &mut Panel, edit: &mut Edit, cuts: &Cuts, i: usize) -> Option<Ask> {
    let mut ask = thing_head(ui, Icon::Flag, colors().accent, w().marker, Some(w().delete_marker), true);
    let several = edit.markers.len() > 1;
    let m = &mut edit.markers[i];
    body(ui, ("marker", i), |ui| {
        if let Some(t) = cuts.video(m.t) {
            ui.label(dim((w().marker_at)(&clock(t))));
        }
        let r = ui.add(egui::TextEdit::singleline(&mut m.name).hint_text(w().marker_name).char_limit(60).desired_width(f32::INFINITY).margin(vec2(10.0, 8.0)));
        r.widget_info(|| egui::WidgetInfo { label: Some(w().marker_name.into()), ..egui::WidgetInfo::text_edit(true, &m.name, &m.name, w().marker_name) });
        if panel.naming.take() == Some(i) {
            r.request_focus();
        }
        ui.label(dim(w().marker_hint_name));
        ui.horizontal_wrapped(|ui| {
            if button(ui, w().cut_here).on_hover_text(w().cut_here_hint).clicked() {
                ask = Some(Ask::Cut(m.t));
            }
            if several && button(ui, w().cut_at_markers).on_hover_text(w().cut_at_markers_hint).clicked() {
                ask = Some(Ask::CutAtMarkers);
            }
        });
    });
    ask
}

/// E17. For several things at once.
fn several(ui: &mut Ui, edit: &Edit, cuts: &mut Cuts, chosen: &Chosen, sound: bool) -> Option<Ask> {
    let only = |kind| chosen.numbers(kind).len() == chosen.len();
    let bin = if only(Thing::Part) { w().hide_camera_there } else if only(Thing::Key) { w().hide_these } else { w().delete_these };
    let can = chosen.can_go(edit, cuts);
    let mut ask = thing_head(ui, Icon::Area, colors().text, &(w().several)(chosen.len()), None, can);
    body(ui, "several", |ui| {
        ui.label(chosen.say(cuts));
        let mut clips: Vec<usize> = chosen.numbers(Thing::Clip).into_iter().filter(|i| *i < cuts.clips().len()).collect();
        if !clips.is_empty() {
            let long = clips.iter().map(|i| cuts.clips()[*i].length()).sum();
            ui.label(dim((w().chosen_long)(&length(long))));
        }
        clips.retain(|i| !cuts.clips()[*i].is_card());
        if !clips.is_empty() {
            speed(ui, cuts, &clips);
            if sound {
                volume(ui, cuts, &clips);
            }
        }
        if ui.add_enabled_ui(can, |ui| button(ui, bin)).inner.on_hover_text(w().delete_key).clicked() {
            ask = Some(Ask::Delete);
        }
        ui.label(dim(w().ctrl_hint));
    });
    ask
}

/// The speed of these segments. There is at least one.
fn speed(ui: &mut Ui, cuts: &mut Cuts, which: &[usize]) {
    let first = cuts.clips()[which[0]].speed;
    let same = which.iter().all(|i| cuts.clips()[*i].speed == first);
    // If they differ, no button is lit.
    let now = same.then_some(first);
    let mut to = now;
    let all = [0.5, 1.0, 1.5, 2.0, 4.0, 8.0].map(|v| (Some(v), times(v)));
    segments(ui, &mut to, &all.each_ref().map(|(v, name)| (*v, name.as_str())));
    let mut pulled = first;
    slider(ui, w().speed, &mut pulled, SPEEDS, Unit { digits: 2, ..TIMES }, (!same).then_some(w().mixed));
    if pulled != first {
        // The slider stops at steps of 0.05.
        to = Some((pulled * 20.0).round() / 20.0);
    }
    if let Some(v) = to.filter(|_| to != now) {
        which.iter().for_each(|i| cuts.set_speed(*i, v));
    }
    if which.iter().any(|i| cuts.clips()[*i].speed > 4.0) {
        ui.label(dim(w().sound_off));
    }
}

/// A1. How loud these segments are. There is at least one.
fn volume(ui: &mut Ui, cuts: &mut Cuts, which: &[usize]) {
    let first = cuts.clips()[which[0]].volume;
    let same = which.iter().all(|i| cuts.clips()[*i].volume == first);
    let mut to = first;
    // Where all are too fast, there is nothing to hear.
    let heard = which.iter().any(|i| cuts.clips()[*i].speed <= 4.0);
    ui.add_enabled_ui(heard, |ui| sound::volume(ui, w().volume, &mut to, (!same).then_some(w().mixed)));
    if to != first {
        which.iter().for_each(|i| cuts.set_volume(*i, to));
    }
}
