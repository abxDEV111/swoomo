//! A1, A2, A3. The group for sounds: how loud they are, what happens to the
//! microphone, and the music. `hearing.rs` and `music.rs` do the work.

use super::buttons::progress;
use super::music;
use super::panel::{Ask, Video, notices};
use super::timeline::Lane;
use crate::theme::{PERCENT, Unit, colors, dim, heading, segments_called, slider_called};
use crate::words::editor as w;
use eframe::egui::{self, RichText, Ui};
use swoomo_project::{Edit, VOLUMES, Voice};

/// `name` is what a screen reader says.
pub(super) fn volume(ui: &mut Ui, name: &str, value: &mut f32, mixed: Option<&str>) {
    slider_called(ui, w().volume, name, value, VOLUMES, Unit { zero: Some(w().off), ..PERCENT }, mixed);
}

pub(super) fn settings(ui: &mut Ui, edit: &mut Edit, video: &Video) -> Option<Ask> {
    let (hearing, lanes) = (video.hearing, video.lanes);
    if let Some(lane) = [Lane::Microphone, Lane::Own].into_iter().find(|l| lanes.contains(l)) {
        // The only sound of a video needs no name.
        let own = lane == Lane::Own;
        if !own {
            heading(ui, lane.name());
        }
        let locked = notices(ui, lane, &mut edit.rows);
        ui.add_enabled_ui(!locked, |ui| {
            volume(ui, &(w().for_row)(w().volume, lane.name()), &mut edit.sound.microphone, None);
            ui.add_space(2.0);
            ui.label(w().voice);
            let all = [(Voice::Off, w().voice_off), (Voice::Clean, w().voice_clean), (Voice::Podcast, w().voice_podcast), (Voice::Loud, w().voice_loud)];
            segments_called(ui, &mut edit.sound.voice, &all, |v| (w().for_row)(w().voice, v));
        });
        let about = match edit.sound.voice {
            Voice::Off if own => w().voice_off_own,
            Voice::Off => w().voice_off_hint,
            _ if hearing.speaks() == Some(false) => if own { w().no_voice_own } else { w().no_voice },
            Voice::Clean => w().voice_clean_hint,
            Voice::Podcast => w().voice_podcast_hint,
            Voice::Loud => w().voice_loud_hint,
        };
        ui.label(dim(about));
        if let Some(why) = hearing.error() {
            ui.add(egui::Label::new(RichText::new((w().voice_failed)(&why)).color(colors().red)).wrap());
        } else if let Some(part) = hearing.progress() {
            progress(ui, part, w().cleaning, true, ui.available_width());
            ui.label(dim(w().cleaning_hint));
        }
    }
    if lanes.contains(&Lane::Sound) {
        ui.add_space(4.0);
        heading(ui, Lane::Sound.name());
        let locked = notices(ui, Lane::Sound, &mut edit.rows);
        ui.add_enabled_ui(!locked, |ui| volume(ui, &(w().for_row)(w().volume, Lane::Sound.name()), &mut edit.sound.system, None));
    }
    music::settings(ui, edit, video.songs, video.cuts, lanes, video.reading)
}
