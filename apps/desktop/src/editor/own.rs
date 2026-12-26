//! E19, L1, L13, A3. Finding a file: a picture or music of one's own, which is
//! copied into the recording, or a look that someone has sent.

use crate::desktop;
use crate::icons::Icon;
use crate::settings_window::{Clicked, Folders};
use crate::shelf::Shelf;
use crate::theme::{button, sheet, title};
use crate::words::{editor as w, why};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use swoomo_export::{Added, AddedMusic, Movie, add_music};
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
    /// A3.
    Music,
}

/// What the files are called that people have their music in.
const MUSIC: [&str; 11] = ["mp3", "wav", "flac", "ogg", "oga", "opus", "m4a", "aac", "aif", "aiff", "mka"];

impl Purpose {
    fn kinds(self) -> &'static [&'static str] {
        match self {
            Self::Look => &[Look::EXTENSION],
            Self::Music => &MUSIC,
            Self::Note | Self::Behind => &["png", "jpg", "jpeg", "webp"],
        }
    }

    /// The title of the window, its button, and what the files are.
    fn texts(self) -> [&'static str; 3] {
        match self {
            Self::Look => [w().choose_look, w().open_look, w().looks],
            Self::Music => [w().choose_music, w().use_music, w().row_music],
            Self::Note | Self::Behind => [w().choose_picture, w().use_picture, w().picture],
        }
    }

    /// Of a file that was dropped on the window.
    pub fn of(path: &Path) -> Option<Self> {
        [Self::Look, Self::Music].into_iter().find(|p| path.extension().is_some_and(|e| p.kinds().iter().any(|k| e.eq_ignore_ascii_case(k))))
    }
}

/// What came of it.
pub enum Got {
    Picture(Purpose, Added),
    /// The name of the look.
    Look(String),
    Music(AddedMusic),
}

enum Answer {
    Got(Got),
    Cancelled,
    /// This desktop has no such window.
    NoWindow,
    Failed(String),
}

enum Stage {
    /// The desktop's own window is open, or the file is being read. Then the flag
    /// is set.
    Waiting(Receiver<Answer>, Arc<AtomicBool>),
    /// In a list here.
    Here(Folders),
}

/// Where someone looks for a file, and what for.
#[derive(Default)]
pub struct Own(Option<(Purpose, Stage)>);

/// A new thread, because large pictures take a moment.
fn ask(what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context, path: Option<PathBuf>) -> (Purpose, Stage) {
    let (tx, rx) = channel();
    let reading = Arc::new(AtomicBool::new(path.is_some()));
    let (movie, ctx, begins) = (movie.clone(), ctx.clone(), reading.clone());
    std::thread::spawn(move || {
        let [title, accept, files] = what.texts();
        let chosen = path.map_or_else(|| desktop::choose_file(title, accept, (files, what.kinds())), |p| Some(Some(p)));
        begins.store(true, Relaxed);
        ctx.request_repaint();
        let take = |p: &Path| match what {
            Purpose::Music => add_music(p, &movie.music(), &mut || true).map(Got::Music),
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
    (what, Stage::Waiting(rx, reading))
}

impl Own {
    pub fn is_open(&self) -> bool {
        matches!(self.0, Some((_, Stage::Here(_))))
    }

    /// A file for this is on its way into the recording.
    pub fn reads(&self, what: Purpose) -> bool {
        matches!(&self.0, Some((w, Stage::Waiting(_, reading))) if *w == what && reading.load(Relaxed))
    }

    /// Opens the desktop's own window for files, if none is open yet.
    pub fn choose(&mut self, what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context) {
        if self.0.is_none() {
            self.0 = Some(ask(what, movie, ctx, None));
        }
    }

    /// One that was dropped on the window.
    pub fn take(&mut self, what: Purpose, movie: &Arc<Movie>, ctx: &egui::Context, path: PathBuf) {
        if !matches!(self.0, Some((_, Stage::Waiting(..)))) {
            self.0 = Some(ask(what, movie, ctx, Some(path)));
        }
    }

    /// The picture once it is in the project, or the look once it is kept. Or why
    /// that did not work.
    pub fn follow(&mut self, movie: &Arc<Movie>, ctx: &egui::Context) -> Option<Result<Got, (Purpose, String)>> {
        let what = self.0.as_ref()?.0;
        match &self.0.as_ref()?.1 {
            Stage::Waiting(answer, _) => {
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
                let mut found = None;
                let close = egui::Modal::new(egui::Id::unique("own picture")).frame(sheet(ctx)).show(ctx, |ui| {
                    ui.set_width(380.0);
                    title(ui, what.texts()[0]);
                    let high = (ui.ctx().content_rect().height() - 260.0).clamp(120.0, 340.0);
                    let (i, nothing) = match what {
                        Purpose::Look => (Icon::Palette, w().no_looks_there),
                        Purpose::Music => (Icon::Music, w().no_music_there),
                        Purpose::Note | Purpose::Behind => (Icon::Picture, w().nothing_there),
                    };
                    found = here.files(ui, i, nothing, high);
                    button(ui, w().cancel).clicked()
                });
                match found {
                    Some(Clicked::File(f)) => self.0 = Some(ask(what, movie, ctx, Some(f))),
                    Some(Clicked::Folder(to)) => self.0 = Some((what, Stage::Here(Folders::new(to, what.kinds(), ctx)))),
                    None if close.inner || close.should_close() => self.0 = None,
                    None => {}
                }
            }
        }
        None
    }
}
