//! What opens above the bar, in a window of its own. So the bar itself never
//! moves or changes size.

use crate::app::{App, app_name};
use crate::bar::{self, Panel};
use crate::engine::{Do, Done, Mp4, Stage, View, lock};
use crate::icons::{Icon, icon};
use crate::recent::Old;
use crate::settings::Source;
use crate::settings_window::{self, SettingsWindow, line, waiting};
use crate::theme::{choice, colors, cut_off, dim, focus_ring, icon_button, named, primary, segments, strong, title};
use crate::tray::clock;
use crate::words::{bar as w, numbers};
use eframe::egui::{self, FontId, Key, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, Vec2, ViewportCommand, ViewportId, WindowLevel, pos2, vec2};
use std::time::{Duration, Instant};
use swoomo_control::recordings_folder;

/// See-through room around it for the shadow, and its distance to the bar.
const MARGIN: f32 = 14.0;
/// With less room than this beside the bar, it covers the bar.
const LOW: f32 = 260.0;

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
    /// A window of the desktop is open on top of it.
    busy: bool,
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
        // U4. The most that the card can have here.
        let edge = margin.max(8.0);
        let room = around.map_or_else(|| self.screen(ctx) - Vec2::splat(2.0 * edge), |(free, at)| {
            let beside = (at.top() - free.top()).max(free.bottom() - at.bottom()) - MARGIN - edge;
            vec2(free.width() - 2.0 * edge, if beside < LOW { free.height() - 2.0 * edge } else { beside })
        });
        let place = around.map(|(free, at)| {
            let x = self.panel_x.filter(|_| self.panel.is_some()).map_or(at.center().x, |x| at.left() + x - bar.left());
            let gap = MARGIN - margin;
            let left = (x - size.x / 2.0).clamp(free.left(), (free.right() - size.x).max(free.left()));
            let (over, under) = (at.top() - gap - size.y, at.bottom() + gap);
            pos2(left, if over >= free.top() || under + size.y > free.bottom() { over.max(free.top()) } else { under })
        });
        let busy = self.settings.as_ref().is_some_and(SettingsWindow::is_busy);
        if std::mem::replace(&mut pop.busy, busy) && !busy {
            // It wants the keyboard back, and has to wait for it.
            (pop.asked, pop.used, pop.lost) = (false, false, None);
        }
        let mut b = egui::ViewportBuilder::default()
            .with_title("Swoomo")
            .with_app_id("swoomo")
            .with_decorations(false)
            .with_transparent(true)
            .with_window_level(if busy { WindowLevel::Normal } else { WindowLevel::AlwaysOnTop })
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
            let used = self.card(ctx, p + Vec2::splat(margin), v, room, pop.size.is_some());
            ctx.input(|i| (used, i.viewport().focused == Some(true), i.key_pressed(Key::Escape), false))
        } else {
            ctx.show_viewport_immediate(id, b, |ui, _| {
                let used = self.card(ui.ctx(), pos2(margin, margin), v, room, true);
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
            if !pop.asked && !busy {
                pop.asked = true;
                ctx.send_viewport_cmd_to(id, ViewportCommand::Focus);
            }
        }
        let first = !lock(&self.me.settings).setup_seen;
        if escape || closed {
            if self.panel.is_some() { self.close() } else { lock(&self.me.view).error = None }
        }
        // A click anywhere else closes a panel, but not a message, and nothing
        // that waits for another window.
        let stays = first || busy;
        if here || ctx.input(|i| i.viewport().focused == Some(true)) {
            (pop.used, pop.lost) = (true, None);
        } else if pop.used && self.panel.is_some() && !stays {
            // Between two windows, neither has the keyboard for a moment.
            if pop.lost.get_or_insert_with(Instant::now).elapsed() > Duration::from_millis(150) {
                self.close();
            }
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        // GNOME leaves the keyboard here after a click on an empty desktop.
        if let (true, Some((_, at)), Some(p)) = (self.panel.is_some() && !stays, around, place)
            && self.pressed_beside(ctx, &[at, Rect::from_min_size(p, size)])
        {
            self.close();
        }
        self.pop = Some(pop);
        inside.map(|p| Rect::from_min_size(p, size).shrink(margin))
    }

    /// The panel itself, at most as large as `room`. Returns its size.
    fn card(&mut self, ctx: &egui::Context, at: Pos2, v: &View, room: Vec2, seen: bool) -> Vec2 {
        let area = egui::Area::new(egui::Id::unique("above")).fixed_pos(at).constrain(false);
        let shown = area.show(ctx, |ui| {
            if !seen {
                ui.set_invisible();
            }
            let shadow = ui.visuals().popup_shadow;
            let round = if self.composited { 14 } else { 0 };
            let frame = egui::Frame::new().fill(colors().panel).stroke(Stroke::new(1.0, colors().line)).corner_radius(round).shadow(shadow);
            // The area itself offers only what the last picture needed.
            let all = UiBuilder::new().max_rect(Rect::from_min_size(at, room));
            ui.scope_builder(all, |ui| frame.show(ui, |ui| self.contents(ui, v, room - Vec2::splat(2.0), round)).response.rect.size()).inner
        });
        shown.inner
    }

    fn contents(&mut self, ui: &mut Ui, v: &View, mut room: Vec2, round: u8) {
        let panel = self.panel.filter(|_| matches!(v.stage, Stage::Ready | Stage::Done(_)));
        let welcome = !lock(&self.me.settings).setup_seen;
        if let (Some(Panel::Settings), false, Some(s)) = (panel, welcome, &mut self.settings) {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(e) = &v.error {
                ui.set_max_width(room.x.min(settings_window::SIZE.x));
                let shown = egui::Frame::new().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| message(ui, e));
                if shown.inner {
                    lock(&self.me.view).error = None;
                }
                room.y -= shown.response.rect.height();
            }
            if s.within(room, round).show(ui, &self.me.settings) {
                self.close();
            }
            return;
        }
        let wide: f32 = match panel {
            Some(Panel::Countdown) => 260.0,
            Some(Panel::Microphones | Panel::Cameras | Panel::Source) => 360.0,
            Some(Panel::Videos | Panel::Recent) => 420.0,
            Some(Panel::Settings) => 460.0,
            None => 440.0,
        };
        let inside = |ui: &mut Ui| {
            ui.set_width(wide.min(room.x - 32.0));
            if let Some(e) = &v.error {
                if message(ui, e) {
                    lock(&self.me.view).error = None;
                }
                if panel.is_some() || !matches!(v.stage, Stage::Ready) || !v.unfinished.is_empty() {
                    line(ui);
                }
            }
            self.panel(ui, panel, v, room.y);
        };
        // What fades out at the ends is square, so it stays inside the round
        // corners.
        let frame = |margin: f32| egui::Frame::new().inner_margin(margin);
        frame(5.0).show(ui, |ui| ScrollArea::vertical().max_height(room.y - 10.0).show(ui, |ui| frame(11.0).show(ui, inside)));
    }

    fn panel(&mut self, ui: &mut Ui, panel: Option<Panel>, v: &View, high: f32) {
        match (panel, &v.stage) {
            (Some(Panel::Source), _) => self.sources(ui, high),
            (Some(Panel::Microphones), _) => self.pick_microphone(ui),
            (Some(Panel::Cameras), _) => self.pick_camera(ui),
            (Some(Panel::Countdown), _) => self.pick_countdown(ui),
            (Some(Panel::Videos), _) => self.show_videos(ui, high),
            (Some(Panel::Recent), _) => self.show_recent(ui),
            (Some(Panel::Settings), _) => {
                if self.settings.as_mut().is_some_and(|s| s.welcome(ui, &self.me.settings)) {
                    self.close();
                }
            }
            (None, Stage::Done(d)) => self.done(ui, d),
            (None, Stage::Ready) if !v.unfinished.is_empty() => self.offer_recovery(ui, v),
            _ => {}
        }
    }

    fn sources(&mut self, ui: &mut Ui, high: f32) {
        if !self.x11 {
            title(ui, w().screen);
            ui.checkbox(&mut self.ask, w().share_again);
            ui.label(dim(w().share_about));
            return;
        }
        title(ui, w().choose_window);
        self.look_for_windows(ui.ctx());
        if self.windows.is_empty() {
            ui.label(dim(w().no_window));
        }
        // The title and the text below it stay in sight.
        ScrollArea::vertical().id_salt("windows").max_height(300.0_f32.min(high - 110.0)).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for one in self.windows.clone() {
                let on = self.window.as_ref().is_some_and(|c| c.id == one.id);
                let app = app_name(&one);
                let text = if one.title.is_empty() || one.title == app { app } else { format!("{app}: {}", one.title) };
                if choice(ui, &text, on).clicked() {
                    self.pick(Some(one));
                    self.change(|s| s.source = Source::Window);
                    self.close();
                }
            }
        });
        ui.label(dim(w().minimised));
    }

    fn pick_microphone(&mut self, ui: &mut Ui) {
        title(ui, w().microphone);
        let list = lock(&self.microphones).clone();
        let (on, now) = {
            let s = lock(&self.me.settings);
            (s.microphone, s.microphone_id.clone())
        };
        let mut picked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let main = list.iter().find(|d| d.is_default).map_or(w().like_desktop.into(), |d| (w().like_desktop_now)(&d.name));
            if choice(ui, &main, on && now.is_none()).clicked() {
                picked = Some((true, None));
            }
            for d in &list {
                if choice(ui, &d.name, on && now.as_ref() == Some(&d.id)).clicked() {
                    picked = Some((true, Some(d.id.clone())));
                }
            }
            if choice(ui, w().no_microphone, !on).clicked() {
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
        title(ui, w().camera);
        let Some(list) = lock(&self.cameras).clone() else { return waiting(ui, w().looking) };
        let (on, now) = {
            let s = lock(&self.me.settings);
            (s.camera, s.camera_name.clone())
        };
        if list.is_empty() {
            ui.label(dim(w().no_camera_found));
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
            if choice(ui, w().no_camera, !on).clicked() {
                picked = Some((false, now.clone()));
            }
        });
        if let Some(p) = picked {
            self.change(|s| (s.camera, s.camera_name) = p);
            self.close();
        }
    }

    fn pick_countdown(&mut self, ui: &mut Ui) {
        title(ui, w().countdown);
        let before = lock(&self.me.settings).countdown;
        let mut now = before;
        let names = [3, 5, 10].map(|n| (n, (w().seconds_long)(n)));
        let mut all = vec![(0, w().none)];
        all.extend(names.iter().map(|(n, name)| (*n, name.as_str())));
        segments(ui, &mut now, &all);
        ui.label(dim(w().countdown_about));
        if now != before {
            self.change(|s| s.countdown = now);
            self.close();
        }
    }

    fn show_recent(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_height(30.0);
            title(ui, w().recent);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Ok(f) = recordings_folder()
                    && f.is_dir()
                    && ui.button(w().open_folder).clicked()
                {
                    self.me.ask(Do::OpenFolder(f));
                    self.close();
                }
            });
        });
        let list = lock(&self.recent).clone();
        match list {
            None => waiting(ui, w().looking),
            Some(l) if l.is_empty() => drop(ui.label(dim(w().no_recordings))),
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

    fn offer_recovery(&mut self, ui: &mut Ui, v: &View) {
        title(ui, &(w().interrupted)(v.unfinished.len()));
        ui.label(dim(w().interrupted_about));
        for p in v.unfinished.iter().take(3) {
            ui.horizontal(|ui| {
                ui.set_height(32.0);
                let name = p.file_stem().unwrap_or_default().to_string_lossy();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, w().recover).clicked() {
                        self.me.ask(Do::Recover(p.clone()));
                    }
                    if ui.button(w().not_now).clicked() {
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
            ui.painter().circle_filled(r.center(), 14.0, colors().green.gamma_multiply(0.18));
            icon(ui.painter(), Icon::Check, r.center(), 17.0, colors().green);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(RichText::new(d.project.file_stem().unwrap_or_default().to_string_lossy()).font(strong(13.5)));
                ui.label(dim((w().saved)(&clock(d.seconds))));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Close, w().close).clicked() {
                    self.me.ask(Do::Dismiss);
                }
            });
        });
        if let Some(n) = &d.note {
            ui.label(RichText::new(n).size(12.5).color(colors().yellow));
        }
        match &d.mp4 {
            Mp4::Working(p) => drop(ui.horizontal(|ui| {
                ui.set_height(34.0);
                ui.label(w().saving_mp4);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(w().cancel).clicked() {
                        self.me.ask(Do::Cancel);
                    }
                    // Beside the bar, because no colour can be read on all of it.
                    ui.add_sized([40.0, 20.0], egui::Label::new(dim(numbers().percent(*p))));
                    ui.add(egui::ProgressBar::new(*p).desired_height(8.0).fill(colors().accent));
                });
            })),
            Mp4::Saved(path) => {
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, w().play).clicked() {
                        self.me.ask(Do::OpenFolder(path.clone()));
                    }
                    self.folder_and_delete(ui, d);
                });
                ui.label(dim((w().saved_as)(&path.display().to_string())));
            }
            other => {
                if let Mp4::Failed(why) = other {
                    ui.label(RichText::new((w().mp4_failed)(why)).color(colors().red));
                }
                ui.horizontal_wrapped(|ui| {
                    if primary(ui, w().edit).clicked() {
                        self.me.ask(Do::Edit(d.project.clone()));
                    }
                    if ui.button(w().save_mp4).clicked() {
                        self.me.ask(Do::SaveMp4);
                    }
                    self.folder_and_delete(ui, d);
                });
            }
        }
    }

    fn folder_and_delete(&mut self, ui: &mut Ui, d: &Done) {
        if !self.sure {
            if ui.button(w().open_folder).clicked()
                && let Some(p) = d.project.parent()
            {
                self.me.ask(Do::OpenFolder(p.to_owned()));
            }
            self.sure = ui.button(w().delete).clicked();
            return;
        }
        if ui.button(RichText::new(w().delete_for_good).color(colors().red)).clicked() {
            self.sure = false;
            self.me.ask(Do::Delete);
        }
        if ui.button(w().keep).clicked() {
            self.sure = false;
        }
        if matches!(d.mp4, Mp4::Saved(_)) {
            ui.label(dim(w().mp4_stays));
        }
    }
}

/// One line of the recent recordings.
fn recording(ui: &mut Ui, o: &Old) -> egui::Response {
    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
    named(&b, &(w().edit_this)(&o.name), None);
    let over = ui.ctx().animate_bool(b.id, b.hovered() || b.has_focus());
    let p = ui.painter();
    p.rect_filled(r, 10.0, colors().hover.gamma_multiply(over * 0.8));
    let frame = Rect::from_min_size(r.min + vec2(5.0, 5.0), vec2(92.0, 52.0));
    p.rect_filled(frame, 6.0, colors().field);
    match &o.picture {
        Some(t) => {
            let size = t.resolution_vec2();
            let k = (frame.width() / size.x).min(frame.height() / size.y);
            egui::Image::new((t.id(), size)).corner_radius(6.0).paint_at(ui, Rect::from_center_size(frame.center(), size * k));
        }
        None => icon(p, Icon::Screen, frame.center(), 18.0, colors().line),
    }
    let left = frame.right() + 12.0;
    let edit = p.layout_no_wrap(w().edit.into(), FontId::proportional(12.5), colors().text.gamma_multiply(over));
    let g = cut_off(ui, &o.name, strong(13.0), colors().text, r.right() - left - edit.size().x - 22.0);
    let p = ui.painter();
    p.galley(pos2(left, r.center().y - g.size().y - 1.0), g, colors().text);
    p.text(pos2(left, r.center().y + 3.0), egui::Align2::LEFT_TOP, format!("{}   {}", clock(o.seconds), o.when()), FontId::proportional(12.0), colors().dim);
    p.galley(pos2(r.right() - 12.0 - edit.size().x, r.center().y - edit.size().y / 2.0), edit, colors().text);
    focus_ring(ui, &b, 10);
    b
}

/// Returns true when the user closes it.
fn message(ui: &mut Ui, text: &str) -> bool {
    let mut close = false;
    // The first line stands between the sign and the button to close it.
    const HIGH: f32 = 32.0;
    ui.horizontal_top(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(22.0, HIGH), Sense::hover());
        ui.painter().circle_filled(r.center(), 10.0, colors().red.gamma_multiply(0.2));
        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "!", strong(13.0), colors().red);
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 40.0);
            ui.add_space((HIGH - ui.text_style_height(&egui::TextStyle::Body)) / 2.0);
            ui.add(egui::Label::new(text).wrap());
        });
        close = icon_button(ui, Icon::Close, w().close_message).clicked();
    });
    close
}

/// Keeps the two margins from drifting apart: the window above must not cover
/// the bar.
const _: () = assert!(MARGIN < bar::MARGIN);
