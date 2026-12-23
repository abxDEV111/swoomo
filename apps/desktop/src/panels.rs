//! What opens above the bar, in a window of its own. So the bar itself never
//! moves or changes size.

use crate::app::{App, Rebind, app_name};
use crate::bar::{self, Panel};
use crate::desktop::{Check, Level};
use crate::engine::{Do, Done, Mp4, Stage, View, lock};
use crate::recent::Old;
use crate::settings::Source;
use crate::shortcuts::{Way, gnome};
use crate::theme::{ACCENT, BG, DIM, GREEN, HOVER, Icon, LINE, PANEL, RED, TEXT, YELLOW, choice, dim, focus_ring, heading, icon, icon_button, named, primary, segments, strong, title};
use crate::tray::clock;
use eframe::egui::{self, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use std::time::{Duration, Instant};
use swoomo_control::{default_folder, lasting_command};

/// See-through room around it for the shadow, and its distance to the bar.
const MARGIN: f32 = 14.0;

/// The pages of the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Recording,
    Shortcuts,
    Desktop,
}

/// The window above the bar.
#[derive(Default)]
pub struct Pop {
    /// Known once the content has been laid out. Invisible until then.
    size: Option<Vec2>,
    /// Where it was put after it had that size.
    at: Option<Pos2>,
    /// Swoomo has had the keyboard since it opened.
    used: bool,
    lost: Option<Instant>,
    asked: bool,
}

impl App {
    /// Shows what is open, a message, or nothing. Returns its place if it is in
    /// the bar's own window.
    pub fn above(&mut self, ctx: &egui::Context, v: &View, bar: Rect) -> Option<Rect> {
        let ready = matches!(v.stage, Stage::Ready | Stage::Done(_));
        let card = matches!(v.stage, Stage::Done(_)) || (ready && !v.unfinished.is_empty());
        if !(self.panel.is_some() && ready || v.error.is_some() || card) || self.in_hand() {
            self.pop = None;
            return None;
        }
        let mut pop = self.pop.take().unwrap_or_default();
        let margin = if self.composited { MARGIN } else { 0.0 };
        let id = ViewportId::from_hash_of("above");
        let size = pop.size.unwrap_or(vec2(460.0, 200.0));
        let around = self.around(ctx, bar);
        let place = around.map(|(free, at)| {
            let x = if self.panel.is_some() { at.left() + self.panel_x - bar.left() } else { at.center().x };
            let gap = MARGIN - margin;
            let left = (x - size.x / 2.0).clamp(free.left(), (free.right() - size.x).max(free.left()));
            let (over, under) = (at.top() - gap - size.y, at.bottom() + gap);
            pos2(left, if over >= free.top() || under + size.y > free.bottom() { over.max(free.top()) } else { under })
        });
        let mut b = egui::ViewportBuilder::default()
            .with_title("Swoomo")
            .with_app_id("swoomo")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_window_type(egui::X11WindowType::Utility)
            // Tiling desktops on Wayland leave fixed-size windows alone.
            .with_resizable(self.x11)
            .with_inner_size(size)
            .with_visible(pop.size.is_some());
        if let Some(p) = place {
            b = b.with_position(p);
        }
        // The bar's own window has room for it, or it gets a window.
        let inside = place.filter(|_| self.cover(ctx).is_some());
        let (used, here, escape, closed) = if let Some(p) = inside {
            let used = self.card(ctx, p + Vec2::splat(margin), v, pop.size.is_some());
            ctx.input(|i| (used, i.viewport().focused == Some(true), i.key_pressed(Key::Escape), false))
        } else {
            ctx.show_viewport_immediate(id, b, |ui, _| {
                let used = self.card(ui.ctx(), pos2(margin, margin), v, true);
                ui.input(|i| (used, i.viewport().focused == Some(true), i.key_pressed(Key::Escape), i.viewport().close_requested()))
            })
        };
        let escape = escape || ctx.input(|i| i.key_pressed(Key::Escape));
        let size = (used + Vec2::splat(2.0 * margin)).ceil();
        if pop.size.is_none_or(|s| (s - size).abs().max_elem() > 0.5) {
            pop.size = Some(size);
            ctx.request_repaint();
        } else {
            // egui moves a window before it changes its size. GNOME then keeps
            // one that is still too large away from the screen's edge.
            if let Some(p) = place.filter(|p| inside.is_none() && pop.at != Some(*p)) {
                pop.at = Some(p);
                ctx.send_viewport_cmd_to(id, ViewportCommand::OuterPosition(p));
            }
            if !pop.asked {
                pop.asked = true;
                ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
            }
        }
        let first = !lock(&self.me.settings).setup_seen;
        if escape || closed {
            if self.panel.is_some() { self.close() } else { lock(&self.me.view).error = None }
        }
        // A click anywhere else closes a panel, but not a message.
        if here || ctx.input(|i| i.viewport().focused == Some(true)) {
            (pop.used, pop.lost) = (true, None);
        } else if pop.used && self.panel.is_some() && !first {
            // Between two windows, neither has the keyboard for a moment.
            if pop.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(150) {
                self.close();
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        // GNOME leaves the keyboard here after a click on an empty desktop.
        if let (true, Some((_, at)), Some(p)) = (self.panel.is_some() && !first, around, place)
            && self.pressed_beside(ctx, &[at, Rect::from_min_size(p, size)])
        {
            self.close();
        }
        self.pop = Some(pop);
        inside.map(|p| Rect::from_min_size(p, size).shrink(margin))
    }

    /// The panel itself. Returns its size.
    fn card(&mut self, ctx: &egui::Context, at: Pos2, v: &View, seen: bool) -> Vec2 {
        let area = egui::Area::new(egui::Id::unique("above")).fixed_pos(at).constrain(false);
        let shown = area.show(ctx, |ui| {
            if !seen {
                ui.set_invisible();
            }
            let shadow = ui.visuals().popup_shadow;
            let round = if self.composited { 14.0 } else { 0.0 };
            let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(round).inner_margin(16.0).shadow(shadow);
            frame.show(ui, |ui| self.contents(ui, v)).response.rect.size()
        });
        shown.inner
    }

    fn contents(&mut self, ui: &mut Ui, v: &View) {
        let mut wide = 440.0;
        let panel = self.panel.filter(|_| matches!(v.stage, Stage::Ready | Stage::Done(_)));
        if let Some(p) = panel {
            wide = match p {
                Panel::Countdown => 260.0,
                Panel::Microphones | Panel::Cameras | Panel::Source => 360.0,
                Panel::Recent => 420.0,
                Panel::Settings => 460.0,
            };
        }
        ui.set_width(wide);
        if let Some(e) = &v.error {
            if message(ui, e) {
                lock(&self.me.view).error = None;
            }
            if panel.is_some() || !matches!(v.stage, Stage::Ready) || !v.unfinished.is_empty() {
                line(ui);
            }
        }
        match (panel, &v.stage) {
            (Some(Panel::Source), _) => self.sources(ui),
            (Some(Panel::Microphones), _) => self.pick_microphone(ui),
            (Some(Panel::Cameras), _) => self.pick_camera(ui),
            (Some(Panel::Countdown), _) => self.pick_countdown(ui),
            (Some(Panel::Recent), _) => self.show_recent(ui),
            (Some(Panel::Settings), _) => self.setup(ui),
            (None, Stage::Done(d)) => self.done(ui, d),
            (None, Stage::Ready) if !v.unfinished.is_empty() => self.offer_recovery(ui, v),
            _ => {}
        }
    }

    fn sources(&mut self, ui: &mut Ui) {
        if !self.x11 {
            title(ui, "Screen");
            ui.checkbox(&mut self.ask, "Choose the screen again");
            ui.label(dim("Your desktop remembers the screen you shared last."));
            return;
        }
        title(ui, "Choose a window");
        self.look_for_windows(ui.ctx());
        if self.windows.is_empty() {
            ui.label(dim("There is no open window to record."));
        }
        egui::ScrollArea::vertical().max_height(300.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for w in self.windows.clone() {
                let on = self.window.as_ref().is_some_and(|c| c.id == w.id);
                let app = app_name(&w);
                let text = if w.title.is_empty() || w.title == app { app } else { format!("{app}: {}", w.title) };
                if choice(ui, &text, on).clicked() {
                    self.pick(Some(w));
                    self.change(|s| s.source = Source::Window);
                    self.close();
                }
            }
        });
        ui.label(dim("A minimised window shows nothing new until you open it again."));
    }

    fn pick_microphone(&mut self, ui: &mut Ui) {
        title(ui, "Microphone");
        let list = lock(&self.microphones).clone();
        let (on, now) = {
            let s = lock(&self.me.settings);
            (s.microphone, s.microphone_id.clone())
        };
        let mut picked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let main = list.iter().find(|d| d.is_default).map_or(String::new(), |d| format!(": {}", d.name));
            if choice(ui, &format!("Same as the desktop{main}"), on && now.is_none()).clicked() {
                picked = Some((true, None));
            }
            for d in &list {
                if choice(ui, &d.name, on && now.as_ref() == Some(&d.id)).clicked() {
                    picked = Some((true, Some(d.id.clone())));
                }
            }
            if choice(ui, "No microphone", !on).clicked() {
                picked = Some((false, now.clone()));
            }
        });
        if let Some(p) = picked {
            self.change(|s| (s.microphone, s.microphone_id) = p);
            self.close();
        }
    }

    /// R5.
    fn pick_camera(&mut self, ui: &mut Ui) {
        title(ui, "Camera");
        let Some(list) = lock(&self.cameras).clone() else { return waiting(ui, "Looking…") };
        let (on, now) = {
            let s = lock(&self.me.settings);
            (s.camera, s.camera_name.clone())
        };
        if list.is_empty() {
            ui.label(dim("No camera was found. Plug one in, then open this list again."));
        }
        let mut picked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, name) in list.iter().enumerate() {
                let this = now.as_ref().map_or(i == 0, |n| n == name);
                if choice(ui, name, on && this).clicked() {
                    // The first one stays the first, whatever is plugged in.
                    picked = Some((true, (i > 0).then(|| name.clone())));
                }
            }
            if choice(ui, "No camera", !on).clicked() {
                picked = Some((false, now.clone()));
            }
        });
        if let Some(p) = picked {
            self.change(|s| (s.camera, s.camera_name) = p);
            self.close();
        }
    }

    fn pick_countdown(&mut self, ui: &mut Ui) {
        title(ui, "Countdown");
        let before = lock(&self.me.settings).countdown;
        let mut now = before;
        segments(ui, &mut now, &[(0, "Off"), (3, "3 s"), (5, "5 s"), (10, "10 s")]);
        ui.label(dim("Time to get ready before recording starts."));
        if now != before {
            self.change(|s| s.countdown = now);
            self.close();
        }
    }

    fn show_recent(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            title(ui, "Recent recordings");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Ok(f) = default_folder()
                    && f.is_dir()
                    && ui.button("Open folder").clicked()
                {
                    self.me.ask(Do::OpenFolder(f));
                    self.close();
                }
            });
        });
        let list = lock(&self.recent).clone();
        match list {
            None => waiting(ui, "Looking…"),
            Some(l) if l.is_empty() => drop(ui.label(dim("Your recordings will show up here."))),
            Some(l) => {
                ui.spacing_mut().item_spacing.y = 2.0;
                for o in &l {
                    if recording(ui, o).clicked() {
                        self.me.ask(Do::Edit(o.path.clone()));
                        self.close();
                    }
                }
            }
        }
    }

    fn setup(&mut self, ui: &mut Ui) {
        if !lock(&self.me.settings).setup_seen {
            ui.label(RichText::new("Welcome to Swoomo").font(strong(18.0)));
            ui.label(dim("Record your screen, and zooms follow your clicks. This is what works on your desktop:"));
            ui.add_space(2.0);
            self.show_checks(ui);
            ui.add_space(4.0);
            heading(ui, "SHORTCUTS");
            self.edit_shortcuts(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary(ui, "Get started").clicked() {
                    self.close();
                }
            });
            return;
        }
        title(ui, "Settings");
        let before = self.page;
        segments(ui, &mut self.page, &[(Page::Recording, "Recording"), (Page::Shortcuts, "Shortcuts"), (Page::Desktop, "Your desktop")]);
        if before != self.page && self.rebind.take().is_some() {
            self.restart_shortcuts();
        }
        ui.add_space(4.0);
        // All pages are equally high, so nothing jumps.
        ui.allocate_ui(vec2(ui.available_width(), 200.0), |ui| {
            ui.set_min_height(200.0);
            match self.page {
                Page::Recording => self.about_recording(ui),
                Page::Shortcuts => self.edit_shortcuts(ui),
                Page::Desktop => self.show_checks(ui),
            }
        });
    }

    fn about_recording(&mut self, ui: &mut Ui) {
        if let Ok(f) = default_folder() {
            heading(ui, "FOLDER");
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if f.is_dir() && ui.button("Open").clicked() {
                        self.me.ask(Do::OpenFolder(f.clone()));
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(at_home(&f)).truncate()));
                });
            });
            ui.add_space(6.0);
        }
        heading(ui, "THE BAR");
        ui.label(dim("While you record a screen or an area, the bar hides, so it is not in your video."));
        if self.x11 || self.cover(ui.ctx()).is_some() {
            ui.label(dim("Pull the six dots to move it. A double click on them brings it back to the bottom."));
        } else {
            ui.label(dim("Pull the six dots to move it. On Wayland, your desktop decides where it appears."));
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| ui.label(dim(concat!("Swoomo ", env!("CARGO_PKG_VERSION")))));
    }

    fn show_checks(&self, ui: &mut Ui) {
        match lock(&self.checks).clone() {
            None => waiting(ui, "Checking…"),
            Some(all) => all.iter().for_each(|c| show_check(ui, c)),
        }
    }

    fn edit_shortcuts(&mut self, ui: &mut Ui) {
        let (t, p) = {
            let s = lock(&self.me.settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        for (which, name, keys) in [(Rebind::Toggle, "Start or stop", &t), (Rebind::Pause, "Pause or resume", &p)] {
            ui.horizontal(|ui| {
                column(ui, name, vec2(130.0, 28.0));
                let waiting = self.rebind == Some(which);
                let text = if waiting { RichText::new("Press the new keys…").color(ACCENT) } else { RichText::new(keys) };
                if ui.button(text).on_hover_text("Click to change").clicked() {
                    self.rebind = if waiting { None } else { Some(which) };
                    // Reserved keys would not reach this window.
                    self.shortcuts = None;
                }
            });
        }
        if let Some(which) = self.rebind {
            self.wait_for_keys(ui, which);
            return;
        }
        if self.shortcuts.is_none() {
            self.restart_shortcuts();
        }
        match self.shortcuts.as_ref().map(|s| s.way.clone()) {
            Some(Way::Working) | None => drop(ui.label(dim("They work in every app while Swoomo is open."))),
            Some(Way::InGnome) => drop(ui.horizontal(|ui| {
                ui.label(dim("They are in GNOME's keyboard settings."));
                if ui.small_button("Remove them").clicked() {
                    self.report(gnome::remove());
                    self.restart_shortcuts();
                }
            })),
            Some(Way::AddToGnome) => {
                ui.label(dim("On Wayland, only GNOME itself can offer shortcuts. Swoomo can add these two to GNOME's keyboard settings. Your own shortcuts stay as they are."));
                if ui.button("Add them to GNOME").clicked() {
                    self.add_to_gnome();
                    self.restart_shortcuts();
                }
            }
            Some(Way::ByHand) => {
                let command = format!("\"{}\" record toggle", lasting_command().display());
                ui.label(dim("This desktop gives apps no shortcuts. In its keyboard settings, you can add one that runs this command:"));
                copy_command(ui, &command, "Copy");
            }
            Some(Way::Failed(why)) => drop(ui.label(RichText::new(why).color(YELLOW))),
        }
    }

    fn wait_for_keys(&mut self, ui: &mut Ui, which: Rebind) {
        let pressed = ui.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, modifiers, .. } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        let Some((key, m)) = pressed else { return };
        // This press belongs to the shortcut, so Escape must not close anything.
        ui.input_mut(|i| i.events.clear());
        self.rebind = None;
        let mut keys = String::new();
        for (on, name) in [(m.ctrl, "Ctrl+"), (m.alt, "Alt+"), (m.shift, "Shift+")] {
            if on {
                keys += name;
            }
        }
        keys += key.name();
        if key != Key::Escape {
            match crate::shortcuts::Keys::parse(&keys) {
                Ok(k) => self.change(|s| *(if which == Rebind::Toggle { &mut s.toggle_key } else { &mut s.pause_key }) = k.to_string()),
                Err(e) => self.me.fail(&format!("{keys} cannot be a shortcut: {e:#}")),
            }
        }
        self.restart_shortcuts();
        if gnome::added() && !self.x11 {
            self.add_to_gnome();
        }
    }

    fn add_to_gnome(&self) {
        let (t, p) = {
            let s = lock(&self.me.settings);
            (s.toggle_key.clone(), s.pause_key.clone())
        };
        self.report(gnome::add(&t, &p));
    }

    fn report(&self, r: anyhow::Result<()>) {
        if let Err(e) = r {
            self.me.fail(&format!("{e:#}"));
        }
    }

    fn offer_recovery(&mut self, ui: &mut Ui, v: &View) {
        title(ui, if v.unfinished.len() == 1 { "A recording was interrupted" } else { "Some recordings were interrupted" });
        ui.label(dim("Nearly all of it can usually be saved."));
        for p in v.unfinished.iter().take(3) {
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, "Recover").clicked() {
                        self.me.ask(Do::Recover(p.clone()));
                    }
                    if ui.button("Not now").clicked() {
                        self.me.ask(Do::IgnoreUnfinished);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(name).truncate()));
                });
            });
        }
    }

    /// A finished recording that the editor could not simply open.
    fn done(&mut self, ui: &mut Ui, d: &Done) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, GREEN.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, GREEN);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(d.project.file_stem().unwrap_or_default().to_string_lossy()).font(strong(13.5)));
                ui.label(dim(format!("Saved, {}", clock(d.seconds))));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, "Close").clicked() {
                    self.me.ask(Do::Dismiss);
                }
            });
        });
        if let Some(n) = &d.note {
            ui.label(RichText::new(n).size(12.5).color(YELLOW));
        }
        match &d.mp4 {
            Mp4::Working(p) => drop(ui.horizontal(|ui| {
                ui.set_height(34.0);
                ui.label("Saving the MP4");
                let bar = egui::ProgressBar::new(*p).desired_width(ui.available_width() - 76.0).fill(ACCENT);
                ui.add(bar.text(RichText::new(format!("{:.0}%", p * 100.0)).color(TEXT)));
                if ui.button("Cancel").clicked() {
                    self.me.ask(Do::Cancel);
                }
            })),
            Mp4::Saved(path) => {
                ui.horizontal(|ui| {
                    if primary(ui, "Play the video").clicked() {
                        self.me.ask(Do::OpenFolder(path.clone()));
                    }
                    self.folder_and_delete(ui, d);
                });
                ui.label(dim(format!("Saved as {}", path.display())));
            }
            other => {
                if let Mp4::Failed(why) = other {
                    ui.label(RichText::new(format!("The MP4 could not be saved: {why}")).color(RED));
                }
                ui.horizontal(|ui| {
                    if primary(ui, "Edit").clicked() {
                        self.me.ask(Do::Edit(d.project.clone()));
                    }
                    if ui.button("Save MP4").clicked() {
                        self.me.ask(Do::SaveMp4);
                    }
                    self.folder_and_delete(ui, d);
                });
            }
        }
    }

    fn folder_and_delete(&mut self, ui: &mut Ui, d: &Done) {
        if !self.sure {
            if ui.button("Open folder").clicked()
                && let Some(p) = d.project.parent()
            {
                self.me.ask(Do::OpenFolder(p.to_owned()));
            }
            self.sure = ui.button("Delete").clicked();
            return;
        }
        if ui.button(RichText::new("Delete for good").color(RED)).clicked() {
            self.sure = false;
            self.me.ask(Do::Delete);
        }
        if ui.button("Keep").clicked() {
            self.sure = false;
        }
        if matches!(d.mp4, Mp4::Saved(_)) {
            ui.label(dim("The MP4 stays."));
        }
    }
}

/// "~/Videos/Swoomo" is easier to read than the whole path.
fn at_home(f: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").filter(|h| !h.is_empty());
    match home.and_then(|h| f.strip_prefix(h).ok().map(|r| r.display().to_string())) {
        Some(rest) => format!("~/{rest}"),
        None => f.display().to_string(),
    }
}

/// One line of the recent recordings.
fn recording(ui: &mut Ui, o: &Old) -> egui::Response {
    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
    named(&b, &format!("Edit {}", o.name), None);
    let over = ui.ctx().animate_bool(b.id, b.hovered() || b.has_focus());
    let p = ui.painter();
    p.rect_filled(r, 10.0, HOVER.gamma_multiply(over * 0.8));
    let frame = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(92.0, 52.0));
    p.rect_filled(frame, 6.0, BG);
    match &o.picture {
        Some(t) => {
            let size = t.resolution_vec2();
            let k = (frame.width() / size.x).min(frame.height() / size.y);
            egui::Image::new((t.id(), size)).corner_radius(6.0).paint_at(ui, Rect::from_center_size(frame.center(), size * k));
        }
        None => icon(p, Icon::Screen, frame.center(), 18.0, LINE),
    }
    let left = frame.right() + 12.0;
    let name = egui::WidgetText::from(RichText::new(&o.name).font(strong(13.0)));
    let g = name.into_galley(ui, Some(egui::TextWrapMode::Truncate), r.right() - left - 44.0, egui::TextStyle::Body);
    let p = ui.painter();
    p.galley(pos2(left, r.center().y - g.size().y - 1.0), g, TEXT);
    p.text(pos2(left, r.center().y + 3.0), egui::Align2::LEFT_TOP, format!("{}   {}", clock(o.seconds), o.when), FontId::proportional(12.0), DIM);
    p.text(pos2(r.right() - 12.0, r.center().y), egui::Align2::RIGHT_CENTER, "Edit", FontId::proportional(12.5), TEXT.gamma_multiply(over));
    focus_ring(ui, &b, 10);
    b
}

fn show_check(ui: &mut Ui, c: &Check) {
    let color = match c.level {
        Level::Good => GREEN,
        Level::Limited => YELLOW,
        Level::Missing => RED,
    };
    ui.horizontal_top(|ui| {
        // As high as the first line beside them.
        let high = ui.fonts_mut(|f| f.row_height(&FontId::proportional(12.5)));
        let (r, _) = ui.allocate_exact_size(vec2(12.0, high), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        column(ui, c.name, vec2(72.0, high));
        ui.vertical(|ui| {
            ui.add(egui::Label::new(dim(&c.text)).wrap());
            if let Some(command) = &c.command {
                copy_command(ui, command, "Copy the command");
            }
        });
    });
}

fn copy_command(ui: &mut Ui, command: &str, button: &str) {
    ui.horizontal(|ui| {
        if ui.small_button(button).clicked() {
            ui.ctx().copy_text(command.to_owned());
        }
        ui.add(egui::Label::new(RichText::new(command).monospace().size(11.0).color(DIM)).truncate());
    });
}

/// A name at the left of a row, as wide as the others.
fn column(ui: &mut Ui, text: &str, size: Vec2) {
    let (r, label) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, text, FontId::proportional(13.0), TEXT);
    label.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
}

fn waiting(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.add(egui::Spinner::new().size(14.0).color(ACCENT));
        ui.label(dim(text));
    });
}

fn line(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, LINE));
}

/// Returns true when the user closes it.
fn message(ui: &mut Ui, text: &str) -> bool {
    let mut close = false;
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 10.0, RED.gamma_multiply(0.2));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "!", strong(13.0), RED);
        ui.scope(|ui| {
            ui.set_width(ui.available_width() - 40.0);
            ui.add(egui::Label::new(text).wrap());
        });
        close = icon_button(ui, Icon::Close, "Close this message").clicked();
    });
    close
}

/// Keeps the two margins from drifting apart: the window above must not cover
/// the bar.
const _: () = assert!(MARGIN < bar::MARGIN);
