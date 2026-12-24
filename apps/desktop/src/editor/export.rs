//! The export window: choices, a guess of size and time, and the progress.

use crate::engine::{free_name, lock};
use crate::icons::{Icon, icon};
use crate::theme::{button, colors, dim, heading, primary, segments, sheet, title};
use crate::words::{editor as w, numbers, why};
use eframe::egui::{self, RichText, ScrollArea, Sense, Ui, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_export::{Estimate, Missing, Movie, Quality, Settings, estimate, export};
use swoomo_project::{Edit, Project};

struct Running {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
    result: Receiver<Result<PathBuf, String>>,
    since: Instant,
}

struct Guess {
    settings: Settings,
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
    settings: Settings,
    guess: Option<Guess>,
    /// Samples begin once the choices have been left alone for a moment.
    changed: Option<Instant>,
    /// E18. What this computer does not have for the texts and pictures.
    missing: Vec<Missing>,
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

    fn start_guess(&mut self, movie: &Arc<Movie>, edit: &Edit, ctx: &egui::Context) {
        self.stop_guess();
        let g = Guess { settings: self.settings, cancel: Arc::default(), result: Arc::default() };
        let (movie, edit, settings) = (movie.clone(), edit.clone(), self.settings);
        let (cancel, result, ctx) = (g.cancel.clone(), g.result.clone(), ctx.clone());
        let _ = std::thread::Builder::new().name("estimate".into()).spawn(move || {
            match estimate(&movie, &edit, &settings, &|| !cancel.load(Relaxed)) {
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
        let (project, edit, settings, out) = (project.clone(), edit.clone(), self.settings, free_name(project.dir()));
        let started = std::thread::Builder::new().name("export".into()).spawn(move || {
            let r = export(&project, &edit, &settings, &out, |v| {
                p.store((v * 10_000.0) as u32, Relaxed);
                !c.load(Relaxed)
            });
            let _ = tx.send(r.map(|()| out).map_err(|e| why(&e)));
        });
        self.stage = match started {
            Ok(_) => Stage::Working(Running { progress, cancel, result, since: Instant::now() }),
            Err(e) => Stage::Failed(why(&e.into())),
        };
    }

    /// `hidden` are the names of the rows that will be missing.
    pub fn show(&mut self, ctx: &egui::Context, project: &Project, movie: &Arc<Movie>, edit: &Edit, hidden: &[String]) {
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
            return;
        }
        let room = ctx.content_rect().height() - 80.0;
        let modal = egui::Modal::new(egui::Id::unique("export")).frame(sheet(ctx)).show(ctx, |ui| {
            ui.set_width(400.0);
            // A dialog keeps the height it had, and would never grow again.
            ui.set_max_height(room);
            ui.spacing_mut().item_spacing.y = 10.0;
            ScrollArea::vertical().max_height(room).show(ui, |ui| match &self.stage {
                Stage::Closed => {}
                Stage::Choosing => self.choose(ui, project, movie, edit, hidden),
                Stage::Working(_) => self.working(ui),
                Stage::Done(_) => self.done(ui),
                Stage::Failed(why) => {
                    title(ui, w().export_failed);
                    ui.add(egui::Label::new(RichText::new(why).color(colors().red)).wrap());
                    ui.horizontal(|ui| {
                        if primary(ui, w().try_again).clicked() {
                            self.stage = Stage::Choosing;
                        } else if button(ui, w().close).clicked() {
                            self.stage = Stage::Closed;
                        }
                    });
                }
            });
        });
        // Escape or a click beside it. A running export stays.
        if modal.should_close() && !self.is_working() {
            self.close();
        }
    }

    fn choose(&mut self, ui: &mut Ui, project: &Project, movie: &Arc<Movie>, edit: &Edit, hidden: &[String]) {
        title(ui, w().export);
        let before = self.settings;
        heading(ui, w().lines);
        segments(ui, &mut self.settings.lines, &[(Some(720), "720p"), (Some(1080), "1080p"), (Some(2160), "4K"), (None, w().original_size)]);
        heading(ui, w().fps);
        segments(ui, &mut self.settings.fps, &[(24, "24"), (30, "30"), (60, "60")]);
        heading(ui, w().quality);
        segments(ui, &mut self.settings.quality, &[(Quality::High, w().high), (Quality::Medium, w().quality_medium), (Quality::Small, w().small_file)]);
        if self.settings != before {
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
        let (width, height) = movie.size(edit, self.settings.lines);
        let known = self.guess.as_ref().filter(|g| g.settings == self.settings).and_then(|g| lock(&g.result).clone());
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
        if !hidden.is_empty() {
            // Nobody should find out only in the finished video.
            let say = if hidden.len() == 1 { w().left_out } else { w().left_out_several };
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                icon(ui.painter(), Icon::EyeOff, r.center(), 16.0, colors().yellow);
                ui.add(egui::Label::new(RichText::new(say(&numbers().list(hidden))).size(12.0).color(colors().yellow)).wrap());
            });
        }
        for m in &self.missing {
            let text = match m {
                Missing::Font(name) => (w().export_font)(name),
                Missing::Letters(words) => (w().export_letters)(&words.chars().take(40).collect::<String>()),
                Missing::Picture(_) => w().export_picture.into(),
            };
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(colors().yellow)).wrap());
        }
        if edit.rows.items.hidden && edit.items.iter().any(|i| i.kind.hides()) {
            ui.label(RichText::new(w().uncovered).size(12.0).color(colors().red));
        }
        ui.horizontal(|ui| {
            if primary(ui, w().export_mp4).clicked() {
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
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_sized([40.0, 20.0], egui::Label::new(dim(numbers().percent(part))));
                ui.add(egui::ProgressBar::new(part).desired_height(8.0).fill(colors().accent));
            });
        });
        let gone = r.since.elapsed().as_secs_f64();
        ui.horizontal(|ui| {
            if button(ui, w().cancel).clicked() {
                r.cancel.store(true, Relaxed);
            }
            ui.label(dim(if part > 0.03 && gone > 2.0 { (w().ready_in)(&time_text(gone / f64::from(part) * f64::from(1.0 - part))) } else { w().starting.into() }));
        });
    }

    fn done(&mut self, ui: &mut Ui) {
        let Stage::Done(path) = &self.stage else { return };
        let path = path.clone();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, colors().green.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, colors().green);
            title(ui, w().ready);
        });
        let size = std::fs::metadata(&path).map_or(String::new(), |m| format!(" ({})", size_text(m.len())));
        ui.add(egui::Label::new(dim(format!("{}{size}", path.display()))).wrap());
        // Three buttons can need two lines in some languages.
        ui.horizontal_wrapped(|ui| {
            if primary(ui, w().play_video).clicked() {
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
