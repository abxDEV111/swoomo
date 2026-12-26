//! U1, U4. The row at the top of the window, and the row of tools above the
//! timeline. In a small window, what has no room is in a menu.

use super::{Editor, Message, item, note, sizes};
use super::own::Purpose;
use super::timeline::{Lane, clock};
use super::tools::{PICTURE, SECOND};
use crate::icons::{Icon, icon};
use crate::logo;
use crate::manage::{Naming, Said};
use crate::theme::{STOP, TOOL_SPARE, button, colors, cut_off, digits, dim, divider, entry, entry_with, focus_ring, icon_button, medium, mix, named, primary, rail, repeats, small_button, strong, tool};
use crate::words::{bar, editor as w, numbers, projects, why};
use eframe::egui::{self, Align, Color32, Layout, Popup, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};
use std::time::Duration;
use swoomo_motion::LEAD;
use swoomo_project::{Kind, NoteKind};

/// Between two buttons.
const GAP: f32 = 2.0;
/// A tool without its name.
const TOOL: f32 = 34.0;
/// The line between two groups of tools.
const LINE: f32 = 9.0 + GAP;
/// How far one click changes the closeness of the timeline.
pub(super) const CLOSER: f32 = 0.12;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Cut,
    Delete,
    Zoom,
    Text,
    Title,
    Shapes,
    Highlight,
    Blur,
    Magnify,
    Marker,
    Crop,
}

/// In groups, with a line between them. The last ones go into the menu first.
const TOOLS: [(Tool, u8); 11] = [(Tool::Cut, 0), (Tool::Delete, 0), (Tool::Zoom, 1), (Tool::Text, 1), (Tool::Title, 1), (Tool::Shapes, 1), (Tool::Highlight, 1), (Tool::Blur, 1), (Tool::Magnify, 1), (Tool::Marker, 2), (Tool::Crop, 2)];

impl Tool {
    fn look(self) -> (Icon, &'static str) {
        match self {
            Self::Cut => (Icon::Cut, w().cut),
            Self::Delete => (Icon::Bin, w().delete),
            Self::Zoom => (Icon::Zoom, w().zoom),
            Self::Text => (Icon::Text, w().text),
            Self::Title => (Icon::Title, w().title),
            Self::Shapes => (Icon::Shapes, w().shapes),
            Self::Highlight => item::look(Kind::Highlight),
            Self::Blur => item::look(Kind::Blur),
            Self::Magnify => (Icon::Lens, w().magnify),
            Self::Marker => (Icon::Flag, w().marker),
            Self::Crop => (Icon::Crop, w().crop),
        }
    }
}

/// How much room the first `count` tools take.
fn width_of(count: usize, one: impl Fn(Tool) -> f32) -> f32 {
    let all = &TOOLS[..count];
    let lines = all.windows(2).filter(|t| t[0].1 != t[1].1).count();
    all.iter().map(|t| one(t.0) + GAP).sum::<f32>() + lines as f32 * LINE
}

/// How many tools show if there is this much room. The rest needs a button too.
fn that_fit(room: f32) -> usize {
    let icons = |count| width_of(count, |_| TOOL);
    if icons(TOOLS.len()) <= room {
        return TOOLS.len();
    }
    (0..TOOLS.len()).rev().find(|n| icons(*n) + TOOL + GAP <= room).unwrap_or(0)
}

/// The large round button. A8. While someone speaks, it ends that.
fn play_button(ui: &mut Ui, playing: bool, speaks: bool) -> Response {
    let (r, b) = ui.allocate_exact_size(Vec2::splat(TOOL), Sense::click());
    let c = colors();
    let (sign, text, ground, ink) = match (speaks, playing) {
        (true, _) => (Icon::Stop, bar().stop, STOP, Color32::WHITE),
        (_, true) => (Icon::Pause, w().pause, c.text, c.panel),
        _ => (Icon::Play, w().play, c.text, c.panel),
    };
    ui.painter().circle_filled(r.center(), 17.0, if b.hovered() { mix(ground, c.panel, 0.12) } else { ground });
    icon(ui.painter(), sign, r.center(), 18.0, ink);
    named(&b, text, None);
    focus_ring(ui, &b, 17);
    b.on_hover_text(text)
}

/// The moment of the white line, and the length of the video.
fn time(ui: &mut Ui, now: i64, length: i64) {
    let (big, small) = (strong(13.0), medium(13.0));
    let (now, all) = (clock(now), clock(length));
    let rest = format!(" / {all}");
    // The tools must not move when a number gets longer.
    let nowhere = ui.painter().with_clip_rect(Rect::NOTHING);
    let width = |t: &str, f| digits(&nowhere, Pos2::ZERO, t, f, colors().text);
    let first = width(&now, &big);
    let (r, b) = ui.allocate_exact_size(vec2(first.max(width(&all, &big)) + width(&rest, &small) + 1.0, 32.0), Sense::hover());
    digits(ui.painter(), r.left_center(), &now, &big, colors().text);
    digits(ui.painter(), r.left_center() + vec2(first, 0.0), &rest, &small, colors().dim);
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, (w().time)(&now, &all)));
}

/// U8. The recording's name. A click changes it.
fn name(ui: &mut Ui, text: &str, room: f32, ready: bool) -> Response {
    let g = cut_off(ui, text, strong(13.5), colors().text, (room - 16.0).max(20.0));
    let (r, b) = ui.allocate_exact_size(vec2(g.size().x + 16.0, 32.0), if ready { Sense::click() } else { Sense::hover() });
    if ready && b.hovered() {
        ui.painter().rect_filled(r.shrink2(vec2(0.0, 1.0)), 9.0, colors().hover);
    }
    let short = g.elided;
    ui.painter().galley(pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0), g, colors().text);
    let rename = (projects().rename_this)(text);
    named(&b, &rename, None);
    focus_ring(ui, &b, 9);
    b.on_hover_text(if short { &rename } else { projects().rename })
}

/// E21. The width of the bar in a narrow window.
const SMALL_BAR: f32 = 64.0;

/// How much room `progress` needs with its name. As much as with the longest
/// number, so that nothing moves.
fn progress_width(p: &egui::Painter) -> f32 {
    let wide = |t: &str| p.layout_no_wrap(t.into(), egui::FontId::proportional(11.5), colors().dim).size().x;
    wide(w().copying) + 12.0 + wide(&numbers().percent(1.0))
}

/// How far something is that nobody has to wait for, from 0.0 to 1.0. `named` shows
/// what it is, too.
pub(super) fn progress(ui: &mut Ui, done: f32, name: &str, named: bool, width: f32) -> egui::Response {
    let p = ui.painter().clone();
    let text = |t: String| p.layout_no_wrap(t, egui::FontId::proportional(11.5), colors().dim);
    let shown = text(if named { name.into() } else { String::new() });
    let number = text(numbers().percent((done * 100.0).floor() / 100.0));
    let (all, r) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    r.widget_info(|| egui::WidgetInfo { value: Some(f64::from(done)), ..egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, name) });
    p.galley(all.min, shown, colors().dim);
    p.galley(pos2(all.right() - number.size().x, all.top()), number, colors().dim);
    let bar = all.with_min_y(all.bottom() - 5.0);
    p.rect_filled(bar, 2.5, colors().track);
    p.rect_filled(bar.with_max_x(bar.left() + (bar.width() * done).max(5.0)), 2.5, colors().accent);
    ui.ctx().request_repaint_after(Duration::from_millis(400));
    r
}

/// E21. How far the small copy is, in the row at the top.
fn copy_progress(ui: &mut Ui, done: f32, names: bool) {
    let width = if names { progress_width(ui.painter()) } else { SMALL_BAR };
    progress(ui, done, w().copying, names, width).on_hover_text(w().copying_hint);
}

impl Editor {
    fn new_recording(&mut self) {
        match crate::desktop::this_app().spawn() {
            // Not waiting for it leaves a trace in the process list.
            Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
            Err(e) => self.message = Some(Message::error((w().not_opened)(&why(&e.into())))),
        }
    }

    /// U8.
    fn all_projects(&mut self) {
        if let Err(e) = crate::projects::open() {
            self.message = Some(Message::error(why(&e)));
        }
    }

    /// U8. The name, or the field to change it, at most `room` wide.
    fn name_or_field(&mut self, ui: &mut Ui, text: &str, room: f32) {
        let Some(n) = &mut self.naming else {
            if name(ui, text, room, self.can_rename()).clicked() {
                self.naming = Some(Naming::new(self.project.dir()));
            }
            return;
        };
        let (place, _) = ui.allocate_exact_size(vec2(room.clamp(80.0, 300.0), 30.0), Sense::hover());
        match n.field(ui, place, 13.5) {
            Some(Said::New(new)) => self.rename(&new, ui.ctx()),
            Some(Said::Nothing) => (self.naming, self.message) = (None, None),
            None => {}
        }
    }

    /// The part of the menus about this recording.
    fn about_recording(&mut self, ui: &mut Ui) {
        if ui.add_enabled_ui(self.can_rename(), |ui| entry_with(ui, Icon::Pen, projects().rename, "F2", colors().text)).inner.clicked() {
            self.naming = Some(Naming::new(self.project.dir()));
        }
        if entry(ui, Icon::Folder, w().show_in_folder, colors().text).clicked()
            && let Some(Err(e)) = self.project.dir().parent().map(crate::desktop::open)
        {
            self.message = Some(Message::error(why(&e)));
        }
        if entry(ui, Icon::Bin, if self.import { w().remove_video } else { w().delete_recording }, colors().red).clicked() {
            self.deleting = true;
        }
    }

    /// U4. All that has no other place in a small window.
    fn menu(&mut self, ui: &mut Ui) {
        let b = icon_button(ui, Icon::Menu, w().menu);
        Popup::menu(&b).gap(6.0).show(|ui| {
            ui.set_min_width(220.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            if entry(ui, Icon::Record, w().new_recording, colors().text).clicked() {
                self.new_recording();
            }
            if entry(ui, Icon::Cards, projects().title, colors().text).clicked() {
                self.all_projects();
            }
            if entry(ui, Icon::Gear, w().settings, colors().text).clicked() {
                self.open_settings();
            }
            if entry(ui, Icon::Keys, w().keys_hint, colors().text).clicked() {
                self.help = true;
            }
            self.about_recording(ui);
        });
    }

    /// L3. The size of the video.
    fn size_button(&mut self, ui: &mut Ui) {
        let own = self.open.as_ref().map(|o| o.movie.shape(self.edit.crop));
        let ready = own.is_some() && !self.is_busy();
        ui.add_enabled_ui(ready, |ui| sizes::button(ui, &mut self.edit, own.map_or(16.0 / 9.0, |(w, h)| w / h), self.import));
    }

    fn undo_buttons(&mut self, ui: &mut Ui) {
        // While it crops, nothing else changes. A8. Nor while someone speaks.
        let still = self.is_busy();
        for (i, text, on, back) in [
            (Icon::Undo, w().undo, self.history.can_undo(&self.edit), true),
            (Icon::Redo, w().redo, self.history.can_redo(&self.edit), false),
        ] {
            if ui.add_enabled_ui(on && !still, |ui| icon_button(ui, i, text)).inner.clicked() {
                self.step(back);
            }
        }
    }

    /// The row at the top.
    pub(super) fn top(&mut self, ui: &mut Ui, tiny: bool) {
        let text = self.name();
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.horizontal_centered(|ui| {
            if tiny {
                self.menu(ui);
            }
            logo::show(ui, 24.0, None);
            if !tiny && icon_button(ui, Icon::Cards, projects().title).clicked() {
                self.all_projects();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add_enabled_ui(self.open.is_some() && !self.is_busy(), |ui| primary(ui, w().export)).inner.clicked()
                    && let Some(o) = &self.open
                {
                    o.transport.pause();
                    self.export.open(&o.movie, &self.edit);
                }
                if !tiny && button(ui, w().new_recording).clicked() {
                    self.new_recording();
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    /// Undo and redo.
                    const TWO: f32 = 2.0 * 32.0 + 8.0;
                    let size = sizes::width(ui, &self.edit) + 8.0;
                    let copying = self.open.as_ref().and_then(|o| o.background.progress());
                    if tiny {
                        let room = if copying.is_some() { SMALL_BAR + 8.0 } else { 0.0 };
                        self.name_or_field(ui, &text, ui.available_width() - TWO - size - 16.0 - room);
                        if let Some(done) = copying {
                            copy_progress(ui, done, false);
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(4.0);
                            let (r, _) = ui.allocate_exact_size(vec2(size + TWO, 32.0), Sense::hover());
                            ui.scope_builder(egui::UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)), |ui| {
                                self.size_button(ui);
                                self.undo_buttons(ui);
                            });
                        });
                        return;
                    }
                    // The name must leave room for the words behind it.
                    let wide = |t: &str| ui.painter().layout_no_wrap(t.into(), egui::FontId::proportional(12.0), colors().dim).size().x;
                    let state = (45.0 + wide(w().saved).max(wide(w().saving))).max(130.0);
                    let copy = if copying.is_some() { progress_width(ui.painter()) + 32.0 } else { 0.0 };
                    self.name_or_field(ui, &text, (ui.available_width() - TWO - size - state - copy - 30.0).min(400.0));
                    // The arrow belongs to the name.
                    ui.add_space(-6.0);
                    let b = small_button(ui, Icon::Down, if self.import { w().this_video } else { w().this_recording }, 26.0, 14.0);
                    Popup::menu(&b).gap(6.0).show(|ui| {
                        ui.set_min_width(220.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        self.about_recording(ui);
                    });
                    divider(ui);
                    self.size_button(ui);
                    self.undo_buttons(ui);
                    ui.label(dim(if self.changed.is_some() { w().saving } else { w().saved }));
                    if let Some(done) = copying {
                        divider(ui);
                        copy_progress(ui, done, true);
                    }
                });
            });
        });
    }

    /// What a tool says, whether it is on, and whether it can be used.
    fn state(&self, t: Tool) -> (&'static str, bool, bool) {
        let ready = !self.is_busy();
        match t {
            Tool::Cut => (if self.strip() == Lane::Camera { w().cut_camera_hint } else { w().cut_hint }, false, ready),
            Tool::Delete => (w().delete_hint, false, ready && self.open.as_ref().is_some_and(|o| self.meant().can_go(&self.edit, &o.cuts))),
            Tool::Zoom => (w().zoom_hint, false, ready),
            Tool::Text => (w().text_hint, false, ready),
            Tool::Title => (w().title_hint, false, ready),
            Tool::Shapes => (w().shapes_hint, self.pen.is_some(), ready),
            Tool::Highlight => (w().highlight_hint, false, ready),
            Tool::Blur => (w().blur_hint, false, ready),
            Tool::Magnify => (w().magnify_hint, false, ready),
            Tool::Marker => (w().marker_hint, false, ready),
            Tool::Crop => (w().crop_hint, self.edit.crop.is_some() || self.cropping.is_some(), ready),
        }
    }

    fn work(&mut self, t: Tool, now: i64) {
        match t {
            Tool::Cut => self.cut(),
            Tool::Delete => self.delete_chosen(),
            Tool::Zoom => self.add_zoom(now, LEAD),
            Tool::Text => self.add_note(NoteKind::Text, now, None),
            Tool::Title => self.add_title(now),
            // It opens its menu.
            Tool::Shapes => {}
            Tool::Highlight => self.add_item(Kind::Highlight, now),
            Tool::Blur => self.add_item(Kind::Blur, now),
            Tool::Magnify => self.add_item(Kind::Magnify, now),
            Tool::Marker => self.marker(true),
            Tool::Crop => self.crop(),
        }
    }

    /// E19. All shapes, one's own pictures and free drawing.
    fn shapes(&mut self, ui: &mut Ui, now: i64, ready: bool) {
        ui.add_enabled_ui(ready, |ui| {
            for (kind, (i, text)) in note::SHAPES.map(|k| (k, note::kind(k))) {
                if entry(ui, i, text, colors().text).clicked() {
                    self.add_note(kind, now, None);
                }
            }
            if entry(ui, Icon::Picture, w().add_picture, colors().text).clicked()
                && let Some(o) = &self.open
            {
                o.transport.pause();
                self.own.choose(Purpose::Note, &o.movie, ui.ctx());
            }
            if entry(ui, Icon::Pen, w().free_drawing, if self.pen.is_some() { colors().on_lit } else { colors().text }).clicked() {
                self.timeline.chosen.clear();
                self.draw(self.pen.is_none());
            }
        });
    }

    /// The row of tools. `names` is whether the window is wide enough for them.
    pub(super) fn tools(&mut self, ui: &mut Ui, playing: bool, names: bool) {
        let Some((now, length)) = self.open.as_ref().map(|o| (o.transport.now(), o.cuts.length())) else { return };
        ui.spacing_mut().item_spacing.x = GAP;
        ui.horizontal_centered(|ui| {
            // E7. They go on as long as they are held.
            let jump = |me: &Self, ui: &mut Ui, i, text, by: i64| if repeats(&small_button(ui, i, text, 32.0, 18.0)) { me.jump(now + by) };
            jump(self, ui, Icon::SecondBack, w().second_back, -SECOND);
            jump(self, ui, Icon::PictureBack, w().picture_back, -PICTURE);
            if play_button(ui, playing, self.speaks()).clicked() {
                self.play_or_pause();
            }
            jump(self, ui, Icon::PictureOn, w().picture_on, PICTURE);
            jump(self, ui, Icon::SecondOn, w().second_on, SECOND);
            ui.add_space(8.0);
            time(ui, now.min(length), length);
            ui.add_space(4.0);
            divider(ui);

            /// Between the tools, and for the closeness of the timeline. The
            /// slider goes before the tools lose their names.
            const SPACE: [(f32, f32); 4] = [(TOOL_SPARE, SLIDER), (TOOL_SPARE - 8.0, SLIDER), (TOOL_SPARE - 8.0, SLIDER / 2.0), (TOOL_SPARE - 8.0, 0.0)];
            const SLIDER: f32 = 96.0;
            const BUTTONS: f32 = 3.0 * (32.0 + GAP);
            let long = |t: Tool| ui.painter().layout_no_wrap(t.look().1.into(), medium(12.5), colors().text).size().x;
            let room = ui.available_width() - BUTTONS - 8.0;
            let wide = SPACE.into_iter().find(|(s, slider)| names && width_of(TOOLS.len(), |t| long(t) + s) <= room - slider);
            let names = wide.map(|w| w.0);
            let all = width_of(TOOLS.len(), |_| TOOL) <= room - SLIDER;
            let slider = wide.map_or(if all { SLIDER } else { 0.0 }, |w| w.1);
            let count = if names.is_some() || all { TOOLS.len() } else { that_fit(room) };
            for (i, (t, group)) in TOOLS.iter().enumerate().take(count) {
                if i > 0 && TOOLS[i - 1].1 != *group {
                    divider(ui);
                }
                let ((i, text), (hint, on, ready)) = (t.look(), self.state(*t));
                let b = ui.add_enabled_ui(ready, |ui| tool(ui, i, text, hint, on, names)).inner;
                if *t == Tool::Shapes {
                    Popup::menu(&b).gap(6.0).show(|ui| {
                        ui.set_min_width(170.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        self.shapes(ui, now, ready);
                    });
                } else if b.clicked() {
                    self.work(*t, now);
                }
            }
            if count < TOOLS.len() {
                let b = small_button(ui, Icon::More, w().more_tools, 32.0, 18.0);
                Popup::menu(&b).gap(6.0).show(|ui| {
                    ui.set_min_width(180.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (t, _) in &TOOLS[count..] {
                        let ((i, text), (_, on, ready)) = (t.look(), self.state(*t));
                        // A menu in a menu would only be in the way.
                        if *t == Tool::Shapes {
                            self.shapes(ui, now, ready);
                            continue;
                        }
                        let color = if on { colors().on_lit } else { colors().text };
                        if ui.add_enabled_ui(ready, |ui| entry(ui, i, text, color)).inner.clicked() {
                            self.work(*t, now);
                        }
                    }
                });
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.closeness(ui, now, length, Some(slider).filter(|s| *s > 0.0)));
        });
    }

    /// How close the timeline looks, from right to left.
    fn closeness(&mut self, ui: &mut Ui, now: i64, length: i64, slider: Option<f32>) {
        let before = self.timeline.closeness(length);
        let mut close = before;
        if icon_button(ui, Icon::Whole, w().whole).clicked() {
            close = 0.0;
        }
        if icon_button(ui, Icon::Plus, w().closer).clicked() {
            close += CLOSER;
        }
        if let Some(width) = slider {
            let (r, b) = ui.allocate_exact_size(vec2(width - 2.0 * GAP, 24.0), Sense::hover());
            rail(ui, r, b.id.with("rail"), w().closeness, &mut close, &(0.0..=1.0));
        }
        if icon_button(ui, Icon::Minus, w().wider).clicked() {
            close -= CLOSER;
        }
        if close != before {
            self.timeline.set_closeness(close, length, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u4_tools_without_room_go_into_the_menu() {
        let whole = width_of(TOOLS.len(), |_| TOOL);
        assert_eq!(that_fit(whole), TOOLS.len());
        assert_eq!(that_fit(whole - 1.0), TOOLS.len() - 2, "the button for the menu takes the place of one more");
        assert_eq!(that_fit(0.0), 0);
        for room in 0..400 {
            let n = that_fit(room as f32);
            assert!(n == 0 || n == TOOLS.len() || width_of(n, |_| TOOL) + TOOL + GAP <= room as f32);
        }
    }
}
