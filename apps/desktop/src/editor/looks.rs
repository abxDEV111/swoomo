//! L13. Looks with a name: keeping them, giving them to a video, and sending
//! them to someone as a file. R20: what new recordings look like.

use super::behind::{Behind, is_back, small_video};
use super::panel::Ask;
use super::thumbs::{Found, What};
use crate::desktop;
use crate::icons::Icon;
use crate::settings::NewLook;
use crate::settings_window::new_look;
use crate::shelf::Shelf;
use crate::theme::{button, colors, cut_off, dim, entry, focus_ring, heading, labelled, medium, named, small_button};
use crate::words::{editor as w, settings, why};
use eframe::egui::{self, Context, Key, Popup, Rect, Sense, Ui, UiBuilder, vec2};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::SystemTime;
use swoomo_control::recordings_folder;
use swoomo_project::{Edit, Look, Voice};

#[derive(Default)]
pub struct Looks {
    /// What was typed for a new one.
    name: String,
    all: Vec<(String, SystemTime)>,
    /// The one that this video has, and how it looked then.
    worn: Option<(String, Edit)>,
    shown: u64,
}

/// What a row of the list can ask for.
enum Hit {
    Use,
    Send,
    Delete,
}

impl Looks {
    /// The list may be another one now.
    pub fn changed(&mut self, shelf: &Shelf) {
        self.all = shelf.all();
    }

    /// Gives the video this look.
    pub fn wear(&mut self, name: &str, edit: &mut Edit, behind: &Behind) -> anyhow::Result<()> {
        behind.shelf.wear(name, edit, &behind.pictures)?;
        self.worn = Some((name.into(), edit.look()));
        Ok(())
    }

    /// `own` is the shape of the recording, and `new` what new ones look like.
    pub fn show(&mut self, ui: &mut Ui, edit: &mut Edit, behind: &mut Behind, own: f32, new: &NewLook) -> Option<Ask> {
        let mut ask = None;
        if is_back(ui.ctx(), &mut self.shown) {
            self.changed(&behind.shelf);
        }
        ui.label(dim(w().looks_hint));
        if self.save(ui, behind) {
            match behind.shelf.keep(&self.name, edit, &behind.pictures) {
                Ok(name) => {
                    self.worn = Some((name, edit.look()));
                    self.name.clear();
                    self.changed(&behind.shelf);
                }
                Err(e) => ask = Some(Ask::Failed(why(&e))),
            }
        }
        if self.all.is_empty() {
            ui.label(dim(w().no_looks));
        }
        let now = edit.look();
        let mut hit = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for (name, time) in &self.all {
                let on = self.worn.as_ref().is_some_and(|(n, e)| n == name && *e == now);
                hit = row(ui, behind, name, *time, own, on).map(|h| (h, name.clone())).or(hit.take());
            }
        });
        match hit {
            Some((Hit::Use, name)) => {
                if let Err(e) = self.wear(&name, edit, behind) {
                    ask = Some(Ask::Failed(why(&e)));
                }
            }
            Some((Hit::Send, name)) => ask = Some(Ask::SendLook(name)),
            Some((Hit::Delete, name)) => ask = Some(Ask::DeleteLook(name)),
            None => {}
        }
        if labelled(ui, Icon::Folder, w().import_look).on_hover_text(w().import_hint).clicked() {
            ask = Some(Ask::OpenLook);
        }
        ui.add_space(2.0);
        heading(ui, settings().new_look);
        if let Some(l) = new_look(ui, new) {
            ask = Some(Ask::NewLook(l));
        }
        ui.label(dim(settings().new_look_about));
        ask
    }

    /// The field for a name, and the button beside it. True once it is given.
    fn save(&mut self, ui: &mut Ui, behind: &Behind) -> bool {
        let there = behind.shelf.has(&self.name);
        let text = if there { w().replace_look } else { w().save_look };
        let long = |t: &str| ui.painter().layout_no_wrap(t.into(), egui::TextStyle::Button.resolve(ui.style()), colors().text).size().x;
        // As wide as the longer one of both, or the field would jump.
        let wide = long(w().replace_look).max(long(w().save_look)) + 2.0 * ui.spacing().button_padding.x;
        ui.horizontal(|ui| {
            let room = ui.available_width() - wide - ui.spacing().item_spacing.x;
            let field = ui.add(egui::TextEdit::singleline(&mut self.name).hint_text(w().look_name).char_limit(Look::NAME).desired_width(room - 20.0).margin(vec2(10.0, 8.0)));
            field.widget_info(|| egui::WidgetInfo { label: Some(w().look_name.into()), ..egui::WidgetInfo::text_edit(true, &self.name, &self.name, w().look_name) });
            let can = Shelf::is_name(&self.name);
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let clicked = ui.add_enabled_ui(can, |ui| button(ui, text)).inner.clicked();
            can && (enter || clicked)
        }).inner
    }
}

/// One look: how a video looks with it, its name, and what else can be done.
fn row(ui: &mut Ui, behind: &mut Behind, name: &str, time: SystemTime, own: f32, on: bool) -> Option<Hit> {
    const HIGH: f32 = 56.0;
    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), HIGH), Sense::click());
    let c = colors();
    if on || b.hovered() {
        ui.painter().rect_filled(r, 9.0, if on { c.lit } else { c.hover });
    }
    let place = Rect::from_min_size(r.min + vec2(6.0, 6.0), vec2(70.0, HIGH - 12.0));
    if let Found::There(t) = behind.thumbs.get(&What::Look(name.into(), time)) {
        let (frame, picture) = (t.edit.frame.clone(), t.picture.clone());
        let shape = t.edit.shape.map_or(own, |(a, b)| a as f32 / b as f32);
        small_video(behind, ui, place, frame.as_ref(), shape, picture);
    }
    let left = place.right() + 10.0;
    let g = cut_off(ui, name, medium(12.5), if on { c.on_lit } else { c.text }, r.right() - 42.0 - left);
    let whole = !g.elided;
    ui.painter().galley(egui::pos2(left, r.center().y - g.size().y / 2.0), g, c.text);
    named(&b, &(w().use_look)(name), Some(on));
    focus_ring(ui, &b, 9);
    let mut hit = b.clicked().then_some(Hit::Use);
    if !whole {
        b.on_hover_text(name);
    }
    let end = Rect::from_min_max(egui::pos2(r.right() - 36.0, r.center().y - 15.0), egui::pos2(r.right() - 6.0, r.center().y + 15.0));
    // Not a scope: the next row would begin right below the button.
    let more = small_button(&mut ui.new_child(UiBuilder::new().max_rect(end).id_salt(("more", name))), Icon::More, &(w().look_menu)(name), 30.0, 17.0);
    Popup::menu(&more).gap(6.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if entry(ui, Icon::Disk, w().export_look, colors().text).clicked() {
            hit = Some(Hit::Send);
        }
        if entry(ui, Icon::Bin, w().delete_look, colors().red).clicked() {
            hit = Some(Hit::Delete);
        }
    });
    hit
}

/// L13. While a look is saved as a file: where it went, or why it did not. None
/// if someone has changed their mind.
#[derive(Default)]
pub struct Sending(Option<Receiver<Result<Option<PathBuf>, String>>>);

/// The first of these that is free: with the plain name, or with a number.
fn free(folder: &Path, name: &str) -> PathBuf {
    let file = |n: usize| folder.join(if n == 1 { format!("{name}.{}", Look::EXTENSION) } else { format!("{name} {n}.{}", Look::EXTENSION) });
    (1..).map(file).find(|f| !f.exists()).unwrap_or_else(|| file(1))
}

/// Without a window for files, it goes beside the videos.
fn beside_videos(name: &str) -> anyhow::Result<PathBuf> {
    let folder = recordings_folder()?;
    std::fs::create_dir_all(&folder)?;
    Ok(free(&folder, name))
}

/// People may take the end of the name away. The window for files has not asked
/// then whether another look may be replaced, so none is.
fn with_end(p: PathBuf) -> PathBuf {
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case(Look::EXTENSION)) {
        return p;
    }
    free(p.parent().unwrap_or(Path::new("")), &p.file_name().unwrap_or_default().to_string_lossy())
}

impl Sending {
    pub fn start(&mut self, shelf: &Shelf, name: String, ctx: &Context) {
        if self.0.is_some() {
            return;
        }
        let (tx, rx) = channel();
        let (shelf, ctx) = (shelf.clone(), ctx.clone());
        std::thread::spawn(move || {
            let start = recordings_folder().ok().filter(|f| f.is_dir());
            let title = w().export_look.trim_end_matches('…');
            let chosen = desktop::save_file(start.as_deref(), title, w().save_look, &format!("{name}.{}", Look::EXTENSION), (w().looks, &[Look::EXTENSION]));
            let done = match chosen {
                Some(None) => Ok(None),
                Some(Some(p)) => Ok(Some(with_end(p))),
                None => beside_videos(&name).map(Some),
            };
            let done = done.and_then(|to| to.map(|to| shelf.send(&name, &to).map(|()| to)).transpose());
            let _ = tx.send(done.map_err(|e| why(&e)));
            ctx.request_repaint();
        });
        self.0 = Some(rx);
    }

    pub fn follow(&mut self) -> Option<Result<PathBuf, String>> {
        let done = match self.0.as_ref()?.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Ok(None),
            Ok(done) => done,
        };
        self.0 = None;
        done.transpose()
    }
}

/// R20. Remembers how the last video looked, whenever someone changes that. A
/// thread does it, because a picture may have to be copied.
pub struct Memory {
    known: (Edit, i32, Voice),
    to: Option<Sender<Edit>>,
    thread: Option<JoinHandle<()>>,
}

impl Memory {
    /// `edit` is how the video looks when it is opened. That alone counts as
    /// nothing, or looking at an old video would change what comes next. `import` is
    /// whether another program made it.
    pub fn start(shelf: Shelf, pictures: &Path, edit: &Edit, import: bool) -> Self {
        let (to, all) = channel::<Edit>();
        let pictures = pictures.to_owned();
        let thread = std::thread::spawn(move || {
            while let Ok(first) = all.recv() {
                let last = all.try_iter().last().unwrap_or(first);
                if let Err(e) = shelf.keep_last(&last, &pictures, import) {
                    eprintln!("new recordings will not look like this video: {e:#}");
                }
            }
        });
        Self { known: Self::what(edit), to: Some(to), thread: Some(thread) }
    }

    fn what(edit: &Edit) -> (Edit, i32, Voice) {
        (edit.look(), edit.camera.delay, edit.sound.voice)
    }

    pub fn follow(&mut self, edit: &Edit) {
        let now = Self::what(edit);
        if now != self.known {
            self.known = now;
            if let Some(to) = &self.to {
                let _ = to.send(edit.clone());
            }
        }
    }

    /// Waits until it is written.
    pub fn finish(&mut self) {
        self.to = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l13_files_keep_their_ending_and_replace_nothing() {
        let dir = tempfile::tempdir().unwrap();
        for (typed, file) in [("My look", "My look.swoomo-look"), ("b.swoomo-look", "b.swoomo-look"), ("v1.2", "v1.2.swoomo-look")] {
            assert_eq!(with_end(dir.path().join(typed)), dir.path().join(file));
        }
        for n in ["My look.swoomo-look", "My look 2.swoomo-look"] {
            std::fs::write(dir.path().join(n), "mine").unwrap();
        }
        assert_eq!(with_end(dir.path().join("My look")), dir.path().join("My look 3.swoomo-look"));
        // Somebody was asked about this one.
        assert_eq!(with_end(dir.path().join("My look.swoomo-look")), dir.path().join("My look.swoomo-look"));
    }

    #[test]
    fn r20_only_a_change_of_the_look_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let (shelf, old) = (Shelf::at(dir.path()), Edit { cursor_size: 3.0, ..Edit::default() });
        let mut memory = Memory::start(shelf.clone(), dir.path(), &old, false);
        // Neither opening it, nor something that is no look.
        memory.follow(&old);
        memory.follow(&Edit { auto_zoom: false, ..old.clone() });
        memory.finish();
        let mut new = Edit::default();
        shelf.wear_last(&mut new, dir.path()).unwrap();
        assert_eq!(new, Edit::default());
        let mut memory = Memory::start(shelf.clone(), dir.path(), &old, false);
        for size in [2.5, 3.5, 4.0] {
            memory.follow(&Edit { cursor_size: size, ..old.clone() });
        }
        memory.finish();
        shelf.wear_last(&mut new, dir.path()).unwrap();
        assert_eq!(new.cursor_size, 4.0);
    }
}
