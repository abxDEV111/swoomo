//! U8. Renaming projects and throwing them away, as the window with all projects,
//! the editor and the bar do it.

use crate::theme::{colors, strong};
use crate::words::{projects as w, why};
use eframe::egui::{self, Color32, Key, Margin, Rect, Stroke, TextEdit, Ui, vec2};
use std::path::Path;
use swoomo_export::{No, Trashed, name_of};
use swoomo_project::Project;

/// Why nothing has changed. `name` is the project, and `new` the one it should get.
pub fn why_not(no: &No, name: &str, new: &str) -> String {
    match no {
        No::InUse => (w().in_use)(name),
        No::Taken => (w().taken)(new.trim()),
        No::BadName => w().bad_name.into(),
        No::Failed(e) => (w().failed)(name, &why(e)),
    }
}

pub fn rename(project: &Path, new: &str) -> Result<Project, No> {
    swoomo_export::rename(&Project::open(project)?, new, swoomo_control::cache_folder().ok().as_deref())
}

/// Moves it to the trash. None if there is none: then ask, and call
/// `engine::delete`.
pub fn throw_away(project: &Path) -> Result<Option<Trashed>, No> {
    swoomo_export::throw_away(&Project::open(project)?, swoomo_control::cache_folder().ok().as_deref())
}

/// A name that someone is changing.
pub struct Naming {
    text: String,
    before: String,
    /// The field gets the keyboard, and all of the name is marked.
    begins: bool,
    /// What was wrong. The field stays open then.
    refused: bool,
}

pub enum Said {
    /// Leave it as it was.
    Nothing,
    New(String),
}

impl Naming {
    pub fn new(project: &Path) -> Self {
        let before = name_of(project);
        Self { text: before.clone(), before, begins: true, refused: false }
    }

    /// It was not possible. Whoever pressed Enter gets another try.
    pub fn refuse(&mut self) {
        (self.begins, self.refused) = (true, true);
    }

    /// The field in place of the name. Enter and a click elsewhere take the new
    /// name, and Escape leaves the old one.
    pub fn field(&mut self, ui: &mut Ui, place: Rect, size: f32) -> Option<Said> {
        let c = colors();
        ui.painter().rect(place, 7.0, c.field, Stroke::new(2.0, if self.refused { c.red } else { c.accent }), egui::StrokeKind::Inside);
        let id = ui.scope_id().with("new name");
        // Before the field takes it for itself.
        let cancel = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
        let edit = TextEdit::singleline(&mut self.text).id(id).font(strong(size)).char_limit(200).frame(egui::Frame::NONE.fill(Color32::TRANSPARENT)).margin(Margin::ZERO).align(egui::Align2::LEFT_CENTER).desired_width(f32::INFINITY);
        let r = ui.put(place.shrink2(vec2(8.0, 2.0)), edit);
        let name = w().new_name;
        r.widget_info(|| egui::WidgetInfo { label: Some(name.into()), ..egui::WidgetInfo::text_edit(true, "", &self.text, "") });
        if cancel {
            return Some(Said::Nothing);
        }
        if std::mem::take(&mut self.begins) {
            r.request_focus();
            let mut state = TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(self.text.chars().count()));
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), id);
            return None;
        }
        if r.changed() {
            self.refused = false;
        }
        if !r.lost_focus() {
            return None;
        }
        // Whoever goes elsewhere after a mistake does not want to try again.
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        let new = self.text.trim();
        Some(if new == self.before || self.refused && !enter { Said::Nothing } else { Said::New(new.into()) })
    }
}
