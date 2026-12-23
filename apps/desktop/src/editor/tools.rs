//! The row of tools above the timeline, and the keys for all of them.

use super::Editor;
use super::camera::VIEWS;
use super::chosen::{Chosen, Thing};
use super::crop::Cropping;
use super::timeline::{Strip, clock, in_row};
use super::zoom;
use crate::theme::{self, BG, DIM, Icon, LINE, PANEL, dim, icon_button, repeats, tool};
use eframe::egui::{self, Key, Modifiers, RichText, Stroke, Ui, vec2};
use swoomo_motion::LEAD;
use swoomo_project::Marker;

/// Below this width, the tools show no names.
const WIDE: f32 = 1180.0;
/// Below this one, two of the four jump buttons are left out as well.
const NARROW: f32 = 900.0;
const FRAME: i64 = 16_666_667;
const SECOND: i64 = 1_000_000_000;
/// The speeds that [ and ] go through.
const SPEEDS: [f32; 9] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 8.0];

/// For the list of keys.
const KEYS: [(&str, &str); 25] = [
    ("Space or K", "Play and pause"),
    ("← and →", "One second back and on"),
    (", and .", "One picture back and on"),
    ("↑ and ↓", "The cut, marker, zoom or camera part before and after"),
    ("Home and End", "Start and end"),
    ("C", "Cut the strip you clicked last, at the white line"),
    ("Shift+C", "Cut that strip at every marker"),
    ("S", "Scissors: cut where you click"),
    ("Ctrl or Shift and click", "Choose one more, or all up to there"),
    ("Pull over a free place", "Choose all that the box touches"),
    ("Ctrl+A", "Choose all segments, or all like the one you chose last"),
    ("X or Delete", "Delete all that is chosen. Camera parts are only hidden"),
    ("[ and ]", "Chosen segments slower and faster"),
    ("Z", "Zoom in at the white line"),
    ("Shift+Z", "All automatic zooms away, and back again"),
    ("M", "Set or remove a marker at the white line"),
    ("1, 2, 3 and 4", "Camera part: small box, alone, side by side, hidden"),
    ("+ and −", "See the timeline closer and wider"),
    ("F", "See the whole timeline"),
    ("Mouse wheel", "Move along the timeline, with Ctrl closer"),
    ("Alt while pulling", "Do not snap to cuts and markers"),
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Shift+Z", "Redo"),
    ("Esc", "Put the scissors away, choose nothing"),
    ("Ctrl+/", "This list"),
];

impl Editor {
    /// What a key means: all that is chosen, or else what is under the white
    /// line in the strip that was clicked last.
    fn meant(&self) -> Chosen {
        let mut all = self.timeline.chosen.clone();
        if let Some(o) = self.open.as_ref().filter(|_| all.is_empty()) {
            let part = self.part().filter(|_| self.timeline.strip == Strip::Camera);
            all.set(part.map_or(Thing::Clip(o.cuts.at(o.transport.now())), Thing::Part));
        }
        all
    }

    /// L5. The camera part in the settings: the one that was chosen last, or
    /// the one under the white line.
    pub(super) fn part(&self) -> Option<usize> {
        let o = self.open.as_ref().filter(|o| o.movie.has_camera())?;
        match self.timeline.chosen.last() {
            Some(Thing::Part(i)) if i < self.edit.camera.parts.len() => Some(i),
            _ => Some(self.edit.camera.at(o.at())),
        }
    }

    /// `t` counts in the video.
    pub(super) fn cut_at(&mut self, strip: Strip, t: i64) {
        let Some(o) = &self.open else { return };
        if strip == Strip::Camera && o.movie.has_camera() {
            if let Some(i) = self.edit.camera.cut(o.cuts.recording(t.min(o.cuts.length() - 1))) {
                // The next keys are for what comes from here on.
                self.timeline.chosen.set(Thing::Part(i));
                self.timeline.menu = false;
                // The scissors can be far from the white line, and one should
                // see what the settings change.
                if !o.transport.playing() {
                    self.jump(t);
                }
            }
            return;
        }
        let mut c = (*o.cuts).clone();
        if c.cut(t) {
            self.timeline.chosen.clear();
            self.set_cuts(c);
        }
    }

    /// E1. Cuts the strip that was clicked last at these moments of the
    /// recording.
    pub(super) fn cut_there(&mut self, at: &[i64]) {
        let Some(o) = &self.open else { return };
        let mut cuts = (*o.cuts).clone();
        let done = if self.timeline.strip == Strip::Camera && o.movie.has_camera() {
            let camera = &mut self.edit.camera;
            at.iter().filter(|t| cuts.video(**t).is_some() && camera.cut(**t).is_some()).count()
        } else {
            at.iter().filter(|t| cuts.cut_there(**t)).count()
        };
        if done == 0 {
            self.message = Some(if at.len() == 1 { "It is cut here already." } else { "It is cut at every marker already." }.into());
            return;
        }
        // The others have new numbers now.
        self.timeline.chosen.retain(|t| matches!(t, Thing::Marker(_)));
        self.timeline.menu = false;
        self.set_cuts(cuts);
    }

    pub(super) fn cut_at_markers(&mut self) {
        let all: Vec<i64> = self.edit.markers.iter().map(|m| m.t).collect();
        if all.is_empty() {
            self.message = Some("There are no markers yet. M sets one at the white line.".into());
            return;
        }
        self.cut_there(&all);
    }

    /// E17. Deletes all that is chosen, in one step.
    pub(super) fn delete_chosen(&mut self) {
        let (what, zooms) = (self.meant(), self.zooms());
        let Some(o) = &self.open else { return };
        let mut cuts = (*o.cuts).clone();
        if !what.delete(&mut self.edit, &mut cuts, &zooms) {
            self.message = Some(if cuts.clips().len() == 1 { "This is the only segment left. Cut it first, then delete a part of it." } else { "One segment has to stay. Click it with Ctrl, and it is no longer chosen." }.into());
            return;
        }
        // A camera part is still there, only hidden. A key can bring it back.
        self.timeline.chosen.retain(|t| matches!(t, Thing::Part(_)));
        self.timeline.menu = false;
        self.set_cuts(cuts);
    }

    /// E17. All segments, or all in the row of what was chosen last.
    fn choose_all(&mut self) {
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        let parts = if o.movie.has_camera() { &self.edit.camera.parts[..] } else { &[] };
        let like = self.timeline.chosen.last().unwrap_or(Thing::Clip(0));
        let row = in_row(like, &o.cuts, &zooms, &self.edit.markers, parts);
        self.timeline.menu = false;
        self.timeline.chosen.clear();
        self.timeline.chosen.add(row.into_iter().map(|r| r.0));
    }

    /// Z1. Whether there are automatic zooms, also hidden ones.
    fn has_automatic(&self) -> bool {
        self.edit.zooms.as_ref().map_or(self.auto.as_ref().is_some_and(|a| !a.1.is_empty()), |z| z.iter().any(|z| z.auto))
    }

    /// Z1. Hides all automatic zooms, or brings the same ones back.
    fn automatic(&mut self) {
        if !self.has_automatic() {
            self.message = Some(if self.edit.zooms.is_some() { "There are no automatic zooms any more. \"Make zooms again\" in the settings brings them back." } else { "This recording has no automatic zooms." }.into());
            return;
        }
        self.edit.auto_zoom = !self.edit.auto_zoom;
        self.leave_hidden();
    }

    /// Z1. Hidden zooms are not chosen any more.
    pub(super) fn leave_hidden(&mut self) {
        let zooms = self.zooms();
        self.timeline.chosen.retain(|t| !matches!(t, Thing::Zoom(i) if zooms.all.get(i).is_none_or(|z| z.auto && !zooms.auto)));
    }

    /// Z3. Adds a zoom that starts `lead` before this moment of the video.
    pub(super) fn add_zoom(&mut self, t: i64, lead: i64) {
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        let t = t.min(o.cuts.length() - 1);
        self.timeline.menu = true;
        if let Some(i) = zooms.at(t) {
            self.timeline.chosen.set(Thing::Zoom(i));
            return;
        }
        let Some(place) = zooms.free(t, lead, o.cuts.length()) else {
            self.timeline.menu = false;
            self.message = Some("There is no room for another zoom here.".into());
            return;
        };
        let (all, i) = zooms.with_new(&place, &o.cuts);
        self.set_zooms(all, Some(i));
        self.timeline.chosen.set(Thing::Zoom(i));
        // One should see it.
        let there = zoom::arrives(&place);
        let waits = self.open.as_ref().is_some_and(|o| !o.transport.playing() && o.transport.now() < there);
        if waits || lead == 0 {
            self.jump(there);
        }
    }

    /// Each of the chosen segments, or the one under the white line, gets the
    /// next speed.
    fn other_speed(&mut self, faster: bool) {
        let Some(o) = &self.open else { return };
        let mut c = (*o.cuts).clone();
        let mut which = self.timeline.chosen.numbers(Thing::Clip);
        if which.is_empty() {
            which.push(c.at(o.transport.now()));
        }
        for i in which.into_iter().filter(|i| *i < o.cuts.clips().len()) {
            let now = c.clips()[i].speed;
            let to = if faster { SPEEDS.into_iter().find(|s| *s > now + 0.01) } else { SPEEDS.into_iter().rev().find(|s| *s < now - 0.01) };
            if let Some(to) = to {
                c.set_speed(i, to);
            }
        }
        self.set_cuts(c);
    }

    /// Sets a marker at the white line, or takes away the one there.
    fn marker(&mut self, name_it: bool) {
        let Some(o) = &mut self.open else { return };
        let t = o.at();
        let all = &mut self.edit.markers;
        if let Some(i) = all.iter().position(|m| (m.t - t).abs() < FRAME) {
            all.remove(i);
            self.timeline.chosen.clear();
            return;
        }
        let i = all.partition_point(|m| m.t < t);
        all.insert(i, Marker { t, name: String::new() });
        self.timeline.chosen.set(Thing::Marker(i));
        if name_it {
            o.panel.name_marker(i);
        }
    }

    fn crop(&mut self) {
        let Some(o) = &self.open else { return };
        o.transport.pause();
        self.timeline.scissors = false;
        self.cropping = Some(Cropping::new(self.edit.crop));
    }

    fn step(&mut self, back: bool) {
        if if back { self.history.undo(&mut self.edit) } else { self.history.redo(&mut self.edit) } {
            self.timeline.chosen.clear();
            if let Some(cuts) = self.open.as_ref().map(|o| o.movie.cuts(&self.edit)) {
                self.set_cuts(cuts);
            }
        }
    }

    /// Goes to the cut or marker before or after the white line.
    fn next_edge(&mut self, back: bool) {
        let (zooms, Some(o)) = (self.zooms(), &self.open) else { return };
        let (now, c) = (o.transport.now(), &o.cuts);
        let all = (0..c.clips().len()).map(|i| c.place(i).end).chain([0]).chain(self.edit.markers.iter().filter_map(|m| c.video(m.t)));
        let parts = self.edit.camera.parts.iter().filter(|_| o.movie.has_camera()).filter_map(|v| c.video(v.start));
        let all = all.chain(parts).chain(zooms.shown.iter().map(|z| z.1.start));
        let to = if back { all.filter(|t| *t < now - 1_000_000).max() } else { all.filter(|t| *t > now + 1_000_000).min() };
        if let Some(t) = to {
            self.jump(t);
        }
    }

    pub(super) fn keys(&mut self, ctx: &egui::Context) {
        if self.export.is_open() || self.deleting || self.help || ctx.text_edit_focused() {
            return;
        }
        let with = |m: Modifiers, k: Key| ctx.input_mut(|i| i.consume_key(m, k));
        // The longer one first: Ctrl+Z also matches while Shift is held.
        if with(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || with(Modifiers::COMMAND, Key::Y) {
            self.step(false);
        }
        if with(Modifiers::COMMAND, Key::Z) {
            self.step(true);
        }
        if with(Modifiers::COMMAND, Key::Slash) {
            self.help = true;
        }
        let pressed = |k: Key| with(Modifiers::NONE, k);
        // Before any button that has the focus gets it.
        if pressed(Key::Space) || pressed(Key::K) {
            self.play_or_pause();
        }
        let Some((now, length)) = self.open.as_ref().map(|o| (o.transport.now(), o.cuts.length())) else { return };
        for (key, by) in [(Key::ArrowLeft, -SECOND), (Key::ArrowRight, SECOND), (Key::Comma, -FRAME), (Key::Period, FRAME)] {
            if pressed(key) {
                self.jump(now + by);
            }
        }
        for (key, back) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
            if pressed(key) {
                self.next_edge(back);
            }
        }
        if pressed(Key::Home) {
            self.jump(0);
        }
        if pressed(Key::End)
            && let Some(o) = &self.open
        {
            o.transport.stop(length);
        }
        // The rest changes the timeline, which the crop tool hides.
        if self.cropping.is_some() {
            return;
        }
        // These two first: the plain keys also match while Shift is held.
        if with(Modifiers::SHIFT, Key::C) {
            self.cut_at_markers();
        }
        if with(Modifiers::SHIFT, Key::Z) {
            self.automatic();
        }
        if with(Modifiers::COMMAND, Key::A) {
            self.choose_all();
        }
        if pressed(Key::C) {
            self.cut_at(self.timeline.strip, now);
        }
        if pressed(Key::S) {
            self.timeline.scissors = !self.timeline.scissors;
        }
        if pressed(Key::Delete) || pressed(Key::Backspace) || pressed(Key::X) {
            self.delete_chosen();
        }
        if pressed(Key::M) {
            self.marker(false);
        }
        if pressed(Key::Z) {
            self.add_zoom(now, LEAD);
        }
        // L5.
        for (key, (view, ..)) in [Key::Num1, Key::Num2, Key::Num3, Key::Num4].into_iter().zip(VIEWS) {
            if pressed(key) {
                let chosen = self.timeline.chosen.numbers(Thing::Part);
                let meant = if chosen.is_empty() { self.part().into_iter().collect() } else { chosen };
                for i in meant {
                    self.edit.camera.parts[i].view = view;
                    self.timeline.menu = false;
                }
            }
        }
        for (key, faster) in [(Key::OpenBracket, false), (Key::CloseBracket, true)] {
            if pressed(key) {
                self.other_speed(faster);
            }
        }
        let close = self.timeline.closeness(length);
        // Plus needs Shift on many keyboards, and has its own key on some.
        if pressed(Key::Plus) || with(Modifiers::SHIFT, Key::Plus) || pressed(Key::Equals) || with(Modifiers::SHIFT, Key::Equals) {
            self.timeline.set_closeness(close + 0.12, length, now);
        }
        if pressed(Key::Minus) {
            self.timeline.set_closeness(close - 0.12, length, now);
        }
        if pressed(Key::F) {
            self.timeline.set_closeness(0.0, length, now);
        }
        if pressed(Key::Escape) {
            self.timeline.leave();
        }
    }

    pub(super) fn tools(&mut self, ui: &mut Ui, playing: bool) {
        let Some((now, length)) = self.open.as_ref().map(|o| (o.transport.now(), o.cuts.length())) else { return };
        let room = ui.available_width();
        let wide = room >= WIDE;
        let split = |ui: &mut Ui| {
            let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), egui::Sense::hover());
            ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, LINE));
        };
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            // E7. They go on as long as they are held.
            let jump = |me: &Self, ui: &mut Ui, icon, name, by: i64| {
                if (by.abs() < SECOND || room >= NARROW) && repeats(&icon_button(ui, icon, name)) {
                    me.jump(now + by);
                }
            };
            jump(self, ui, Icon::SecondBack, "One second back (←)", -SECOND);
            jump(self, ui, Icon::PictureBack, "One picture back (,)", -FRAME);
            if icon_button(ui, if playing { Icon::Pause } else { Icon::Play }, if playing { "Pause (Space)" } else { "Play (Space)" }).clicked() {
                self.play_or_pause();
            }
            jump(self, ui, Icon::PictureOn, "One picture on (.)", FRAME);
            jump(self, ui, Icon::SecondOn, "One second on (→)", SECOND);
            ui.label(RichText::new(clock(now.min(length))).monospace().size(14.0));
            ui.label(RichText::new(format!("/ {}", clock(length))).monospace().size(14.0).color(DIM));
            split(ui);
            for (icon, name, on, back) in [
                (Icon::Undo, "Undo (Ctrl+Z)", self.history.can_undo(&self.edit), true),
                (Icon::Redo, "Redo (Ctrl+Shift+Z)", self.history.can_redo(&self.edit), false),
            ] {
                if ui.add_enabled_ui(on, |ui| icon_button(ui, icon, name)).inner.clicked() {
                    self.step(back);
                }
            }
            split(ui);
            if tool(ui, Icon::Split, "Cut", if self.timeline.strip == Strip::Camera { "Cut the camera at the white line (C)" } else { "Cut at the white line (C)" }, false, wide).clicked() {
                self.cut_at(self.timeline.strip, now);
            }
            if tool(ui, Icon::Scissors, "Scissors", "Cut where you click (S)", self.timeline.scissors, wide).clicked() {
                self.timeline.scissors = !self.timeline.scissors;
            }
            let can = self.open.as_ref().is_some_and(|o| self.meant().can_go(&self.edit, &o.cuts));
            if ui.add_enabled_ui(can, |ui| tool(ui, Icon::Bin, "Delete", "Delete all that is chosen, or hide the camera there (X)", false, wide)).inner.clicked() {
                self.delete_chosen();
            }
            split(ui);
            if tool(ui, Icon::Flag, "Marker", "Set a marker at the white line (M)", false, wide).clicked() {
                self.marker(true);
            }
            if tool(ui, Icon::Crop, "Crop", "Hide the edges of the picture", self.edit.crop.is_some(), wide).clicked() {
                self.crop();
            }
            if tool(ui, Icon::Zoom, "Zoom", "Zoom in at the white line (Z)", false, wide).clicked() {
                self.add_zoom(now, LEAD);
            }
            let (has, on) = (self.has_automatic(), self.edit.auto_zoom);
            if ui.add_enabled_ui(has, |ui| tool(ui, Icon::Auto, "Auto", if on { "Hide all automatic zooms (Shift+Z)" } else { "Bring the automatic zooms back (Shift+Z)" }, has && on, wide)).inner.clicked() {
                self.automatic();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, Icon::Keys, "All keys (Ctrl+/)").clicked() {
                    self.help = true;
                }
                let mut close = self.timeline.closeness(length);
                if icon_button(ui, Icon::Plus, "Closer (+)").clicked() {
                    close += 0.12;
                }
                ui.spacing_mut().slider_width = if wide { 90.0 } else { 56.0 };
                let r = ui.add(egui::Slider::new(&mut close, 0.0..=1.0).show_value(false));
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "How close the timeline looks"));
                if icon_button(ui, Icon::Minus, "Wider (−)").clicked() {
                    close -= 0.12;
                }
                if close != self.timeline.closeness(length) {
                    self.timeline.set_closeness(close, length, now);
                }
            });
        });
    }
}

/// The list of keys. It is half as high as the window, and scrolls if that is
/// not enough. Returns true when it should close.
pub fn help(ctx: &egui::Context) -> bool {
    const MARGIN: f32 = 20.0;
    /// The button below, and the space above it.
    const CLOSE: f32 = 42.0;
    let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).corner_radius(14.0).inner_margin(MARGIN);
    let m = egui::Modal::new(egui::Id::unique("keys")).frame(frame).show(ctx, |ui| {
        let top = ui.cursor().top();
        theme::title(ui, "Keys");
        ui.add_space(4.0);
        let head = ui.cursor().top() - top;
        // One should see that there is more, also without the mouse on it.
        let bar = &mut ui.spacing_mut().scroll;
        (bar.bar_width, bar.floating_allocated_width, bar.dormant_handle_opacity) = (8.0, 14.0, 0.5);
        egui::ScrollArea::vertical().max_height(ctx.content_rect().height() / 2.0 - 2.0 * MARGIN - head - CLOSE).show(ui, |ui| {
            egui::Grid::new("keys").num_columns(2).spacing(vec2(18.0, 7.0)).show(ui, |ui| {
                for (key, what) in KEYS {
                    egui::Frame::new().fill(BG).corner_radius(5.0).inner_margin(egui::Margin::symmetric(7, 2)).show(ui, |ui| ui.label(RichText::new(key).size(12.5)));
                    ui.label(dim(what));
                    ui.end_row();
                }
            });
        });
        ui.add_space(6.0);
        ui.button("Close").clicked()
    });
    m.should_close() || m.inner
}
