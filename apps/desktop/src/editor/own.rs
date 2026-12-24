//! E19. Finding a picture of one's own, and copying it into the recording.

use crate::desktop;
use crate::engine::lock;
use crate::icons::Icon;
use crate::settings_window::{Folders, waiting};
use crate::theme::{button, colors, dim, entry, medium, sheet, small_button, title};
use crate::words::editor as w;
use eframe::egui::{self, Label, RichText, ScrollArea};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use swoomo_export::{Added, Movie};

const KINDS: &[&str] = &["png", "jpg", "jpeg", "webp"];

enum Answer {
    Added(Added),
    Cancelled,
    /// This desktop has no such window.
    NoWindow,
    Failed(String),
}

enum Stage {
    /// The desktop's own window is open, or the picture is copied.
    Waiting(Receiver<Answer>),
    /// In a list here.
    Here(Folders),
}

/// Where someone looks for a picture.
#[derive(Default)]
pub struct Own(Option<Stage>);

/// A new thread, because large pictures take a moment.
fn ask(movie: &Arc<Movie>, ctx: &egui::Context, path: Option<PathBuf>) -> Stage {
    let (tx, rx) = channel();
    let (movie, ctx) = (movie.clone(), ctx.clone());
    std::thread::spawn(move || {
        let chosen = path.map_or_else(|| desktop::choose_file(w().choose_picture, w().use_picture, (w().picture, KINDS)), |p| Some(Some(p)));
        let _ = tx.send(match chosen {
            None => Answer::NoWindow,
            Some(None) => Answer::Cancelled,
            Some(Some(p)) => movie.notes().add_picture(&p).map_or_else(|e| Answer::Failed(format!("{e:#}")), Answer::Added),
        });
        ctx.request_repaint();
    });
    Stage::Waiting(rx)
}

impl Own {
    pub fn is_open(&self) -> bool {
        matches!(self.0, Some(Stage::Here(_)))
    }

    /// Opens the desktop's own window for files, if none is open yet.
    pub fn choose(&mut self, movie: &Arc<Movie>, ctx: &egui::Context) {
        if self.0.is_none() {
            self.0 = Some(ask(movie, ctx, None));
        }
    }

    /// One that was dropped on the window.
    pub fn take(&mut self, movie: &Arc<Movie>, ctx: &egui::Context, path: PathBuf) {
        if !matches!(self.0, Some(Stage::Waiting(_))) {
            self.0 = Some(ask(movie, ctx, Some(path)));
        }
    }

    /// The picture once it is in the project, or why that did not work.
    pub fn follow(&mut self, movie: &Arc<Movie>, ctx: &egui::Context) -> Option<Result<Added, String>> {
        match self.0.as_ref()? {
            Stage::Waiting(answer) => {
                let answer = match answer.try_recv() {
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => Answer::Cancelled,
                    Ok(a) => a,
                };
                self.0 = None;
                match answer {
                    Answer::Added(a) => return Some(Ok(a)),
                    Answer::Failed(why) => return Some(Err(why)),
                    Answer::Cancelled => {}
                    Answer::NoWindow => {
                        let home = std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
                        self.0 = Some(Stage::Here(Folders::new(home, KINDS, ctx)));
                    }
                }
            }
            Stage::Here(here) => {
                let (mut go, mut file) = (None, None);
                let close = egui::Modal::new(egui::Id::unique("own picture")).frame(sheet(ctx)).show(ctx, |ui| list(ui, here, &mut go, &mut file));
                if let Some(f) = file {
                    self.0 = Some(ask(movie, ctx, Some(f)));
                } else if let Some(to) = go {
                    self.0 = Some(Stage::Here(Folders::new(to, KINDS, ctx)));
                } else if close.inner || close.should_close() {
                    self.0 = None;
                }
            }
        }
        None
    }
}

/// For desktops without a window for files. True if it can close.
fn list(ui: &mut egui::Ui, here: &Folders, go: &mut Option<PathBuf>, file: &mut Option<PathBuf>) -> bool {
    ui.set_width(380.0);
    title(ui, w().choose_picture);
    let up = here.at.parent().map(Path::to_owned);
    ui.horizontal(|ui| {
        ui.add_enabled_ui(up.is_some(), |ui| {
            if small_button(ui, Icon::Back, w().folder_up, 32.0, 18.0).clicked() {
                *go = up;
            }
        });
        ui.add(Label::new(RichText::new(here.at.display().to_string()).font(medium(12.5))).truncate());
    });
    let high = (ui.ctx().content_rect().height() - 260.0).clamp(120.0, 340.0);
    ScrollArea::vertical().max_height(high).min_scrolled_height(high).auto_shrink([false, true]).show(ui, |ui| match &*lock(&here.inside) {
        None => waiting(ui, w().looking),
        Some((folders, files)) => {
            ui.spacing_mut().item_spacing.y = 1.0;
            for name in folders {
                if entry(ui, Icon::Folder, name, colors().text).clicked() {
                    *go = Some(here.at.join(name));
                }
            }
            for name in files {
                if entry(ui, Icon::Picture, name, colors().text).clicked() {
                    *file = Some(here.at.join(name));
                }
            }
            if files.is_empty() {
                ui.label(dim(w().nothing_there));
            }
        }
    });
    button(ui, w().cancel).clicked()
}
