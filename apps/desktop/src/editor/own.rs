//! E19, L1, L13. Finding a file: a picture of one's own, which is copied into the
//! recording, or a look that someone has sent.

use crate::desktop;
use crate::engine::lock;
use crate::icons::Icon;
use crate::settings_window::{Folders, waiting};
use crate::shelf::Shelf;
use crate::theme::{button, colors, dim, entry, medium, sheet, small_button, title};
use crate::words::{editor as w, why};
use eframe::egui::{self, Label, RichText, ScrollArea};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use swoomo_export::{Added, Movie};
use swoomo_project::Look;

/// What the file is for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Purpose {
    /// E19. A picture in the video.
    Note,
    /// L1. A picture behind the recording.
    Behind,
    /// L13.
    Look,
}

impl Purpose {
    fn kinds(self) -> &'static [&'static str] {
        if self == Self::Look { &[Look::EXTENSION] } else { &["png", "jpg", "jpeg", "webp"] }
    }

    /// The title of the window, its button, and what the files are.
    fn texts(self) -> [&'static str; 3] {
        if self == Self::Look { [w().choose_look, w().open_look, w().looks] } else { [w().choose_picture, w().use_picture, w().picture] }
    }

    /// Of a file that was dropped on the window.
    pub fn of(path: &Path) -> Option<Self> {
        path.extension().is_some_and(|e| e.eq_ignore_ascii_case(Look::EXTENSION)).then_some(Self::Look)
    }
}

/// What came of it.
pub enum Got {
    Picture(Purpose, Added),
    /// The name of the look.
    Look(String),
}

enum Answer {
    Got(Got),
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

/// Where someone looks for a file, and what for.
#[derive(Default)]
pub struct Own(Option<(Purpose, Stage)>);

/// A new thread, because large pictures take a moment.
fn ask(what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context, path: Option<PathBuf>) -> (Purpose, Stage) {
    let (tx, rx) = channel();
    let (movie, ctx) = (movie.clone(), ctx.clone());
    std::thread::spawn(move || {
        let [title, accept, files] = what.texts();
        let chosen = path.map_or_else(|| desktop::choose_file(title, accept, (files, what.kinds())), |p| Some(Some(p)));
        let take = |p: &Path| match what {
            Purpose::Look => Shelf::open().receive(p).map(Got::Look),
            _ => movie.notes().add_picture(p).map(|a| Got::Picture(what, a)),
        };
        let _ = tx.send(match chosen {
            None => Answer::NoWindow,
            Some(None) => Answer::Cancelled,
            Some(Some(p)) => take(&p).map_or_else(|e| Answer::Failed(why(&e)), Answer::Got),
        });
        ctx.request_repaint();
    });
    (what, Stage::Waiting(rx))
}

impl Own {
    pub fn is_open(&self) -> bool {
        matches!(self.0, Some((_, Stage::Here(_))))
    }

    /// Opens the desktop's own window for files, if none is open yet.
    pub fn choose(&mut self, what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context) {
        if self.0.is_none() {
            self.0 = Some(ask(what, movie, ctx, None));
        }
    }

    /// One that was dropped on the window.
    pub fn take(&mut self, what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context, path: PathBuf) {
        if !matches!(self.0, Some((_, Stage::Waiting(_)))) {
            self.0 = Some(ask(what, movie, ctx, Some(path)));
        }
    }

    /// The picture once it is in the project, or the look once it is kept. Or why
    /// that did not work.
    pub fn follow(&mut self, movie: &Arc<Movie>, ctx: &egui::Context) -> Option<Result<Got, (Purpose, String)>> {
        let what = self.0.as_ref()?.0;
        match &self.0.as_ref()?.1 {
            Stage::Waiting(answer) => {
                let answer = match answer.try_recv() {
                    Err(TryRecvError::Empty) => return None,
                    Err(TryRecvError::Disconnected) => Answer::Cancelled,
                    Ok(a) => a,
                };
                self.0 = None;
                match answer {
                    Answer::Got(g) => return Some(Ok(g)),
                    Answer::Failed(why) => return Some(Err((what, why))),
                    Answer::Cancelled => {}
                    Answer::NoWindow => {
                        let home = std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
                        self.0 = Some((what, Stage::Here(Folders::new(home, what.kinds(), ctx))));
                    }
                }
            }
            Stage::Here(here) => {
                let (mut go, mut file) = (None, None);
                let close = egui::Modal::new(egui::Id::unique("own picture")).frame(sheet(ctx)).show(ctx, |ui| list(ui, what, here, &mut go, &mut file));
                if let Some(f) = file {
                    self.0 = Some(ask(what, movie, ctx, Some(f)));
                } else if let Some(to) = go {
                    self.0 = Some((what, Stage::Here(Folders::new(to, what.kinds(), ctx))));
                } else if close.inner || close.should_close() {
                    self.0 = None;
                }
            }
        }
        None
    }
}

/// For desktops without a window for files. True if it can close.
fn list(ui: &mut egui::Ui, what: Purpose, here: &Folders, go: &mut Option<PathBuf>, file: &mut Option<PathBuf>) -> bool {
    ui.set_width(380.0);
    title(ui, what.texts()[0]);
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
                if entry(ui, if what == Purpose::Look { Icon::Palette } else { Icon::Picture }, name, colors().text).clicked() {
                    *file = Some(here.at.join(name));
                }
            }
            if files.is_empty() {
                ui.label(dim(if what == Purpose::Look { w().no_looks_there } else { w().nothing_there }));
            }
        }
    });
    button(ui, w().cancel).clicked()
}
