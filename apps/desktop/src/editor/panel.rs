//! U1. The side panel: one group of settings at a time. The settings of what is
//! chosen on the timeline take its place, see `thing.rs`.

use super::behind::Behind;
use super::camera;
use super::looks::Looks;
use super::music::Songs;
use super::press;
use super::rail::Group;
use super::sound;
use super::timeline::{Lane, clock};
use crate::icons::{Icon, icon};
use crate::settings::NewLook;
use crate::settings_window::Page;
use crate::shelf::Shelf;
use crate::theme::{PERCENT, PIXELS, SECONDS, TIMES, Unit, button, colors, cut_off, dim, fitted, gradient, heading, named, segments, segments_called, slider, small_button, strong, switch, toggle};
use crate::words::editor as w;
use eframe::egui::{self, Align, Color32, ColorImage, FontId, Layout, Margin, Popup, PopupCloseBehavior, Rect, Response, ScrollArea, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, color_picker, pos2, vec2};
use std::fmt::Debug;
use std::hash::Hash;
use std::path::PathBuf;
use swoomo_cursors::{Shape, Style as CursorStyle, draw};
use swoomo_export::Movie;
use swoomo_motion::{Smoothing, Style};
use swoomo_project::{ClickSound, Color, Cuts, Edit, Effect, Frame, Rows, ZoomPart};

pub(super) type Pair = (Color, Color);

/// Gradients first, then plain colours.
const BACKGROUNDS: [Pair; 12] = [
    ([72, 61, 199], [226, 109, 146]),
    ([255, 122, 69], [255, 200, 110]),
    ([20, 120, 190], [110, 215, 205]),
    ([30, 34, 70], [110, 70, 170]),
    ([225, 80, 120], [255, 170, 120]),
    ([30, 110, 90], [160, 215, 120]),
    ([200, 210, 235], [240, 222, 235]),
    ([40, 44, 54], [96, 104, 122]),
    ([18, 19, 23], [18, 19, 23]),
    ([242, 242, 245], [242, 242, 245]),
    ([44, 92, 200], [44, 92, 200]),
    ([255, 122, 69], [255, 122, 69]),
];

const CURSORS: [CursorStyle; 6] = [CursorStyle::Pop, CursorStyle::Comic, CursorStyle::Classic, CursorStyle::Dark, CursorStyle::Light, CursorStyle::Recorded];

/// For click effects and covers. The first one is this app's own.
pub(super) const COLORS: [Color; 7] = [[255, 122, 69], [255, 205, 60], [70, 200, 120], [70, 140, 255], [235, 80, 150], [255, 255, 255], [20, 22, 28]];

/// The height of the line at the top.
const HEAD: f32 = 46.0;
const SIDE: f32 = 16.0;

/// What a button here asks for. The keys for it do the same, in `tools.rs`.
pub enum Ask {
    /// Nothing is chosen any more, so the group shows again.
    Back,
    /// Delete what is chosen.
    Delete,
    /// Cut at this moment of the recording.
    Cut(i64),
    CutAtMarkers,
    /// E19. Start or stop drawing with the mouse.
    Draw(bool),
    /// C10. Hide the shortcut with this number, or show it again.
    HideKey(usize, bool),
    /// U3. Open the settings of the app.
    Settings(Page),
    /// Z3. This zoom gets these settings.
    Zoom(usize, ZoomPart),
    /// L1. Choose a picture for behind the recording.
    ChooseBehind,
    /// A3. Choose music, also instead of what is there.
    ChooseMusic,
    /// C9. Let this one be heard once.
    Click,
    /// A8. Open the page to speak while the video plays: this take again, or a new one.
    Speak(Option<usize>),
    /// L13. Open a look from a file, save one as a file, or delete one.
    OpenLook,
    SendLook(String),
    DeleteLook(String),
    /// R20. What new recordings look like.
    NewLook(NewLook),
    /// Say why that did not work.
    Failed(String),
}

/// What the groups of settings need to know about the video.
pub struct Video<'a> {
    pub movie: &'a Movie,
    pub cuts: &'a Cuts,
    /// L5. The camera part to show.
    pub part: Option<usize>,
    /// It is higher than wide.
    pub upright: bool,
    /// Width by height of the recording.
    pub own: f32,
    pub new_look: &'a NewLook,
    /// A3. What is known about the music, and whether a new file is being read.
    pub songs: &'a Songs,
    pub reading: bool,
    /// The rows that there is something for.
    pub lanes: &'a [Lane],
}

pub struct Panel {
    /// Comes back when the background is switched on again.
    frame: Frame,
    /// Seconds until the pointer hides, also while that is off.
    rest: f32,
    /// The marker whose name gets the keyboard.
    pub(super) naming: Option<usize>,
    /// E18. The words of the chosen text get the keyboard, all of them chosen.
    pub(super) writing: bool,
    /// What was typed to find a font.
    pub(super) wanted_font: String,
    /// Whether clicks could be recorded.
    clicks: bool,
    /// R17. Another program made the video, so nobody knows about any pointer.
    /// C1. Whether it is known where the pointer was.
    pub(super) knows_pointer: bool,
    /// An arrow, a caret and a hand for each style, and their size on screen.
    pointers: Vec<Vec<(TextureHandle, Vec2)>>,
    pub(super) behind: Behind,
    pub(super) looks: Looks,
}

fn cursor_name(style: CursorStyle) -> &'static str {
    match style {
        CursorStyle::Pop => w().cursor_pop,
        CursorStyle::Comic => w().cursor_comic,
        CursorStyle::Classic => w().cursor_classic,
        CursorStyle::Dark => w().cursor_dark,
        CursorStyle::Light => w().cursor_light,
        CursorStyle::Recorded => w().cursor_original,
    }
}

/// The line at the top of the panel, with `end` at its right.
pub(super) fn head(ui: &mut Ui, begin: impl FnOnce(&mut Ui), end: impl FnOnce(&mut Ui)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEAD), Sense::hover());
    let mut place = |layout| {
        let mut ui = ui.new_child(UiBuilder::new().max_rect(r).layout(layout));
        ui.spacing_mut().item_spacing.x = 8.0;
        ui
    };
    begin(&mut place(Layout::left_to_right(Align::Center)));
    end(&mut place(Layout::right_to_left(Align::Center)));
}

/// What is chosen: the way back, its name, and the bin with the name of what
/// it does.
pub(super) fn thing_head(ui: &mut Ui, i: Icon, color: Color32, name: &str, bin: Option<&str>, can: bool) -> Option<Ask> {
    let (mut back, mut gone) = (false, false);
    let room = ui.available_width() - if bin.is_some() { 122.0 } else { 84.0 };
    head(ui, |ui| {
        ui.add_space(8.0);
        ui.spacing_mut().item_spacing.x = 6.0;
        back = small_button(ui, Icon::Back, w().back, 28.0, 18.0).clicked();
        let (r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
        icon(ui.painter(), i, r.center(), 18.0, color);
        let g = fitted(ui, name, &[14.0, 13.0, 12.0].map(strong), colors().text, room);
        ui.add_space(2.0);
        ui.label(g);
    }, |ui| {
        ui.add_space(8.0);
        if let Some(text) = bin {
            gone = ui.add_enabled_ui(can, |ui| small_button(ui, Icon::Bin, text, 32.0, 18.0)).inner.clicked();
        }
    });
    if back { Some(Ask::Back) } else { gone.then_some(Ask::Delete) }
}

/// What is below the first line. It scrolls if there is no room for it, and
/// each `what` has its own place.
pub(super) fn body<R>(ui: &mut Ui, what: impl Hash + Debug, add: impl FnOnce(&mut Ui) -> R) -> R {
    let margin = Margin { left: SIDE as i8, right: SIDE as i8, top: 4, bottom: 16 };
    ScrollArea::vertical().id_salt(egui::Id::unique("panel").with(what)).auto_shrink(false).show(ui, |ui| {
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 11.0);
            ui.set_width(ui.available_width());
            add(ui)
        }).inner
    }).inner
}

/// Places for `count` things, `row` of them side by side.
pub(super) fn tiles(ui: &mut Ui, count: usize, row: usize, height: f32, mut each: impl FnMut(&mut Ui, usize, Rect, Response)) {
    const GAP: f32 = 7.0;
    let width = (ui.available_width() - GAP * (row - 1) as f32) / row as f32;
    let lines = count.div_ceil(row);
    let (all, r) = ui.allocate_exact_size(vec2(ui.available_width(), height * lines as f32 + GAP * (lines - 1) as f32), Sense::hover());
    for i in 0..count {
        let at = all.min + vec2((i % row) as f32 * (width + GAP), (i / row) as f32 * (height + GAP));
        let place = Rect::from_min_size(at, vec2(width, height));
        let b = ui.interact(place, r.id.with(i), Sense::click());
        each(ui, i, place, b);
    }
}

/// Says that the row is hidden, muted or locked, with a button to change that.
/// Returns whether it is locked.
pub(super) fn notices(ui: &mut Ui, lane: Lane, rows: &mut Rows) -> bool {
    let row = lane.of_mut(rows);
    let (gone, text, back) = if lane.is_sound() { (Icon::SpeakerOff, w().row_muted, w().unmute) } else { (Icon::EyeOff, w().row_hidden, w().show) };
    for (on, i, text, back) in [(&mut row.hidden, gone, text, back), (&mut row.locked, Icon::Lock, w().row_locked, w().unlock)] {
        if *on {
            egui::Frame::new().fill(colors().raised).corner_radius(10.0).inner_margin(10.0).show(ui, |ui| {
                // The text gets what the button leaves. All three stand on one line.
                let wide = ui.painter().layout_no_wrap(back.into(), egui::TextStyle::Button.resolve(ui.style()), colors().text).size().x + 2.0 * ui.spacing().button_padding.x;
                let room = ui.available_width() - 18.0 - wide - 2.0 * ui.spacing().item_spacing.x;
                let text = ui.painter().layout(text(lane.name()), FontId::proportional(12.0), colors().dim, room);
                ui.spacing_mut().interact_size.y = text.size().y.max(32.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    icon(ui.painter(), i, r.center(), 17.0, colors().dim);
                    ui.label(text);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| if button(ui, back).clicked() { *on = false; });
                });
            });
        }
    }
    row.locked
}

impl Panel {
    /// `pictures` is the recording's folder for them.
    pub fn new(ctx: &egui::Context, movie: &Movie, edit: &Edit, pictures: PathBuf) -> Self {
        // Sharp on screens of twice the usual density as well.
        const FINE: f32 = 2.0;
        let texture = |w: u32, h: u32, rgba: &[u8], fine: f32| {
            let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
            (ctx.load_texture("pointer", image, TextureOptions::LINEAR), vec2(w as f32, h as f32) / fine)
        };
        let pointers = CURSORS.iter().map(|style| {
            if *style == CursorStyle::Recorded {
                return movie.pointers().iter().take(2).map(|c| texture(c.width, c.height, &c.rgba, 1.0)).collect();
            }
            let all = [Shape::Arrow, Shape::Text, Shape::Hand].into_iter();
            all.filter_map(|s| draw(s, *style, FINE * 0.85, 0)).map(|d| texture(d.width, d.height, &d.rgba, FINE)).collect()
        });
        Self { frame: edit.frame.clone().unwrap_or_default(), rest: edit.hide_idle.unwrap_or(3.0), naming: None, writing: false, wanted_font: String::new(), clicks: movie.has_clicks(), knows_pointer: movie.knows_pointer(), pointers: pointers.collect(), behind: Behind::new(ctx, Shelf::open(), pictures), looks: Looks::default() }
    }

    /// The next picture puts the keyboard into this marker's name.
    pub fn name_marker(&mut self, i: usize) {
        self.naming = Some(i);
    }

    /// One group of settings.
    pub fn group(&mut self, ui: &mut Ui, group: Group, edit: &mut Edit, video: &Video) -> Option<Ask> {
        head(ui, |ui| {
            ui.add_space(SIDE);
            ui.label(egui::RichText::new(group.name()).font(strong(14.0)));
        }, |ui| {
            ui.add_space(SIDE);
            if group == Group::Background {
                let mut on = edit.frame.is_some();
                if toggle(ui, &mut on, w().background_switch).clicked() {
                    edit.frame = on.then(|| self.frame.clone());
                }
            }
            if group == Group::Keys && !video.movie.presses().is_empty() {
                let mut on = !edit.rows.keys.hidden;
                toggle(ui, &mut on, w().keys_switch);
                edit.rows.keys.hidden = !on;
            }
        });
        let mut ask = None;
        body(ui, group, |ui| match group {
            Group::Background => ask = self.background(ui, edit),
            Group::Looks => ask = self.looks.show(ui, edit, &mut self.behind, video.own, video.new_look),
            Group::Cursor => self.cursor(ui, edit),
            Group::Clicks => ask = clicks(ui, edit),
            Group::Keys => ask = press::settings(ui, edit, video.movie, video.cuts),
            Group::Zoom => self.zoom(ui, edit),
            Group::Sound => ask = sound::settings(ui, edit, video),
            Group::Camera => {
                let locked = notices(ui, Lane::Camera, &mut edit.rows);
                let look = &mut edit.camera;
                let i = video.part.unwrap_or(0).min(look.parts.len() - 1);
                ui.add_enabled_ui(!locked, |ui| {
                    if look.parts.len() > 1 {
                        let from = video.cuts.video(look.parts[i].start).map_or(String::new(), clock);
                        ui.label(dim((w().part_under_line)(i + 1, look.parts.len(), &from)));
                    }
                    camera::part(ui, look, i, video.upright);
                    camera::whole(ui, look);
                });
            }
        });
        ask
    }

    fn background(&mut self, ui: &mut Ui, edit: &mut Edit) -> Option<Ask> {
        let Some(f) = &mut edit.frame else {
            ui.label(dim(w().no_background));
            return None;
        };
        let ask = self.behind.show(ui, f);
        ui.add_space(2.0);
        heading(ui, w().frame);
        slider(ui, w().margin, &mut f.padding, 0.0..=200.0, PIXELS, None);
        slider(ui, w().corners, &mut f.corners, 0.0..=60.0, PIXELS, None);
        slider(ui, w().shadow, &mut f.shadow, 0.0..=1.0, PERCENT, None);
        slider(ui, w().edge, &mut f.inset, 0.0..=40.0, PIXELS, None);
        self.frame = f.clone();
        ask
    }

    fn cursor(&mut self, ui: &mut Ui, edit: &mut Edit) {
        tiles(ui, CURSORS.len(), 3, 64.0, |ui, i, r, b| {
            let (name, on, p) = (cursor_name(CURSORS[i]), edit.cursor_style == CURSORS[i], ui.painter());
            p.rect_filled(r, 9.0, colors().under(&b));
            if on || b.has_focus() {
                p.rect_stroke(r, 9.0, Stroke::new(if on { 2.0 } else { 1.0 }, colors().accent), StrokeKind::Inside);
            }
            // On a middle grey, white and black pointers both show.
            let stage = Rect::from_min_max(r.min + vec2(6.0, 6.0), pos2(r.right() - 6.0, r.bottom() - 20.0));
            p.rect_filled(stage, 5.0, Color32::from_rgb(118, 124, 138));
            let shapes = &self.pointers[i];
            for (n, (t, size)) in shapes.iter().enumerate() {
                let x = stage.left() + stage.width() * (n as f32 + 0.5) / shapes.len() as f32;
                let fit = (stage.height() / size.y).min(1.0);
                egui::Image::new((t.id(), *size * fit)).paint_at(ui, Rect::from_center_size(pos2(x, stage.center().y), *size * fit));
            }
            let ink = if on { colors().text } else { colors().dim };
            let text = cut_off(ui, name, FontId::proportional(11.5), ink, r.width() - 6.0);
            ui.painter().galley(pos2(r.center().x - text.size().x / 2.0, r.bottom() - 10.5 - text.size().y / 2.0), text, ink);
            named(&b, &(w().cursor_named)(name), Some(on));
            if b.clicked() {
                edit.cursor_style = CURSORS[i];
            }
        });
        slider(ui, w().size, &mut edit.cursor_size, 1.0..=4.0, TIMES, None);
        ui.add_space(2.0);
        heading(ui, w().movement);
        segments(ui, &mut edit.cursor, &[(Smoothing::Smooth, w().smooth), (Smoothing::Medium, w().medium), (Smoothing::Rapid, w().rapid), (Smoothing::None, w().exact)]);
        ui.add_enabled_ui(edit.cursor != Smoothing::None, |ui| switch(ui, &mut edit.steady, w().steady));
        slider(ui, w().blur, &mut edit.cursor_blur, 0.0..=1.0, Unit { zero: Some(w().off), ..PERCENT }, None);
        let mut hide = edit.hide_idle.is_some();
        if switch(ui, &mut hide, w().hide_idle) {
            edit.hide_idle = hide.then_some(self.rest);
        }
        if let Some(s) = &mut edit.hide_idle {
            slider(ui, w().after, s, 1.0..=10.0, SECONDS, None);
            self.rest = *s;
        }
    }

    fn zoom(&mut self, ui: &mut Ui, edit: &mut Edit) {
        let locked = notices(ui, Lane::Zoom, &mut edit.rows);
        ui.add_enabled_ui(!locked, |ui| {
            if !self.knows_pointer {
                ui.label(dim(w().zooms_hint));
                if edit.zooms.as_ref().is_some_and(|z| !z.is_empty()) && button(ui, w().remove_all).clicked() {
                    edit.zooms = Some(vec![]);
                }
            } else {
                self.automatic_zooms(ui, edit);
            }
            ui.add_space(2.0);
            heading(ui, w().movement);
            ui.add_enabled_ui(edit.zooms.as_ref().map_or(edit.auto_zoom, |z| z.iter().any(|z| edit.shows(z))), |ui| {
                segments(ui, &mut edit.style, &[(Style::Focused, w().focused), (Style::Smooth, w().smooth)]);
            });
        });
    }

    fn automatic_zooms(&self, ui: &mut Ui, edit: &mut Edit) {
        let any = edit.zooms.as_ref().is_none_or(|z| z.iter().any(|z| z.auto));
        ui.add_enabled_ui(any, |ui| switch(ui, &mut edit.auto_zoom, if self.clicks { w().zoom_on_clicks } else { w().zoom_on_rests }));
        if !self.clicks {
            ui.label(dim(w().no_clicks));
        }
        ui.label(dim(w().automatic_hint));
        if let Some(z) = &edit.zooms {
            let none = z.is_empty();
            ui.label(dim(w().zooms_changed));
            ui.horizontal_wrapped(|ui| {
                if button(ui, w().zooms_again).on_hover_text(if self.clicks { w().again_from_clicks } else { w().again_from_rests }).clicked() {
                    (edit.zooms, edit.auto_zoom) = (None, true);
                } else if ui.add_enabled_ui(!none, |ui| button(ui, w().remove_all)).inner.clicked() {
                    edit.zooms = Some(vec![]);
                }
            });
        } else {
            ui.label(dim(w().zooms_hint));
        }
    }
}

/// The edge of a small picture to choose, and its name.
pub(super) fn ring(ui: &Ui, r: Rect, b: &Response, name: &str, on: bool) {
    ui.painter().rect_stroke(r, 8.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(127, 130, 150, 64)), StrokeKind::Inside);
    if on || b.hovered() || b.has_focus() {
        ui.painter().rect_stroke(r.expand(2.0), 10.0, Stroke::new(2.0, if on { colors().accent } else { colors().dim }), StrokeKind::Outside);
    }
    named(b, name, Some(on));
}

/// Pairs of colours to choose from. `on` is whether one of them shows now. True
/// after a click.
pub(super) fn backgrounds(ui: &mut Ui, now: &mut Pair, on: bool) -> bool {
    let height = ((ui.available_width() - 35.0) / 6.0 / 1.25).min(36.0);
    let mut hit = false;
    tiles(ui, BACKGROUNDS.len(), 6, height, |ui, i, r, b| {
        gradient(ui.painter(), r, 8.0, BACKGROUNDS[i]);
        ring(ui, r, &b, &(w().background_number)(i + 1), on && *now == BACKGROUNDS[i]);
        if b.clicked() {
            (*now, hit) = (BACKGROUNDS[i], true);
        }
    });
    hit
}

/// Any colour, in a small window below its button. True if it is another one
/// now.
pub(super) fn any_colour(b: &Response, color: &mut Color) -> bool {
    let was = *color;
    Popup::menu(b).gap(6.0).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.spacing_mut().slider_width = 200.0;
        let mut c = Color32::from_rgb(was[0], was[1], was[2]);
        if color_picker::color_picker_color32(ui, &mut c, color_picker::Alpha::Opaque) {
            *color = [c.r(), c.g(), c.b()];
        }
    });
    *color != was
}

/// Colours to choose from. `name` is what each one is called.
pub(super) fn swatches(ui: &mut Ui, color: &mut Color, all: &[Color; 7], name: fn(usize) -> String) {
    // The last one is for any other colour.
    tiles(ui, all.len() + 1, all.len() + 1, 27.0, |ui, i, r, b| {
        let now = *color;
        let (own, this) = (i == all.len(), all.get(i).copied().unwrap_or(now));
        let on = this == now && (!own || !all.contains(&now));
        let ground = if own && !on { colors().raised } else { Color32::from_rgb(this[0], this[1], this[2]) };
        ui.painter().circle(r.center(), 10.0, ground, Stroke::new(1.0, Color32::from_rgba_unmultiplied(127, 130, 150, 100)));
        if own && !on {
            icon(ui.painter(), Icon::Plus, r.center(), 14.0, colors().dim);
        }
        if on || b.hovered() || b.has_focus() {
            ui.painter().circle_stroke(r.center(), 12.5, Stroke::new(2.0, if on { colors().accent } else { colors().dim }));
        }
        if !own {
            named(&b, &name(i + 1), Some(on));
            if b.clicked() {
                *color = this;
            }
            return;
        }
        named(&b, w().other_colour, Some(on));
        any_colour(&b.on_hover_text(w().other_colour), color);
    });
}

fn clicks(ui: &mut Ui, edit: &mut Edit) -> Option<Ask> {
    segments(ui, &mut edit.click.kind, &[(Effect::None, w().off), (Effect::Circle, w().circle), (Effect::Ripple, w().ripple), (Effect::Rings, w().rings)]);
    if edit.click.kind != Effect::None {
        swatches(ui, &mut edit.click.color, &COLORS, w().click_colour);
        slider(ui, w().size, &mut edit.click.size, 0.5..=2.5, TIMES, None);
    }
    ui.add_enabled_ui(edit.cursor_style != CursorStyle::Recorded, |ui| switch(ui, &mut edit.click_dip, w().click_dip));
    // C9.
    ui.add_space(4.0);
    heading(ui, w().sound);
    let (was, click) = (edit.click.sound, &mut edit.click);
    let all = [(ClickSound::None, w().off), (ClickSound::Soft, w().click_soft), (ClickSound::Mouse, w().click_mouse), (ClickSound::Drop, w().click_drop)];
    segments_called(ui, &mut click.sound, &all, |v| (w().for_row)(w().sound, v));
    if click.sound != ClickSound::None {
        sound::volume(ui, &(w().for_row)(w().volume, w().clicks), &mut click.volume, None);
    }
    ui.label(dim(w().click_sound_hint));
    (click.sound != was && click.sound != ClickSound::None).then_some(Ask::Click)
}
