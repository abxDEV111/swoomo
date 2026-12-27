//! X1, X2. The export window: an MP4 or a GIF, choices, a guess of size and time,
//! and the progress.

use crate::engine::{free_name, lock};
use crate::icons::{Icon, icon};
use crate::theme::{button, colors, dim, dropdown, primary, quiet, sheet, title};
use crate::words::{editor as w, numbers, settings, why};
use eframe::egui::{self, Align, FontId, Layout, RichText, ScrollArea, Sense, Ui, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_export::{Estimate, GifQuality, GifSettings, Missing, Movie, Quality, Settings, estimate, estimate_gif, export, export_gif, takes_there};
use swoomo_project::{Edit, Project};

struct Running {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<PathBuf, String>>,
    since: Instant,
}

/// What the video becomes.
#[derive(Clone, Copy, PartialEq, Default)]
enum Format {
    #[default]
    Mp4,
    Gif,
}

/// The same with its settings.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Mp4(Settings),
    Gif(GifSettings),
}

/// A larger GIF is hard to send, and loads slowly.
const LARGE: u64 = 50_000_000;
/// The row with the buttons below the choices, and the gap above it.
const DECIDE: f32 = 46.0;

/// A row of buttons at the right side. The first one is the outermost, and the
/// first one for the keyboard. In some languages they need two lines.
fn decisions<R>(ui: &mut Ui, inside: impl FnOnce(&mut Ui) -> R) -> R {
    let row = Vec2::new(ui.available_width(), 32.0);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center).with_main_wrap(true), inside).inner
}

/// Choices that need no explanation.
fn plain<T: Copy>(all: &[(T, &'static str)]) -> Vec<(T, &'static str, String)> {
    all.iter().map(|(v, name)| (*v, *name, String::new())).collect()
}

struct Guess {
    what: What,
    cancel: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<Estimate, String>>>>,
}

#[derive(Default)]
enum Stage {
    #[default]
    Closed,
    Choosing,
    Working(Running),
    Done(PathBuf),
    Failed(String),
}

#[derive(Default)]
pub struct Export {
    stage: Stage,
    format: Format,
    settings: Settings,
    gif: GifSettings,
    guess: Option<Guess>,
    /// Samples begin once the choices have been left alone for a moment.
    changed: Option<Instant>,
    /// E18. What this computer does not have for the texts and pictures.
    missing: Vec<Missing>,
    /// A3. So is the music.
    silent: bool,
    /// A8. And a voice that was recorded afterwards.
    voiceless: bool,
}

impl Drop for Export {
    fn drop(&mut self) {
        self.stop_guess();
        if let Stage::Working(r) = &self.stage {
            r.cancel.store(true, Relaxed);
        }
    }
}

pub fn size_text(bytes: u64) -> String {
    let (n, b) = (numbers(), bytes as f64);
    if b >= 1e9 { n.gigabytes(b, 1) } else { n.megabytes(b, usize::from(b < 1e7)) }
}

pub fn time_text(seconds: f64) -> String {
    match seconds {
        s if s < 5.0 => w().few_seconds.into(),
        s if s < 55.0 => (w().seconds)((s / 5.0).ceil() as u32 * 5),
        s if s < 90.0 => w().a_minute.into(),
        s => (w().minutes)((s / 60.0).round() as u32),
    }
}

impl Export {
    pub fn open(&mut self, movie: &Movie, edit: &Edit) {
        if matches!(self.stage, Stage::Closed) {
            self.missing = movie.notes().missing(edit);
            self.silent = edit.music.as_ref().is_some_and(|m| !edit.rows.music.hidden && !movie.music().join(&m.file).is_file());
            self.voiceless = !edit.rows.microphone.hidden && takes_there(movie, edit).len() < edit.takes.len();
            self.stage = Stage::Choosing;
            self.changed = Some(Instant::now());
        }
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.stage, Stage::Closed)
    }

    pub fn is_working(&self) -> bool {
        matches!(self.stage, Stage::Working(_))
    }

    fn stop_guess(&mut self) {
        if let Some(g) = self.guess.take() {
            g.cancel.store(true, Relaxed);
        }
    }

    fn close(&mut self) {
        self.stop_guess();
        self.stage = Stage::Closed;
    }

    fn what(&self) -> What {
        match self.format {
            Format::Mp4 => What::Mp4(self.settings),
            Format::Gif => What::Gif(self.gif),
        }
    }

    fn start_guess(&mut self, movie: &Arc<Movie>, edit: &Edit, ctx: &egui::Context) {
        self.stop_guess();
        let what = self.what();
        let g = Guess { what, cancel: Arc::default(), result: Arc::default() };
        let (movie, edit) = (movie.clone(), edit.clone());
        let (cancel, result, ctx) = (g.cancel.clone(), g.result.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("estimate".into()).spawn(move || {
            let go_on = || !cancel.load(Relaxed);
            let guess = match what {
                What::Mp4(s) => estimate(&movie, &edit, &s, &go_on),
                What::Gif(s) => estimate_gif(&movie, &edit, &s, &go_on),
            };
            match guess {
                Ok(Some(e)) => *lock(&result) = Some(Ok(e)),
                Ok(None) => {}
                Err(e) => *lock(&result) = Some(Err(why(&e))),
            }
            ctx.request_repaint();
        });
        self.guess = Some(g);
    }

    fn start(&mut self, project: &Project, edit: &Edit) {
        self.stop_guess();
        let (progress, cancel, (tx, result)) = (Arc::new(AtomicU32::new(0)), Arc::new(AtomicBool::new(false)), channel());
        let (p, c) = (progress.clone(), cancel.clone());
        let (project, edit, what) = (project.clone(), edit.clone(), self.what());
        let out = free_name(project.dir(), if self.format == Format::Gif { "gif" } else { "mp4" });
        let started = std::thread::Builder::new().name("export".into()).spawn(move || {
            let progress = |v| {
                p.store((v * 10_000.0) as u32, Relaxed);
                !c.load(Relaxed)
            };
            let r = match what {
                What::Mp4(s) => export(&project, &edit, &s, &out, progress),
                What::Gif(s) => export_gif(&project, &edit, &s, &out, progress),
            };
            let _ = tx.send(r.map(|()| out).map_err(|e| why(&e)));
        });
        self.stage = match started {
            Ok(_) => Stage::Working(Running { progress, cancel, result, since: Instant::now() }),
            Err(e) => Stage::Failed(why(&e.into())),
        };
    }

    /// `missing` are the names of the rows that are hidden, and of those that are
    /// muted. Returns whether somebody wants to report what went wrong.
    pub fn show(&mut self, ctx: &egui::Context, project: &Project, movie: &Arc<Movie>, edit: &Edit, missing: [&[String]; 2]) -> bool {
        let mut report = false;
        if let Stage::Working(r) = &self.stage {
            ctx.request_repaint_after(Duration::from_millis(100));
            match r.result.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(path)) => self.stage = Stage::Done(path),
                Ok(Err(_)) if r.cancel.load(Relaxed) => self.stage = Stage::Choosing,
                Ok(Err(why)) => self.stage = Stage::Failed(why),
                Err(_) => self.stage = Stage::Failed(w().export_crashed.into()),
            }
        }
        if !self.is_open() {
            return false;
        }
        let room = ctx.content_rect().height() - 80.0;
        let modal = egui::Modal::new(egui::Id::unique("export")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(400.0);
            // A dialog keeps the height it had, and would never grow again.
            ui.set_max_height(room);
            ui.spacing_mut().item_spacing.y = 10.0;
            // In a small window the choices scroll, but never the button that
            // everybody looks for.
            let choosing = matches!(self.stage, Stage::Choosing);
            let choices = if choosing { room - DECIDE } else { room };
            ScrollArea::vertical().max_height(choices).show(ui, |ui| match &self.stage {
                Stage::Closed => {}
                Stage::Choosing => self.choose(ui, movie, edit, missing),
                Stage::Working(_) => self.working(ui),
                Stage::Done(_) => self.done(ui),
                Stage::Failed(why) => {
                    title(ui, w().export_failed);
                    ui.add(egui::Label::new(RichText::new(why).color(colors().red)).wrap());
                    decisions(ui, |ui| {
                        if primary(ui, w().try_again).clicked() {
                            self.stage = Stage::Choosing;
                        } else if button(ui, w().close).clicked() {
                            self.stage = Stage::Closed;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| report = quiet(ui, settings().report).clicked());
                    });
                    if report {
                        self.stage = Stage::Closed;
                    }
                }
            });
            if choosing {
                self.decide(ui, project, edit);
            }
        });
        // Escape or a click beside it. A running export stays.
        if modal.should_close() && !self.is_working() {
            self.close();
        }
        report
    }

    fn choose(&mut self, ui: &mut Ui, movie: &Arc<Movie>, edit: &Edit, [hidden, muted]: [&[String]; 2]) {
        title(ui, w().export);
        let (before, s, g) = (self.what(), &mut self.settings, &mut self.gif);
        // The names get the room that the longest one needs, so nothing moves when
        // the format changes.
        let names = [w().format, w().lines, w().fps, w().quality, w().plays];
        let longest = names.map(|n| ui.painter().layout_no_wrap(n.into(), FontId::proportional(12.5), colors().text).size().x).into_iter().fold(0.0, f32::max);
        let wide = (ui.available_width() - longest - 20.0).clamp(150.0, 250.0);
        let pixels = |lines| {
            let (w, h) = movie.size(edit, lines);
            format!("{w} × {h}")
        };
        dropdown(ui, w().format, wide, &mut self.format, &plain(&[(Format::Mp4, w().video_mp4), (Format::Gif, "GIF")]));
        let gif = self.format == Format::Gif;
        if gif {
            dropdown(ui, w().lines, wide, &mut g.lines, &[(480, "480p"), (720, "720p"), (1080, "1080p")].map(|(l, n)| (l, n, pixels(Some(l)))));
            dropdown(ui, w().fps, wide, &mut g.fps, &plain(&[(10, "10"), (15, "15"), (20, "20"), (30, "30")]));
            dropdown(ui, w().quality, wide, &mut g.quality, &plain(&[(GifQuality::Balanced, w().balanced), (GifQuality::High, w().high)]));
            dropdown(ui, w().plays, wide, &mut g.plays, &plain(&[(None, w().for_ever), (Some(1), "1×"), (Some(2), "2×"), (Some(3), "3×"), (Some(5), "5×")]));
        } else {
            dropdown(ui, w().lines, wide, &mut s.lines, &[(Some(720), "720p"), (Some(1080), "1080p"), (Some(2160), "4K"), (None, w().original_size)].map(|(l, n)| (l, n, pixels(l))));
            dropdown(ui, w().fps, wide, &mut s.fps, &plain(&[(24, "24"), (30, "30"), (60, "60")]));
            dropdown(ui, w().quality, wide, &mut s.quality, &plain(&[(Quality::High, w().high), (Quality::Medium, w().quality_medium), (Quality::Small, w().small_file)]));
        }
        if self.what() != before {
            self.stop_guess();
            self.changed = Some(Instant::now());
        }
        let rest = Duration::from_millis(350);
        if let Some(t) = self.changed {
            if t.elapsed() < rest {
                ui.ctx().request_repaint_after(rest);
            } else {
                self.changed = None;
                self.start_guess(movie, edit, ui.ctx());
            }
        }
        let (width, height) = movie.size(edit, if gif { Some(self.gif.lines) } else { self.settings.lines });
        let known = self.guess.as_ref().filter(|g| g.what == self.what()).and_then(|g| lock(&g.result).clone());
        let large = gif && matches!(&known, Some(Ok(e)) if e.bytes > LARGE);
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.set_height(20.0);
            ui.label(dim(format!("{width} × {height}")));
            match known {
                Some(Ok(e)) => drop(ui.label((w().about)(&size_text(e.bytes), &time_text(e.seconds)))),
                Some(Err(why)) => drop(ui.add(egui::Label::new(RichText::new(why).color(colors().red)).wrap())),
                None => {
                    ui.add(egui::Spinner::new().size(12.0).color(colors().dim));
                    ui.label(dim(w().measuring));
                }
            }
        });
        if gif {
            ui.label(dim(w().gif_hint));
        }
        let warn = |ui: &mut Ui, i, text: &str| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                icon(ui.painter(), i, r.center(), 16.0, colors().yellow);
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors().yellow)).wrap());
            });
        };
        if large {
            warn(ui, Icon::Info, w().gif_large);
        }
        // Nobody should find out only in the finished video.
        if !hidden.is_empty() {
            let say = if hidden.len() == 1 { w().left_out } else { w().left_out_several };
            warn(ui, Icon::EyeOff, &say(&numbers().list(hidden)));
        }
        if !muted.is_empty() && !gif {
            warn(ui, Icon::SpeakerOff, &(w().silent)(&numbers().list(muted)));
        }
        for m in &self.missing {
            let text = match m {
                Missing::Font(name) => (w().export_font)(name),
                Missing::Letters(words) => (w().export_letters)(&words.chars().take(40).collect::<String>()),
                Missing::Picture(_) => w().export_picture.into(),
            };
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors().yellow)).wrap());
        }
        if self.silent && !gif {
            ui.add(egui::Label::new(RichText::new(w().export_music).size(12.0).color(colors().yellow)).wrap());
        }
        if self.voiceless && !gif {
            ui.add(egui::Label::new(RichText::new(w().export_voice).size(12.0).color(colors().yellow)).wrap());
        }
        if edit.rows.items.hidden && edit.items.iter().any(|i| i.kind.hides()) {
            ui.label(RichText::new(w().uncovered).size(12.0).color(colors().red));
        }
    }

    fn decide(&mut self, ui: &mut Ui, project: &Project, edit: &Edit) {
        decisions(ui, |ui| {
            if primary(ui, if self.format == Format::Gif { w().export_gif } else { w().export_mp4 }).clicked() {
                self.start(project, edit);
            } else if button(ui, w().cancel).clicked() {
                self.close();
            }
        });
    }

    fn working(&mut self, ui: &mut Ui) {
        let Stage::Working(r) = &self.stage else { return };
        let part = r.progress.load(Relaxed) as f32 / 10_000.0;
        title(ui, w().exporting);
        // Beside the line: on its orange, no colour is easy to read.
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_sized([40.0, 20.0], egui::Label::new(dim(numbers().percent(part))));
                ui.add(egui::ProgressBar::new(part).desired_height(8.0).fill(colors().accent));
            });
        });
        let gone = r.since.elapsed().as_secs_f64();
        let when = if part > 0.03 && gone > 2.0 { (w().ready_in)(&time_text(gone / f64::from(part) * f64::from(1.0 - part))) } else { w().starting.into() };
        decisions(ui, |ui| {
            if button(ui, w().cancel).clicked() {
                r.cancel.store(true, Relaxed);
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(dim(when)).wrap()));
        });
    }

    fn done(&mut self, ui: &mut Ui) {
        let Stage::Done(path) = &self.stage else { return };
        let path = path.clone();
        let gif = path.extension().is_some_and(|e| e == "gif");
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, colors().green.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, colors().green);
            title(ui, if gif { w().gif_ready } else { w().ready });
        });
        let size = std::fs::metadata(&path).map_or(String::new(), |m| format!(" ({})", size_text(m.len())));
        ui.add(egui::Label::new(dim(format!("{}{size}", path.display()))).wrap());
        decisions(ui, |ui| {
            if primary(ui, if gif { w().open_gif } else { w().play_video }).clicked() {
                let _ = crate::desktop::open(&path);
            }
            if button(ui, w().open_folder).clicked()
                && let Some(p) = path.parent()
            {
                let _ = crate::desktop::open(p);
            }
            if button(ui, w().back_to_editing).clicked() {
                self.stage = Stage::Closed;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_times_are_easy_to_read() {
        assert_eq!([1_240_000, 34_600_000, 2_340_000_000].map(size_text), ["1.2 MB", "35 MB", "2.3 GB"]);
        assert_eq!([2.0, 31.0, 70.0, 200.0].map(time_text), ["a few seconds", "35 seconds", "a minute", "3 minutes"]);
    }
}
