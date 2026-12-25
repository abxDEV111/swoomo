//! R17. Finds a video of this computer, to open it in the editor instead of
//! recording. The bar and the window with all projects have a button for it.

use crate::desktop;
use crate::icons::Icon;
use crate::settings_window::{Clicked, Folders};
use crate::theme::title;
use crate::words::bar as w;
use eframe::egui::{Context, Ui};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use swoomo_control::recordings_folder;

/// How their names end. What is really inside shows when they open.
const ENDS: &[&str] = &["mp4", "mov", "mkv", "webm", "m4v"];

/// Where someone looks for a video.
#[derive(Default)]
pub enum Search {
    #[default]
    No,
    /// In the desktop's own window. The answer is `None` if there is no such
    /// window, and nothing in it if nothing was chosen.
    Desktop(Receiver<Option<Option<PathBuf>>>),
    /// In a list of our own.
    Here(Folders),
}

pub enum Found {
    Video(PathBuf),
    /// This desktop has no window for files.
    NoWindow,
}

impl Search {
    /// Opens the desktop's own window for files, if none is open yet.
    pub fn start(&mut self, ctx: &Context) {
        if matches!(self, Self::Desktop(_)) {
            return;
        }
        let ((tx, rx), ctx) = (channel(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(desktop::choose_file(w().open_video, w().open_it, (w().videos, ENDS)));
            ctx.request_repaint();
        });
        *self = Self::Desktop(rx);
    }

    /// What came of it.
    pub fn follow(&mut self) -> Option<Found> {
        let Self::Desktop(rx) = self else { return None };
        let answer = match rx.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some(None),
            Ok(a) => a,
        };
        *self = Self::No;
        match answer {
            Some(video) => video.map(Found::Video),
            None => Some(Found::NoWindow),
        }
    }

    /// Beside the folder with recordings, where most people keep their videos.
    pub fn here(ctx: &Context) -> Self {
        let home = || std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
        let at = recordings_folder().ok().and_then(|f| f.parent().map(Path::to_owned)).filter(|p| p.is_dir()).unwrap_or_else(home);
        Self::Here(Folders::new(at, ENDS, ctx))
    }

    /// Our own list, at most `high` points high. Returns the video that was chosen.
    pub fn show(&mut self, ui: &mut Ui, high: f32) -> Option<PathBuf> {
        title(ui, w().open_video);
        let Self::Here(here) = self else { return None };
        match here.files(ui, Icon::Video, w().no_videos, (high - 110.0).clamp(100.0, 300.0))? {
            Clicked::File(video) => return Some(video),
            Clicked::Folder(f) => *here = Folders::new(f, ENDS, ui.ctx()),
        }
        None
    }
}
