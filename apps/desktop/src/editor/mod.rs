//! The editor: one window for one recording, in a process of its own.

mod camera;
mod chosen;
mod crop;
mod export;
mod history;
mod panel;
mod play;
mod preview;
mod timeline;
mod tools;
mod zoom;

use crate::theme::{self, ACCENT, BG, Icon, PANEL, RED, YELLOW, dim, icon_button, primary};
use chosen::{Chosen, Thing};
use crop::{Cropping, Done};
use eframe::egui::{self, Color32, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand, pos2, vec2};
use export::Export;
use history::History;
use panel::{Ask, Panel};
use play::Transport;
use preview::{Preview, Screen, Want};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use swoomo_export::Movie;
use swoomo_project::{CameraLook, ClickEffect, Crop, Cuts, Edit, Effect, Frame, Project, ZoomPart};
use timeline::{Act, Given, Timeline, Track};
use zoom::Zooms;

pub const SIZE: Vec2 = vec2(1280.0, 860.0);
pub const LEAST_SIZE: Vec2 = vec2(860.0, 560.0);
const PANEL_WIDTH: f32 = 316.0;
/// Pictures are asked for this much ahead, at most.
const MOST_AHEAD: i64 = 250_000_000;
/// One frame of a usual screen.
const DESKTOP: i64 = 16_666_667;
/// Pictures that wait for the screen while a graphics card draws. Measured
/// with `scripts/real-test.sh`, because nothing tells the program.
const QUEUE: i64 = 2;
/// Settings are saved once they have been left alone for this long.
const SAVE: Duration = Duration::from_millis(300);

/// What exists once the recording is open.
struct Open {
    movie: Arc<Movie>,
    transport: Transport,
    panel: Panel,
    /// `edit.clips`, ready to use.
    cuts: Arc<Cuts>,
}

impl Open {
    /// The white line's moment in the recording.
    fn at(&self) -> i64 {
        self.cuts.recording(self.transport.now().min(self.cuts.length() - 1))
    }
}

/// What decides the automatic zooms.
type Around = (Option<Crop>, Option<Frame>);

pub struct Editor {
    project: Project,
    edit: Edit,
    history: History,
    timeline: Timeline,
    /// While the crop tool is open.
    cropping: Option<Cropping>,
    /// The list of keys is open.
    help: bool,
    /// What the preview shows.
    look: Arc<Edit>,
    preview: Preview,
    screen: Screen,
    open: Option<Open>,
    /// The automatic zooms, and what they depend on.
    auto: Option<(Around, Vec<ZoomPart>)>,
    /// Z2. The zoom whose spot is being chosen in the picture.
    aiming: Option<usize>,
    /// What the picture on the screen looks at.
    looks_at: Option<((f32, f32), f32)>,
    export: Export,
    /// Size to draw in, and since when the window has wanted another one.
    size: Option<(u32, u32)>,
    resized: Option<Instant>,
    /// How long a picture takes from asking to showing, as measured lately.
    ahead: i64,
    /// The picture on the screen.
    shown: u64,
    /// The camera part in the settings.
    part_shown: Option<usize>,
    /// What was chosen when the settings last scrolled to it.
    scrolled: Chosen,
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

/// The settings as the preview needs them. Markers change no picture, and to
/// crop or to choose the spot of a zoom, one has to see everything.
fn shown(e: &Edit, cropping: bool, aiming: bool) -> Edit {
    let e = Edit { markers: vec![], zooms: if cropping || aiming { Some(vec![]) } else { e.zooms.clone() }, ..e.clone() };
    if !cropping {
        return e;
    }
    let camera = CameraLook::hidden();
    Edit { crop: None, frame: None, camera, click: ClickEffect { kind: Effect::None, ..e.click }, ..e }
}

impl Editor {
    pub fn new(cc: &eframe::CreationContext, path: &Path) -> anyhow::Result<Self> {
        theme::style(&cc.egui_ctx);
        crate::places::watch(&cc.egui_ctx);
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
            look: Arc::new(shown(&edit, false, false)),
            history: History::new(edit.clone()),
            timeline: Timeline::default(),
            cropping: None,
            help: false,
            project,
            edit,
            preview,
            screen: Screen::default(),
            open: None,
            auto: None,
            aiming: None,
            looks_at: None,
            export: Export::default(),
            size: None,
            resized: None,
            ahead: 25_000_000,
            shown: 0,
            part_shown: None,
            scrolled: Chosen::default(),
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

    fn play_or_pause(&mut self) {
        let Some(o) = &self.open else { return };
        if o.transport.playing() {
            return o.transport.pause();
        }
        let now = o.transport.now();
        // At the end: from the start.
        o.transport.play(if now >= o.cuts.length() - 50_000_000 { 0 } else { now }, &o.cuts);
    }

    /// Shows another moment, and goes on playing if it did.
    fn jump(&self, t: i64) {
        let Some(o) = &self.open else { return };
        let t = t.clamp(0, o.cuts.length());
        if o.transport.playing() { o.transport.play(t, &o.cuts) } else { o.transport.stop(t) }
    }

    /// Uses other cuts. The same moment of the recording stays on the screen.
    fn set_cuts(&mut self, cuts: Cuts) {
        let Some(o) = &mut self.open else { return };
        self.edit.clips = cuts.to_clips();
        if cuts == *o.cuts {
            return;
        }
        let at = cuts.nearest(o.cuts.recording(o.transport.now()));
        o.cuts = Arc::new(cuts);
        if o.transport.playing() { o.transport.play(at, &o.cuts) } else { o.transport.stop(at) }
    }

    /// Z3. All zooms as they are now.
    fn zooms(&mut self) -> Zooms {
        let Some(o) = &self.open else { return Zooms::default() };
        if let Some(z) = &self.edit.zooms {
            return Zooms::new(z.clone(), self.edit.auto_zoom, &o.cuts);
        }
        let e = &self.edit;
        let around = (e.crop, e.frame.clone());
        if self.auto.as_ref().is_none_or(|a| a.0 != around) {
            self.auto = Some((around, o.movie.zooms(e)));
        }
        Zooms::new(self.auto.as_ref().map_or(vec![], |a| a.1.clone()), e.auto_zoom, &o.cuts)
    }

    /// Z3. From here on, all zooms are as someone left them. If one starts at
    /// another moment, the camera first looks at where the pointer is then.
    fn set_zooms(&mut self, mut all: Vec<ZoomPart>, moved: Option<usize>) {
        if let (Some(i), Some(o)) = (moved, &self.open)
            && let Some(place) = Zooms::new(all.clone(), self.edit.auto_zoom, &o.cuts).place(i)
            && !all[i].stay
            && let Some(spot) = o.movie.pointer_at(o.cuts.recording(zoom::arrives(place)))
        {
            (all[i].x, all[i].y) = spot;
        }
        self.edit.zooms = Some(all);
    }

    /// Z2. The chosen zoom, if it stays at a spot and shows at the white line.
    fn aims(&mut self, playing: bool) -> Option<usize> {
        let Some(Thing::Zoom(i)) = self.timeline.chosen.only() else { return None };
        if playing || self.cropping.is_some() {
            return None;
        }
        let zooms = self.zooms();
        let (now, stays) = (self.open.as_ref()?.transport.now(), zooms.all.get(i)?.stay);
        zooms.place(i).filter(|r| stays && r.start <= now && now <= r.end).map(|_| i)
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
        let (w, h) = movie.size(&self.look, None);
        let k = (area.width() / w as f32).min(area.height() / h as f32);
        let ppp = ui.ctx().pixels_per_point();
        // Whole pixels, so the picture is not blurred by half of one.
        let whole = |v: f32| (v * ppp / 2.0).round() * 2.0 / ppp;
        let size = vec2(whole(w as f32 * k), whole(h as f32 * k));
        let corner = area.center() - size / 2.0;
        let place = Rect::from_min_size(pos2((corner.x * ppp).round() / ppp, (corner.y * ppp).round() / ppp), size);
        let pixels = ((size.x * ppp).round() as u32, (size.y * ppp).round() as u32);
        let uncropped = movie.shape(None);
        self.follow_size(ui.ctx(), pixels);

        let o = self.open.get_or_insert_with(|| {
            let transport = Transport::new(movie.clone());
            let cuts = Arc::new(movie.cuts(&self.edit));
            // Plays by itself in tests without a keyboard.
            if std::env::var_os("SWOOMO_STATS").is_some_and(|v| v == "play") { transport.play(0, &cuts) } else { transport.stop(0) }
            Open { transport, panel: Panel::new(ui.ctx(), &movie, &self.edit), cuts, movie: movie.clone() }
        });
        let now = o.transport.now();
        let mut t = now;
        if o.transport.playing() {
            let end = o.cuts.length();
            if t >= end {
                o.transport.stop(end);
                t = end;
            } else {
                t = (t + self.ahead).min(end);
            }
            ui.ctx().request_repaint();
        }
        self.preview.ask(Want { edit: self.look.clone(), size: self.size.unwrap_or(pixels), t: t.min(o.cuts.length() - 1) });
        let (mut small, mut ground) = (None, None);
        if let Some(d) = self.preview.picture() {
            (small, ground, self.looks_at) = (d.small, d.ground, Some(d.looks_at));
            if let Some(id) = self.screen.texture(&d, ui.ctx(), frame) {
                egui::Image::new((id, size)).paint_at(ui, place);
            }
            if d.number != self.shown && t > now {
                // It leaves this window one frame from now, and the desktop
                // needs one more to put all windows together. If it shows an
                // earlier moment than what is heard then, ask sooner.
                let one = (ui.input(|i| i.stable_dt).min(0.1) * 1e9) as i64;
                let queue = if frame.wgpu_render_state().is_some() { QUEUE * one.min(DESKTOP) } else { 0 };
                let next = now + one + queue + DESKTOP;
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
        if let Some(c) = &mut self.cropping {
            return c.over(ui, place, uncropped);
        }
        let canvas = ui.interact(place, ui.scope_id().with("canvas"), Sense::click());
        if let Some(i) = self.aiming {
            let Some(z) = self.edit.zooms.as_mut().and_then(|z| z.get_mut(i)) else { return };
            // Until the picture shows everything.
            let Some(g) = ground else { return };
            let before = *z;
            zoom::over(ui, place, &canvas, &g, z);
            if *z != before {
                z.auto = false;
                self.changed = Some(Instant::now());
                ui.ctx().request_repaint();
            }
            return;
        }
        // The box was drawn after the picture, so it gets the mouse first.
        let before = self.edit.camera.clone();
        let part = self.edit.camera.at(o.at());
        let on_box = small.is_some_and(|s| camera::over(ui, place, &movie, &mut self.edit, part, s));
        if self.edit.camera != before {
            self.changed = Some(Instant::now());
            ui.ctx().request_repaint();
        }
        if canvas.clicked() || on_box {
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
        let open = self.open.as_ref().map(|o| (o.movie.clone(), o.transport.playing()));
        ui.set_height(timeline::height(open.as_ref().is_some_and(|o| o.0.has_camera())) + 42.0);
        let Some((movie, playing)) = open else { return };
        if let Some(c) = &mut self.cropping {
            if let Some(done) = c.controls(ui, movie.shape(None)) {
                if let Done::Keep(crop) = done {
                    self.edit.crop = crop;
                }
                self.cropping = None;
            }
            return;
        }
        self.tools(ui, playing);
        ui.add_space(4.0);
        // The buttons may have changed something.
        let zooms = self.zooms();
        let Some(o) = &self.open else { return };
        let (cuts, now) = (o.cuts.clone(), o.transport.now());
        let filmed = movie.filmed(i64::from(self.edit.camera.delay) * 1_000_000);
        let camera = movie.has_camera().then_some(Track { parts: &self.edit.camera.parts, filmed: &filmed });
        let act = self.timeline.show(ui, &Given { camera, cuts: &cuts, now: now.min(cuts.length()), playing, zooms: &zooms, looks_at: self.looks_at, clicks: movie.clicks(), markers: &self.edit.markers });
        match act {
            Some(Act::To(t, true)) => {
                self.resume |= o.transport.playing();
                o.transport.stop(t);
            }
            Some(Act::To(t, false)) => {
                if std::mem::take(&mut self.resume) || o.transport.playing() {
                    o.transport.play(t.clamp(0, cuts.length()), &o.cuts);
                } else {
                    o.transport.stop(t);
                }
            }
            Some(Act::CutAt(strip, t)) => self.cut_at(strip, t),
            Some(Act::Show(i, view)) => self.edit.camera.parts[i].view = view,
            Some(Act::AddZoom(t)) => self.add_zoom(t, 0),
            Some(Act::Zooms(all, moved)) => self.set_zooms(all, moved),
            Some(Act::Delete) => self.delete_chosen(),
            Some(Act::Edge { clip, start, to }) => {
                let mut c = (*cuts).clone();
                if start { c.set_start(clip, to) } else { c.set_end(clip, to) }
                // The picture right at the edge that moves.
                let at = if start { c.place(clip).start } else { c.place(clip).end - 1_000_000 };
                o.transport.stop(now);
                self.set_cuts(c);
                self.jump(at);
            }
            Some(Act::BringBack(i)) => {
                let mut c = (*cuts).clone();
                c.bring_back(i);
                self.timeline.chosen.clear();
                self.set_cuts(c);
            }
            Some(Act::Marker(i, t)) => self.edit.markers[i].t = t,
            Some(Act::Part { before, i, to }) => {
                let now = self.edit.camera.move_start(before, i, to);
                // Parts in between have gone, so the numbers are others.
                if now != i {
                    self.timeline.chosen.clear();
                }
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
        // While it plays, the settings stay with one part, or they would jump.
        let playing = self.open.as_ref().is_some_and(|o| o.transport.playing());
        let on_part = matches!(self.timeline.chosen.last(), Some(Thing::Part(_)));
        if !playing || on_part {
            self.part_shown = self.part();
        }
        let part = self.part_shown;
        let upright = self.open.as_ref().is_some_and(|o| { let c = o.movie.canvas(self.edit.crop); c.0 < c.1 });
        let mut ask = None;
        egui::Panel::right("settings").exact_size(PANEL_WIDTH).resizable(false).frame(fill(PANEL, 0, 0)).show(ui, |ui| {
            let Some(o) = &mut self.open else { return };
            let mut cuts = (*o.cuts).clone();
            let camera = part.map(|p| camera::Shown { part: p, chosen: on_part, upright });
            // A part was just chosen, so its settings come into view.
            let mut scroll = egui::ScrollArea::vertical().auto_shrink([false, false]);
            if self.timeline.chosen != self.scrolled {
                self.scrolled = self.timeline.chosen.clone();
                if on_part {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
            }
            let was = self.edit.clone();
            // The crop tool shows the plain recording, so nothing here would.
            ui.add_enabled_ui(self.cropping.is_none(), |ui| {
                ask = o.panel.chosen(ui, &mut self.edit, &mut cuts, &self.timeline.chosen);
                scroll.show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| o.panel.show(ui, &mut self.edit, &cuts, camera));
                });
            });
            // The numbers are others now.
            if self.edit.zooms != was.zooms {
                self.timeline.chosen.retain(|t| !matches!(t, Thing::Zoom(_)));
            }
            if self.edit.camera.parts.len() != was.camera.parts.len() {
                self.timeline.chosen.retain(|t| !matches!(t, Thing::Part(_)));
            }
            if cuts != *o.cuts {
                self.set_cuts(cuts);
            }
            if self.edit.auto_zoom != was.auto_zoom {
                self.leave_hidden();
            }
        });
        match ask {
            Some(Ask::Delete) => self.delete_chosen(),
            Some(Ask::Cut(t)) => self.cut_there(&[t]),
            Some(Ask::CutAtMarkers) => self.cut_at_markers(),
            None => {}
        }
        if self.edit != before {
            self.changed = Some(Instant::now());
            ctx.request_repaint_after(SAVE);
        }
        let busy = ctx.input(|i| i.pointer.any_down()) || ctx.text_edit_focused();
        if !busy && !self.edit.markers.is_sorted_by_key(|m| m.t) {
            // One was pulled past another. What is chosen stays chosen.
            let mut all: Vec<_> = std::mem::take(&mut self.edit.markers).into_iter().enumerate().collect();
            all.sort_by_key(|m| m.1.t);
            self.timeline.chosen.renumber(|t| match t {
                Thing::Marker(i) => Thing::Marker(all.iter().position(|m| m.0 == i).unwrap_or(i)),
                other => other,
            });
            self.edit.markers = all.into_iter().map(|m| m.1).collect();
        }
        self.aiming = self.aims(playing);
        let look = shown(&self.edit, self.cropping.is_some(), self.aiming.is_some());
        if *self.look != look {
            self.look = Arc::new(look);
        }
        self.history.note(&self.edit, busy);
        egui::CentralPanel::default().frame(fill(BG, 0, 0)).show(ui, |ui| self.canvas(ui, frame));
        if let Some(o) = &self.open {
            self.export.show(&ctx, &self.project, &o.movie, &self.edit);
        }
        if self.deleting {
            self.delete(&ctx);
        }
        if self.help {
            self.help = !tools::help(&ctx);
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
