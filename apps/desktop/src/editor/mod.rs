//! The editor: one window for one recording, in a process of its own.

mod export;
mod panel;
mod play;
mod preview;
mod timeline;

use crate::theme::{self, ACCENT, BG, Icon, PANEL, RED, YELLOW, dim, icon_button, primary};
use eframe::egui::{self, Color32, Key, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use export::Export;
use panel::Panel;
use play::Transport;
use preview::{Preview, Screen, Want};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use swoomo_export::Movie;
use swoomo_project::{Edit, Project};
use timeline::{Moved, Timeline, clock};

pub const SIZE: Vec2 = vec2(1280.0, 820.0);
pub const LEAST_SIZE: Vec2 = vec2(860.0, 560.0);
const PANEL_WIDTH: f32 = 316.0;
/// Pictures are asked for this much ahead, at most.
const MOST_AHEAD: i64 = 250_000_000;
/// Settings are saved once they have been left alone for this long.
const SAVE: Duration = Duration::from_millis(300);

/// What exists once the recording is open.
struct Open {
    movie: Arc<Movie>,
    transport: Transport,
    panel: Panel,
}

pub struct Editor {
    project: Project,
    edit: Edit,
    /// The same without the trim, which changes no picture.
    look: Arc<Edit>,
    preview: Preview,
    screen: Screen,
    open: Option<Open>,
    export: Export,
    /// Size to draw in, and since when the window has wanted another one.
    size: Option<(u32, u32)>,
    resized: Option<Instant>,
    /// How long a picture takes from asking to showing, as measured lately.
    ahead: i64,
    /// The picture on the screen.
    shown: u64,
    /// Goes on after the timeline is let go.
    resume: bool,
    changed: Option<Instant>,
    message: Option<String>,
    /// Asks before deleting.
    deleting: bool,
    stats: Option<Stats>,
}

/// Counts pictures for tests, with SWOOMO_STATS set.
struct Stats {
    since: Instant,
    last: u64,
    frames: u32,
    longest: Duration,
    at: Instant,
}

impl Stats {
    fn count(&mut self, number: u64, ahead: i64) {
        if number != self.last {
            self.longest = self.longest.max(self.at.elapsed());
            (self.last, self.at) = (number, Instant::now());
            self.frames += 1;
        }
        if self.since.elapsed() >= Duration::from_secs(1) {
            println!("preview: {:.1} pictures a second, longest wait {:.0} ms, asked {} ms ahead", self.frames as f32 / self.since.elapsed().as_secs_f32(), self.longest.as_secs_f32() * 1000.0, ahead / 1_000_000);
            (self.since, self.frames, self.longest) = (Instant::now(), 0, Duration::ZERO);
        }
    }
}

fn without_trim(e: &Edit) -> Edit {
    Edit { trim: None, ..e.clone() }
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext, path: &Path) -> anyhow::Result<Self> {
        theme::style(&cc.egui_ctx);
        let project = Project::open(path)?;
        // Broken settings must not lock anyone out of a recording.
        let (edit, message) = match project.load_edit() {
            Ok(e) => (e, None),
            Err(e) => (Edit::default(), Some(format!("Your settings for this recording could not be read, so these are the usual ones. {e:#}"))),
        };
        let card = cc.wgpu_render_state.as_ref().map(|g| (g.device.clone(), g.queue.clone()));
        let preview = Preview::start(project.clone(), card, cc.egui_ctx.clone());
        let now = Instant::now();
        Ok(Self {
            look: Arc::new(without_trim(&edit)),
            project,
            edit,
            preview,
            screen: Screen::default(),
            open: None,
            export: Export::default(),
            size: None,
            resized: None,
            ahead: 25_000_000,
            shown: 0,
            resume: false,
            changed: None,
            message,
            deleting: false,
            stats: std::env::var_os("SWOOMO_STATS").map(|_| Stats { since: now, last: 0, frames: 0, longest: Duration::ZERO, at: now }),
        })
    }

    fn name(&self) -> String {
        self.project.dir().file_stem().unwrap_or_default().to_string_lossy().into_owned()
    }

    fn save(&mut self) {
        if self.changed.take().is_some()
            && let Err(e) = self.project.save_edit(&self.edit)
        {
            self.message = Some(format!("Your changes could not be saved: {e:#}"));
        }
    }

    /// The part to keep.
    fn trim(&self, length: i64) -> (i64, i64) {
        let (a, b) = self.edit.trim.unwrap_or((0, length));
        let a = a.clamp(0, (length - timeline::LEAST).max(0));
        (a, b.clamp((a + timeline::LEAST).min(length), length))
    }

    fn play_or_pause(&mut self) {
        let Some(o) = &self.open else { return };
        let (from, to) = self.trim(o.movie.length());
        if o.transport.playing() {
            return o.transport.pause();
        }
        let now = o.transport.now();
        // At the end, or outside: from the start.
        o.transport.play(if now < from || now >= to - 50_000_000 { from } else { now });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if self.export.is_open() || self.deleting || ctx.text_edit_focused() {
            return;
        }
        let pressed = |k: Key| ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k));
        // Before any button that has the focus gets it.
        if pressed(Key::Space) {
            self.play_or_pause();
        }
        let Some(o) = &self.open else { return };
        let (from, to) = self.trim(o.movie.length());
        let jump = |t: i64| {
            let t = t.clamp(from, to);
            if o.transport.playing() { o.transport.play(t) } else { o.transport.stop(t) }
        };
        for (key, by) in [(Key::ArrowLeft, -1_000_000_000), (Key::ArrowRight, 1_000_000_000), (Key::Comma, -16_666_667), (Key::Period, 16_666_667)] {
            if pressed(key) {
                jump(o.transport.now() + by);
            }
        }
        if pressed(Key::Home) {
            jump(from);
        }
        if pressed(Key::End) {
            o.transport.stop(to);
        }
    }

    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            ui.painter().circle_stroke(r.center(), 7.5, Stroke::new(3.0, ACCENT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled_ui(self.open.is_some(), |ui| primary(ui, "Export")).inner.clicked() {
                    if let Some(o) = &self.open {
                        o.transport.pause();
                    }
                    self.export.open();
                }
                if ui.button("New recording").clicked() {
                    match std::env::current_exe().and_then(|me| std::process::Command::new(me).spawn()) {
                        // Not waiting for it leaves a trace in the process list.
                        Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
                        Err(e) => self.message = Some(format!("Swoomo could not be opened: {e}")),
                    }
                }
                if icon_button(ui, Icon::Folder, "Show in folder").clicked()
                    && let Some(Err(e)) = self.project.dir().parent().map(crate::desktop::open)
                {
                    self.message = Some(format!("{e:#}"));
                }
                if icon_button(ui, Icon::Bin, "Delete this recording").clicked() {
                    self.deleting = true;
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new(self.name()).strong()).truncate());
                });
            });
        });
    }

    fn canvas(&mut self, ui: &mut Ui, frame: &eframe::Frame) {
        let area = ui.available_rect_before_wrap().shrink(14.0);
        let movie = match self.preview.movie() {
            Some(Ok(m)) => m,
            Some(Err(why)) => return middle(ui, area, RED, &format!("This recording cannot be opened: {why}")),
            None => return drop(ui.put(Rect::from_center_size(area.center(), Vec2::splat(28.0)), egui::Spinner::new().size(28.0).color(ACCENT))),
        };
        let (w, h) = movie.size(None);
        let k = (area.width() / w as f32).min(area.height() / h as f32);
        let ppp = ui.ctx().pixels_per_point();
        // Whole pixels, so the picture is not blurred by half of one.
        let whole = |v: f32| (v * ppp / 2.0).round() * 2.0 / ppp;
        let size = vec2(whole(w as f32 * k), whole(h as f32 * k));
        let corner = area.center() - size / 2.0;
        let place = Rect::from_min_size(pos2((corner.x * ppp).round() / ppp, (corner.y * ppp).round() / ppp), size);
        let pixels = ((size.x * ppp).round() as u32, (size.y * ppp).round() as u32);
        self.follow_size(ui.ctx(), pixels);

        let o = self.open.get_or_insert_with(|| {
            let transport = Transport::new(movie.clone());
            let from = self.edit.trim.map_or(0, |t| t.0);
            // Plays by itself in tests without a keyboard.
            if std::env::var_os("SWOOMO_STATS").is_some_and(|v| v == "play") { transport.play(from) } else { transport.stop(from) }
            Open { transport, panel: Panel::new(ui.ctx(), &movie, &self.edit), movie }
        });
        let now = o.transport.now();
        let mut t = now;
        if o.transport.playing() {
            let end = self.edit.trim.map_or(o.movie.length(), |t| t.1).min(o.movie.length());
            if t >= end {
                o.transport.stop(end);
                t = end;
            } else {
                t = (t + self.ahead).min(end);
            }
            ui.ctx().request_repaint();
        }
        self.preview.ask(Want { edit: self.look.clone(), size: self.size.unwrap_or(pixels), t: t.min(o.movie.length() - 1) });
        if let Some(d) = self.preview.picture() {
            if let Some(id) = self.screen.texture(&d, ui.ctx(), frame) {
                egui::Image::new((id, size)).paint_at(ui, place);
            }
            if d.number != self.shown && t > now {
                // It reaches the screen one frame from now. If it shows an
                // earlier moment than what is heard then, ask sooner.
                let next = now + (ui.input(|i| i.stable_dt).min(0.1) * 1e9) as i64;
                self.ahead = (self.ahead + (next - d.t).clamp(-MOST_AHEAD, MOST_AHEAD) / 8).clamp(0, MOST_AHEAD);
            }
            self.shown = d.number;
            if let Some(s) = &mut self.stats {
                s.count(d.number, self.ahead);
            }
        }
        if let Some(why) = self.preview.error() {
            middle(ui, area, RED, &format!("The preview stopped: {why}"));
        }
        let canvas = ui.interact(place, ui.scope_id().with("canvas"), Sense::click());
        if canvas.clicked() {
            self.play_or_pause();
        }
    }

    /// Waits until the window has its new size, and stretches meanwhile.
    fn follow_size(&mut self, ctx: &egui::Context, now: (u32, u32)) {
        const REST: Duration = Duration::from_millis(150);
        let same = self.size.is_none_or(|s| s == now);
        if same || self.resized.get_or_insert_with(Instant::now).elapsed() > REST {
            (self.size, self.resized) = (Some(now), None);
        } else {
            ctx.request_repaint_after(REST);
        }
    }

    fn bottom(&mut self, ui: &mut Ui) {
        let Some((movie, playing, now)) = self.open.as_ref().map(|o| (o.movie.clone(), o.transport.playing(), o.transport.now())) else {
            ui.set_height(130.0);
            return;
        };
        let length = movie.length();
        let trim = self.trim(length);
        ui.horizontal(|ui| {
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
                self.play_or_pause();
            }
            ui.label(RichText::new(clock(now.clamp(trim.0, trim.1) - trim.0)).monospace().size(14.0));
            ui.label(RichText::new(format!("/ {}", clock(trim.1 - trim.0))).monospace().size(14.0).color(theme::DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if self.edit.trim.is_some() {
                    if ui.button("Undo trim").clicked() {
                        self.edit.trim = None;
                    }
                } else {
                    ui.label(dim("Drag the ends to trim"));
                }
            });
        });
        let zooms = self.preview.zooms();
        let moved = Timeline { length, now, trim, zooms: &zooms, clicks: movie.clicks() }.show(ui);
        let Some(o) = &self.open else { return };
        match moved {
            Some(Moved::To(t, true)) => {
                self.resume |= o.transport.playing();
                o.transport.stop(t);
            }
            Some(Moved::To(t, false)) => {
                if std::mem::take(&mut self.resume) || o.transport.playing() {
                    o.transport.play(t.clamp(trim.0, trim.1));
                } else {
                    o.transport.stop(t);
                }
            }
            Some(Moved::Start(t)) => {
                self.edit.trim = Some((t, trim.1)).filter(|t| *t != (0, length));
                o.transport.stop(t);
            }
            Some(Moved::End(t)) => {
                self.edit.trim = Some((trim.0, t)).filter(|t| *t != (0, length));
                o.transport.stop(t);
            }
            None => {}
        }
    }

    fn delete(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, theme::LINE)).corner_radius(14.0).inner_margin(20.0);
        let m = egui::Modal::new(egui::Id::unique("delete")).frame(frame).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new("Delete this recording for good?").size(16.0).strong());
            ui.label(dim("Videos that you have exported stay."));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Delete").color(RED)).clicked() {
                    self.deleting = false;
                    match crate::engine::delete(self.project.dir()) {
                        Ok(()) => {
                            self.changed = None;
                            ctx.send_viewport_cmd(ViewportCommand::Close);
                        }
                        Err(e) => self.message = Some(format!("{e:#}")),
                    }
                }
                if ui.button("Keep").clicked() {
                    self.deleting = false;
                }
            });
        });
        if m.should_close() {
            self.deleting = false;
        }
    }
}

fn middle(ui: &Ui, area: Rect, color: Color32, text: &str) {
    let g = ui.painter().layout(text.into(), egui::FontId::proportional(14.0), color, area.width().min(560.0));
    ui.painter().galley(area.center() - g.size() / 2.0, g, color);
}

impl eframe::App for Editor {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some(t) = self.changed {
            if t.elapsed() >= SAVE { self.save() } else { ctx.request_repaint_after(SAVE) }
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            if self.export.is_working() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.message = Some("Your video is still being exported. Cancel that first, or wait for it.".into());
            } else {
                self.save();
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let before = self.edit.clone();
        self.keys(&ctx);
        let fill = |c, x, y| egui::Frame::new().fill(c).inner_margin(egui::Margin::symmetric(x, y));
        egui::Panel::top("top").frame(fill(PANEL, 14, 8)).show(ui, |ui| self.top(ui));
        egui::Panel::bottom("bottom").frame(fill(PANEL, 14, 10)).show(ui, |ui| self.bottom(ui));
        egui::Panel::right("settings").exact_size(PANEL_WIDTH).resizable(false).frame(fill(PANEL, 0, 0)).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
                    if let Some(o) = &mut self.open {
                        o.panel.show(ui, &mut self.edit);
                    }
                });
            });
        });
        if self.edit != before {
            self.changed = Some(Instant::now());
            let look = without_trim(&self.edit);
            if *self.look != look {
                self.look = Arc::new(look);
            }
            ctx.request_repaint_after(SAVE);
        }
        egui::CentralPanel::default().frame(fill(BG, 0, 0)).show(ui, |ui| self.canvas(ui, frame));
        if let Some(o) = &self.open {
            self.export.show(&ctx, &self.project, &o.movie, &self.edit);
        }
        if self.deleting {
            self.delete(&ctx);
        }
        if let Some(m) = self.message.clone() {
            let shown = egui::Area::new(egui::Id::unique("message")).order(egui::Order::Tooltip).anchor(egui::Align2::CENTER_TOP, vec2(0.0, 62.0)).show(&ctx, |ui| {
                egui::Frame::new().fill(theme::RAISED).stroke(Stroke::new(1.0, YELLOW)).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
                    ui.set_max_width(560.0);
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(m).wrap());
                        icon_button(ui, Icon::Close, "Close this message").clicked()
                    }).inner
                }).inner
            });
            if shown.inner {
                self.message = None;
            }
        }
    }

    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.save();
    }
}

/// For the bar and the tray: opens the editor in a process of its own.
pub fn open(project: &Path) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::os::unix::process::CommandExt;
    let me = std::env::current_exe()?;
    let mut c = std::process::Command::new(me);
    let mut c = c.arg("--edit").arg(project).process_group(0).spawn().context("cannot open the editor")?;
    std::thread::spawn(move || c.wait());
    Ok(())
}
