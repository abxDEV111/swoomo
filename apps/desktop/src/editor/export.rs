//! The export window: choices, a guess of size and time, and the progress.

use crate::engine::{free_name, lock};
use crate::theme::{ACCENT, DIM, GREEN, Icon, RED, TEXT, dim, heading, icon, primary, segments};
use eframe::egui::{self, RichText, Sense, Ui, Vec2};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_export::{Estimate, Movie, Quality, Settings, estimate, export};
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
    match bytes as f64 / 1e6 {
        mb if mb >= 1000.0 => format!("{:.1} GB", mb / 1000.0),
        mb if mb >= 10.0 => format!("{mb:.0} MB"),
        mb => format!("{mb:.1} MB"),
    }
}

pub fn time_text(seconds: f64) -> String {
    match seconds {
        s if s < 5.0 => "a few seconds".into(),
        s if s < 55.0 => format!("{:.0} seconds", (s / 5.0).ceil() * 5.0),
        s if s < 90.0 => "a minute".into(),
        s => format!("{:.0} minutes", s / 60.0),
    }
}

impl Export {
    pub fn open(&mut self) {
        if matches!(self.stage, Stage::Closed) {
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
                Err(e) => *lock(&result) = Some(Err(format!("{e:#}"))),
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
            let _ = tx.send(r.map(|()| out).map_err(|e| format!("{e:#}")));
        });
        self.stage = match started {
            Ok(_) => Stage::Working(Running { progress, cancel, result, since: Instant::now() }),
            Err(e) => Stage::Failed(e.to_string()),
        };
    }

    pub fn show(&mut self, ctx: &egui::Context, project: &Project, movie: &Arc<Movie>, edit: &Edit) {
        if let Stage::Working(r) = &self.stage {
            ctx.request_repaint_after(Duration::from_millis(100));
            match r.result.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(path)) => self.stage = Stage::Done(path),
                Ok(Err(_)) if r.cancel.load(Relaxed) => self.stage = Stage::Choosing,
                Ok(Err(why)) => self.stage = Stage::Failed(why),
                Err(_) => self.stage = Stage::Failed("the export crashed".into()),
            }
        }
        if !self.is_open() {
            return;
        }
        let frame = egui::Frame::new().fill(crate::theme::PANEL).stroke(egui::Stroke::new(1.0, crate::theme::LINE)).corner_radius(14.0).inner_margin(20.0);
        let modal = egui::Modal::new(egui::Id::unique("export")).frame(frame).show(ctx, |ui| {
            ui.set_width(400.0);
            ui.spacing_mut().item_spacing.y = 10.0;
            match &self.stage {
                Stage::Closed => {}
                Stage::Choosing => self.choose(ui, project, movie, edit),
                Stage::Working(_) => self.working(ui),
                Stage::Done(_) => self.done(ui),
                Stage::Failed(why) => {
                    ui.label(RichText::new("The video could not be saved").size(16.0).strong());
                    ui.add(egui::Label::new(RichText::new(why).color(RED)).wrap());
                    ui.horizontal(|ui| {
                        if primary(ui, "Try again").clicked() {
                            self.stage = Stage::Choosing;
                        }
                        if ui.button("Close").clicked() {
                            self.stage = Stage::Closed;
                        }
                    });
                }
            }
        });
        // Escape or a click beside it. A running export stays.
        if modal.should_close() && !self.is_working() {
            self.close();
        }
    }

    fn choose(&mut self, ui: &mut Ui, project: &Project, movie: &Arc<Movie>, edit: &Edit) {
        ui.label(RichText::new("Export").size(16.0).strong());
        let before = self.settings;
        heading(ui, "SIZE");
        segments(ui, &mut self.settings.lines, &[(Some(720), "720p"), (Some(1080), "1080p"), (Some(2160), "4K"), (None, "Original")]);
        heading(ui, "FRAMES PER SECOND");
        segments(ui, &mut self.settings.fps, &[(24, "24"), (30, "30"), (60, "60")]);
        heading(ui, "QUALITY");
        segments(ui, &mut self.settings.quality, &[(Quality::High, "High"), (Quality::Medium, "Medium"), (Quality::Small, "Small file")]);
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
        let (w, h) = movie.size(edit, self.settings.lines);
        let known = self.guess.as_ref().filter(|g| g.settings == self.settings).and_then(|g| lock(&g.result).clone());
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.set_height(20.0);
            ui.label(dim(format!("{w} × {h}")));
            match known {
                Some(Ok(e)) => drop(ui.label(format!("About {}, ready in {}", size_text(e.bytes), time_text(e.seconds)))),
                Some(Err(why)) => drop(ui.label(RichText::new(why).color(RED))),
                None => {
                    ui.add(egui::Spinner::new().size(12.0).color(DIM));
                    ui.label(dim("Measuring size and time…"));
                }
            }
        });
        ui.horizontal(|ui| {
            if primary(ui, "Export MP4").clicked() {
                self.start(project, edit);
            }
            if ui.button("Cancel").clicked() {
                self.close();
            }
        });
    }

    fn working(&mut self, ui: &mut Ui) {
        let Stage::Working(r) = &self.stage else { return };
        let part = r.progress.load(Relaxed) as f32 / 10_000.0;
        ui.label(RichText::new("Exporting").size(16.0).strong());
        ui.add(egui::ProgressBar::new(part).fill(ACCENT).text(RichText::new(format!("{:.0}%", part * 100.0)).color(TEXT)));
        let gone = r.since.elapsed().as_secs_f64();
        ui.horizontal(|ui| {
            if ui.button("Cancel").clicked() {
                r.cancel.store(true, Relaxed);
            }
            ui.label(dim(if part > 0.03 && gone > 2.0 { format!("Ready in {}", time_text(gone / f64::from(part) * f64::from(1.0 - part))) } else { "Starting…".into() }));
        });
    }

    fn done(&mut self, ui: &mut Ui) {
        let Stage::Done(path) = &self.stage else { return };
        let path = path.clone();
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, GREEN.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, GREEN);
            ui.label(RichText::new("Your video is ready").size(16.0).strong());
        });
        let size = std::fs::metadata(&path).map_or(String::new(), |m| format!(" ({})", size_text(m.len())));
        ui.add(egui::Label::new(dim(format!("{}{size}", path.display()))).wrap());
        ui.horizontal(|ui| {
            if primary(ui, "Play the video").clicked() {
                let _ = crate::desktop::open(&path);
            }
            if ui.button("Open folder").clicked()
                && let Some(p) = path.parent()
            {
                let _ = crate::desktop::open(p);
            }
            if ui.button("Back to editing").clicked() {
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
