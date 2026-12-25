//! R17. Finds a video of this computer, to open it in the editor instead of
//! recording.

use crate::app::App;
use crate::bar::Panel;
use crate::desktop;
use crate::engine::Do;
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
    /// In a list above the bar.
    Here(Folders),
}

impl App {
    /// Opens the desktop's own window for files, if none is open yet.
    pub fn find_video(&mut self, ctx: &Context) {
        if matches!(self.search, Search::Desktop(_)) {
            return;
        }
        let ((tx, rx), ctx) = (channel(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(desktop::choose_file(w().open_video, w().open_it, (w().videos, ENDS)));
            ctx.request_repaint();
        });
        self.search = Search::Desktop(rx);
    }

    pub fn follow_search(&mut self, ctx: &Context) {
        let Search::Desktop(rx) = &self.search else { return };
        let answer = match rx.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Some(None),
            Ok(a) => a,
        };
        self.search = Search::No;
        match answer {
            Some(Some(video)) => self.me.ask(Do::OpenVideo(video)),
            Some(None) => {}
            None => self.open(Panel::Videos, ctx),
        }
    }

    /// Beside the folder with recordings, where most people keep their videos.
    pub fn list_videos(&mut self, ctx: &Context) {
        let home = || std::env::var_os("HOME").map_or_else(|| "/".into(), PathBuf::from);
        let at = recordings_folder().ok().and_then(|f| f.parent().map(Path::to_owned)).filter(|p| p.is_dir()).unwrap_or_else(home);
        self.search = Search::Here(Folders::new(at, ENDS, ctx));
    }

    /// For desktops without a window for files.
    pub fn show_videos(&mut self, ui: &mut Ui, high: f32) {
        title(ui, w().open_video);
        let Search::Here(here) = &self.search else { return };
        match here.files(ui, Icon::Video, w().no_videos, (high - 110.0).clamp(100.0, 300.0)) {
            Some(Clicked::File(video)) => {
                self.me.ask(Do::OpenVideo(video));
                self.close();
            }
            Some(Clicked::Folder(f)) => self.search = Search::Here(Folders::new(f, ENDS, ui.ctx())),
            None => {}
        }
    }
}
