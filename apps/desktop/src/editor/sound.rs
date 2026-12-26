//! A1, A3, A8. The group for sounds: how loud they are, the music, and speaking
//! afterwards.

use super::music;
use super::panel::{Ask, Video, notices};
use super::timeline::Lane;
use crate::icons::Icon;
use crate::theme::{PERCENT, Unit, dim, heading, labelled_wide, slider_called, switch};
use crate::words::editor as w;
use eframe::egui::Ui;
use swoomo_project::{Edit, Track, VOLUMES};

/// `name` is what a screen reader says.
pub(super) fn volume(ui: &mut Ui, name: &str, value: &mut f32, mixed: Option<&str>) {
    slider_called(ui, w().volume, name, value, VOLUMES, Unit { zero: Some(w().off), ..PERCENT }, mixed);
}

pub(super) fn settings(ui: &mut Ui, edit: &mut Edit, video: &Video) -> Option<Ask> {
    let (lanes, mut ask) = (video.lanes, None);
    let recorded = video.movie.has_sound(Track::Microphone);
    if let Some(lane) = [Lane::Microphone, Lane::Own].into_iter().find(|l| lanes.contains(l)) {
        // The only sound of a video needs no name.
        let own = lane == Lane::Own;
        if !own {
            heading(ui, lane.name());
        }
        let locked = notices(ui, lane, &mut edit.rows);
        ui.add_enabled_ui(!locked, |ui| {
            volume(ui, &(w().for_row)(w().volume, lane.name()), &mut edit.sound.microphone, None);
        });
        // A8. Otherwise there would be nothing to hear at all.
        if recorded && !(edit.takes.is_empty() && edit.sound.recorded) {
            ui.add_enabled_ui(!locked, |ui| switch(ui, &mut edit.sound.recorded, if own { w().own_too } else { w().recorded_too }));
        }
    } else {
        heading(ui, Lane::Microphone.name());
    }
    if labelled_wide(ui, Icon::Microphone, w().speak).clicked() {
        ask = Some(Ask::Speak(None));
    }
    ui.label(dim(w().speak_hint));
    if lanes.contains(&Lane::Sound) {
        ui.add_space(4.0);
        heading(ui, Lane::Sound.name());
        let locked = notices(ui, Lane::Sound, &mut edit.rows);
        ui.add_enabled_ui(!locked, |ui| volume(ui, &(w().for_row)(w().volume, Lane::Sound.name()), &mut edit.sound.system, None));
    }
    ask.or(music::settings(ui, edit, video.songs, video.cuts, lanes, video.reading))
}
