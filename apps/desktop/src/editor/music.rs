//! A3. The user's own music: its settings, its wave, and when it gets quieter.
//! Where it plays is in the timeline, and `crates/export/src/music.rs` plays it.

use super::panel::{Ask, notices};
use super::sound::volume;
use super::timeline::Lane;
use crate::engine::lock;
use crate::icons::{Icon, icon};
use crate::theme::{colors, cut_off, dim, heading, labelled_wide, medium, named, small_button, switch};
use crate::words::editor as w;
use eframe::egui::{self, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use swoomo_export::{AddedMusic, Movie, Quieter, Talk, Talks, Wave};
use swoomo_project::{Cuts, Edit, Music, Take};

/// What is known about a file.
#[derive(Clone, Default)]
pub enum Tune {
    /// It is still being read.
    #[default]
    Reading,
    /// Its wave, and how long it takes until it begins again.
    There(Arc<Wave>, i64),
    /// Nobody can read it. Perhaps it has been deleted.
    Gone,
}

/// What `Quieter` came from.
struct From {
    cuts: Arc<Cuts>,
    talks: Talks,
    /// A8. Whether the recorded voice is heard, and which other ones.
    recorded: bool,
    takes: Vec<Take>,
}

impl From {
    fn is(&self, edit: &Edit, cuts: &Arc<Cuts>, talks: &Talks) -> bool {
        let one = |t: &Talks| t.recorded.as_ref().map(Arc::as_ptr);
        let all = |t: &Talks| t.takes.values().map(Arc::as_ptr).collect::<Vec<*const Talk>>();
        Arc::ptr_eq(&self.cuts, cuts) && self.recorded == edit.sound.recorded && self.takes == edit.takes && one(&self.talks) == one(talks) && all(&self.talks) == all(talks)
    }
}

/// What the editor finds out about the music.
#[derive(Default)]
pub struct Songs {
    /// The name of the file, and what its thread has found.
    file: Option<(String, Arc<Mutex<Tune>>)>,
    quieter: RefCell<Option<(From, Arc<Quieter>)>>,
}

impl Songs {
    /// Reads a new file, in a thread of its own: an hour of music takes a second.
    pub fn follow(&mut self, movie: &Arc<Movie>, edit: &Edit, ctx: &egui::Context) {
        let wanted = edit.music.as_ref().map(|m| &m.file);
        if self.file.as_ref().map(|f| &f.0) == wanted {
            return;
        }
        self.file = wanted.map(|name| {
            let found = Arc::new(Mutex::new(Tune::Reading));
            let (path, to, ctx) = (movie.music().join(name), found.clone(), ctx.clone());
            std::thread::spawn(move || {
                // Nobody wants it any more once the other one is gone.
                let read = Wave::of_music(&path, || Arc::strong_count(&to) > 1);
                *lock(&to) = match read {
                    Ok(Some((wave, round))) => Tune::There(Arc::new(wave), round),
                    Ok(None) => return,
                    Err(e) => {
                        eprintln!("the music cannot be read: {e:#}");
                        Tune::Gone
                    }
                };
                ctx.request_repaint();
            });
            (name.clone(), found)
        });
    }

    pub fn tune(&self) -> Tune {
        self.file.as_ref().map_or(Tune::Reading, |f| lock(&f.1).clone())
    }

    /// When it gets quieter, as soon as it is known who speaks when.
    pub fn quieter(&self, movie: &Movie, edit: &Edit, cuts: &Arc<Cuts>, talks: &Talks) -> Option<Arc<Quieter>> {
        if !Quieter::is_wanted(edit) || talks.recorded.is_none() && talks.takes.is_empty() {
            return None;
        }
        let mut kept = self.quieter.borrow_mut();
        if let Some((from, q)) = &*kept
            && from.is(edit, cuts, talks)
        {
            return Some(q.clone());
        }
        let new = Quieter::new(movie, edit, cuts, talks);
        // Most changes of the cuts change nothing here. Whoever plays it can then
        // go on with the same one.
        let q = kept.take().map(|k| k.1).filter(|q| **q == new).unwrap_or_else(|| Arc::new(new));
        let from = From { cuts: cuts.clone(), talks: talks.clone(), recorded: edit.sound.recorded, takes: edit.takes.clone() };
        *kept = Some((from, q.clone()));
        Some(q)
    }
}

/// Puts a file that was just added into the video. It keeps its place and all
/// settings of the one before.
pub fn put(edit: &mut Edit, new: AddedMusic, cuts: &Cuts) {
    let mut m = edit.music.take().unwrap_or_default();
    if m.place(cuts).is_empty() {
        // Nobody would ever hear it there.
        (m.start, m.end) = (None, None);
    }
    edit.music = Some(Music { file: new.file, name: new.name, ..m });
}

/// "0:14"
fn long(ns: i64) -> String {
    let s = (ns + 500_000_000) / 1_000_000_000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// `reading` is whether a new file is on its way into the project.
pub(super) fn settings(ui: &mut Ui, edit: &mut Edit, songs: &Songs, cuts: &Cuts, lanes: &[Lane], reading: bool) -> Option<Ask> {
    let mut ask = None;
    ui.add_space(4.0);
    heading(ui, Lane::Music.name());
    let Some(m) = &mut edit.music else {
        ui.add_enabled_ui(!reading, |ui| {
            if labelled_wide(ui, Icon::Music, if reading { w().adding_music } else { w().add_music }).clicked() {
                ask = Some(Ask::ChooseMusic);
            }
        });
        ui.label(dim(w().add_music_hint));
        return ask;
    };
    let locked = notices(ui, Lane::Music, &mut edit.rows);
    let (tune, mut gone) = (songs.tune(), false);
    let place = m.place(cuts);
    ui.add_enabled_ui(!locked, |ui| {
        let about = match &tune {
            _ if reading => w().adding_music.to_owned(),
            Tune::There(_, round) if place.end - place.start > *round => (w().music_repeats)(&long(*round)),
            Tune::There(_, round) => long(*round),
            Tune::Reading | Tune::Gone => String::new(),
        };
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::hover());
        let c = colors();
        ui.painter().rect(rect, 10.0, c.field, Stroke::new(1.0, c.line), StrokeKind::Inside);
        icon(ui.painter(), Icon::Music, rect.left_center() + vec2(20.0, 0.0), 18.0, c.music);
        let buttons = Rect::from_min_max(pos2(rect.right() - 66.0, rect.top()), rect.max - vec2(5.0, 0.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.add_enabled_ui(!reading, |ui| small_button(ui, Icon::Swap, w().other_music, 28.0, 16.0)).inner.clicked() {
                ask = Some(Ask::ChooseMusic);
            }
            gone = small_button(ui, Icon::Bin, w().remove_music, 28.0, 16.0).clicked();
        });
        let room = buttons.left() - rect.left() - 40.0;
        let name = cut_off(ui, &m.name, medium(12.5), c.text, room);
        let about = cut_off(ui, &about, FontId::proportional(11.5), c.dim, room);
        let words = Rect::from_min_max(pos2(rect.left() + 34.0, rect.top()), pos2(buttons.left() - 6.0, rect.bottom()));
        let r = ui.interact(words, ui.scope_id().with("music file"), Sense::hover());
        named(&r, &m.name, None);
        r.on_hover_text(&m.name);
        let high = name.size().y + if matches!(tune, Tune::Gone) { 0.0 } else { about.size().y };
        let top = rect.center().y - high / 2.0;
        let below = top + name.size().y;
        ui.painter().galley(pos2(words.left(), top), name, c.text);
        ui.painter().galley(pos2(words.left(), below), about, c.dim);
        if matches!(tune, Tune::Gone) {
            ui.add(egui::Label::new(RichText::new(w().music_gone).color(c.red)).wrap());
        }
        volume(ui, &(w().for_row)(w().volume, Lane::Music.name()), &mut m.volume, None);
        // Without a microphone, nobody speaks.
        if lanes.iter().any(|l| matches!(l, Lane::Microphone | Lane::Own)) {
            switch(ui, &mut m.quieter, w().music_quieter);
        }
        switch(ui, &mut m.fades, w().music_fades);
    });
    ui.label(dim(w().music_hint));
    if gone {
        edit.music = None;
    }
    ask
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    #[test]
    fn a3_another_file_keeps_the_settings() {
        const S: i64 = 1_000_000_000;
        let cuts = Cuts::new(&[], 20 * S);
        let mut e = Edit::default();
        let new = |n: u32| AddedMusic { file: format!("{n}.wav"), name: format!("{n}.mp3") };
        put(&mut e, new(1), &cuts);
        assert_eq!(e.music, Some(Music { file: "1.wav".into(), name: "1.mp3".into(), ..Music::default() }));
        let m = e.music.as_mut().unwrap();
        (m.volume, m.fades, m.start, m.end) = (0.7, false, Some(2 * S), Some(4 * S));
        let was = m.clone();
        put(&mut e, new(2), &cuts);
        assert_eq!(e.music, Some(Music { file: "2.wav".into(), name: "2.mp3".into(), ..was }));
        // Its place has been cut out.
        put(&mut e, new(3), &Cuts::new(&[Clip::new(5 * S, 20 * S, 1.0)], 20 * S));
        let m = e.music.unwrap();
        assert_eq!((m.start, m.end, m.volume), (None, None, 0.7));
    }

    #[test]
    fn a3_a_length_is_easy_to_read() {
        assert_eq!([14_300_000_000, 59_600_000_000, 185_000_000_000].map(long), ["0:14", "1:00", "3:05"]);
    }
}
