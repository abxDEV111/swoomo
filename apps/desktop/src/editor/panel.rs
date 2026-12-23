//! The settings at the right of the editor.

use super::camera;
use super::chosen::{Chosen, Thing};
use super::timeline::{clock, length, times};
use crate::theme::{ACCENT, DIM, HOVER, RAISED, TEXT, dim, heading, named, segments, slider, switch};
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use swoomo_cursors::{Shape, Style as CursorStyle, draw};
use swoomo_export::Movie;
use swoomo_motion::{Smoothing, Style};
use swoomo_project::{Color, Cuts, Edit, Effect, Frame, SPEEDS};

type Pair = ([u8; 3], [u8; 3]);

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

const CURSORS: [(CursorStyle, &str); 6] = [
    (CursorStyle::Pop, "Pop"),
    (CursorStyle::Comic, "Comic"),
    (CursorStyle::Classic, "Classic"),
    (CursorStyle::Dark, "Dark"),
    (CursorStyle::Light, "Light"),
    (CursorStyle::Recorded, "Original"),
];

/// For click effects. The first one is this app's own.
const COLORS: [Color; 7] = [[255, 122, 69], [255, 205, 60], [70, 200, 120], [70, 140, 255], [235, 80, 150], [255, 255, 255], [20, 22, 28]];

/// What a button here asks for. The keys for it do the same, in `tools.rs`.
pub enum Ask {
    /// Delete what is chosen.
    Delete,
    /// Cut at this moment of the recording.
    Cut(i64),
    CutAtMarkers,
}

pub struct Panel {
    /// Comes back when the background is switched on again.
    frame: Frame,
    /// Seconds until the pointer hides, also while that is off.
    rest: f32,
    /// The marker whose name gets the keyboard.
    naming: Option<usize>,
    /// Whether clicks could be recorded.
    clicks: bool,
    swatches: Vec<TextureHandle>,
    /// An arrow, a caret and a hand for each style, and their size on screen.
    pointers: Vec<Vec<(TextureHandle, Vec2)>>,
}

impl Panel {
    pub fn new(ctx: &egui::Context, movie: &Movie, edit: &Edit) -> Self {
        let swatches = BACKGROUNDS.iter().enumerate().map(|(i, (a, b))| {
            const N: usize = 24;
            let pixels = (0..N * N).map(|p| {
                let k = (p % N + p / N) as f32 / (2 * N - 2) as f32;
                let mix = |i: usize| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * k) as u8;
                Color32::from_rgb(mix(0), mix(1), mix(2))
            });
            ctx.load_texture(format!("swatch {i}"), ColorImage::new([N, N], pixels.collect()), TextureOptions::LINEAR)
        });
        // Sharp on screens of twice the usual density as well.
        const FINE: f32 = 2.0;
        let texture = |w: u32, h: u32, rgba: &[u8], fine: f32| {
            let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba);
            (ctx.load_texture("pointer", image, TextureOptions::LINEAR), vec2(w as f32, h as f32) / fine)
        };
        let pointers = CURSORS.iter().map(|(style, _)| {
            if *style == CursorStyle::Recorded {
                return movie.pointers().iter().take(2).map(|c| texture(c.width, c.height, &c.rgba, 1.0)).collect();
            }
            let all = [Shape::Arrow, Shape::Text, Shape::Hand].into_iter();
            all.filter_map(|s| draw(s, *style, FINE * 0.85, 0)).map(|d| texture(d.width, d.height, &d.rgba, FINE)).collect()
        });
        Self { frame: edit.frame.clone().unwrap_or_default(), rest: edit.hide_idle.unwrap_or(3.0), naming: None, clicks: movie.has_clicks(), swatches: swatches.collect(), pointers: pointers.collect() }
    }

    /// The next picture puts the keyboard into this marker's name.
    pub fn name_marker(&mut self, i: usize) {
        self.naming = Some(i);
    }

    /// What is chosen on the timeline. It stands above the rest, which scrolls.
    pub fn chosen(&mut self, ui: &mut Ui, edit: &mut Edit, cuts: &mut Cuts, chosen: &Chosen) -> Option<Ask> {
        ui.spacing_mut().item_spacing = vec2(8.0, 9.0);
        match chosen.only() {
            Some(Thing::Clip(i)) if i < cuts.clips().len() => segment(ui, cuts, i),
            Some(Thing::Marker(i)) if i < edit.markers.len() => self.marker(ui, edit, cuts, i),
            None if !chosen.is_empty() => several(ui, cuts, chosen),
            _ => None,
        }
    }

    /// `camera` is there if a camera was recorded.
    pub fn show(&mut self, ui: &mut Ui, edit: &mut Edit, cuts: &Cuts, camera: Option<camera::Shown>) {
        ui.spacing_mut().item_spacing = vec2(8.0, 9.0);
        if let Some(s) = camera {
            camera::settings(ui, &mut edit.camera, cuts, &s);
            ui.add_space(12.0);
        }
        self.background(ui, edit);
        ui.add_space(12.0);
        self.cursor(ui, edit);
        ui.add_space(12.0);
        clicks(ui, edit);
        ui.add_space(12.0);
        heading(ui, "ZOOM");
        let any = edit.zooms.as_ref().is_none_or(|z| z.iter().any(|z| z.auto));
        ui.add_enabled_ui(any, |ui| switch(ui, &mut edit.auto_zoom, if self.clicks { "Zoom in on clicks" } else { "Zoom in where the pointer rests" }));
        if !self.clicks {
            ui.label(dim("Clicks could not be recorded, so this is a guess."));
        }
        ui.label(dim("Shift+Z does the same. Zooms that you add or change always stay."));
        if let Some(z) = &edit.zooms {
            let (none, clicks) = (z.is_empty(), self.clicks);
            ui.label(dim("You changed the zooms, so all of them stay as you left them."));
            ui.horizontal(|ui| {
                let hint = if clicks { "Back to the automatic zooms, from the clicks" } else { "Back to the automatic zooms, from where the pointer rests" };
                if ui.button("Make zooms again").on_hover_text(hint).clicked() {
                    (edit.zooms, edit.auto_zoom) = (None, true);
                } else if ui.add_enabled(!none, egui::Button::new("Remove all")).clicked() {
                    edit.zooms = Some(vec![]);
                }
            });
        } else {
            ui.label(dim("Click a zoom on the timeline to change it, or a free place there to add one."));
        }
        ui.add_enabled_ui(edit.zooms.as_ref().map_or(edit.auto_zoom, |z| z.iter().any(|z| edit.shows(z))), |ui| {
            segments(ui, &mut edit.style, &[(Style::Focused, "Focused"), (Style::Smooth, "Smooth")]);
        });
    }

    fn marker(&mut self, ui: &mut Ui, edit: &mut Edit, cuts: &Cuts, i: usize) -> Option<Ask> {
        let mut ask = None;
        let several = edit.markers.len() > 1;
        card(ui, |ui| {
            let m = &mut edit.markers[i];
            ui.horizontal(|ui| {
                heading(ui, "MARKER");
                if let Some(t) = cuts.video(m.t) {
                    ui.label(dim(clock(t)));
                }
            });
            let r = ui.add(egui::TextEdit::singleline(&mut m.name).hint_text("Name, if you like").char_limit(60).desired_width(f32::INFINITY));
            if self.naming.take() == Some(i) {
                r.request_focus();
            }
            ui.label(dim("Only you see markers. They are never in the video."));
            ui.horizontal_wrapped(|ui| {
                if ui.button("Cut here").on_hover_text("Cuts the strip that you clicked last").clicked() {
                    ask = Some(Ask::Cut(m.t));
                }
                if several && ui.button("Cut at all markers").on_hover_text("Shift+C").clicked() {
                    ask = Some(Ask::CutAtMarkers);
                }
                if ui.button("Delete marker").on_hover_text("Delete or X").clicked() {
                    ask = Some(Ask::Delete);
                }
            });
        });
        ask
    }

    fn background(&mut self, ui: &mut Ui, edit: &mut Edit) {
        heading(ui, "BACKGROUND");
        let mut on = edit.frame.is_some();
        if switch(ui, &mut on, "Background and frame") {
            edit.frame = on.then(|| self.frame.clone());
        }
        let Some(f) = &mut edit.frame else { return };
        egui::Grid::new("swatches").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
            for (i, t) in self.swatches.iter().enumerate() {
                let (r, b) = ui.allocate_exact_size(vec2(42.0, 32.0), Sense::click());
                egui::Image::new((t.id(), r.size())).corner_radius(7.0).paint_at(ui, r);
                ui.painter().rect_stroke(r, 7.0, Stroke::new(1.0, Color32::from_white_alpha(28)), StrokeKind::Inside);
                let chosen = f.background == BACKGROUNDS[i];
                if chosen || b.hovered() || b.has_focus() {
                    ui.painter().rect_stroke(r.expand(1.5), 8.0, Stroke::new(2.0, if chosen { ACCENT } else { DIM }), StrokeKind::Middle);
                }
                named(&b, &format!("Background {}", i + 1), Some(chosen));
                if b.clicked() {
                    f.background = BACKGROUNDS[i];
                }
                if i % 6 == 5 {
                    ui.end_row();
                }
            }
        });
        let pixels = |v: f32| format!("{v:.0}");
        slider(ui, "Padding", &mut f.padding, 0.0..=200.0, &pixels);
        slider(ui, "Corners", &mut f.corners, 0.0..=60.0, &pixels);
        slider(ui, "Shadow", &mut f.shadow, 0.0..=1.0, &|v| format!("{:.0}%", v * 100.0));
        slider(ui, "Border", &mut f.inset, 0.0..=40.0, &pixels);
        self.frame = f.clone();
    }

    fn cursor(&mut self, ui: &mut Ui, edit: &mut Edit) {
        heading(ui, "CURSOR");
        egui::Grid::new("cursors").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
            for (i, (style, name)) in CURSORS.iter().enumerate() {
                let (r, b) = ui.allocate_exact_size(vec2(92.0, 66.0), Sense::click());
                let on = edit.cursor_style == *style;
                let p = ui.painter();
                p.rect_filled(r, 9.0, if b.hovered() { HOVER } else { RAISED });
                if on || b.has_focus() {
                    p.rect_stroke(r, 9.0, Stroke::new(if on { 2.0 } else { 1.0 }, ACCENT), StrokeKind::Inside);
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
                ui.painter().text(pos2(r.center().x, r.bottom() - 10.0), Align2::CENTER_CENTER, *name, FontId::proportional(11.5), if on { TEXT } else { DIM });
                named(&b, &format!("{name} cursor"), Some(on));
                if b.clicked() {
                    edit.cursor_style = *style;
                }
                if i % 3 == 2 {
                    ui.end_row();
                }
            }
        });
        slider(ui, "Size", &mut edit.cursor_size, 1.0..=4.0, &|v| format!("{v:.1}×"));
        ui.label(crate::theme::dim("Movement"));
        segments(ui, &mut edit.cursor, &[(Smoothing::Smooth, "Smooth"), (Smoothing::Medium, "Medium"), (Smoothing::Rapid, "Rapid"), (Smoothing::None, "Exact")]);
        ui.add_enabled_ui(edit.cursor != Smoothing::None, |ui| switch(ui, &mut edit.steady, "Remove shaking"));
        slider(ui, "Blur", &mut edit.cursor_blur, 0.0..=1.0, &|v| if v < 0.005 { "Off".into() } else { format!("{:.0}%", v * 100.0) });
        let mut hide = edit.hide_idle.is_some();
        if switch(ui, &mut hide, "Hide when it does not move") {
            edit.hide_idle = hide.then_some(self.rest);
        }
        if let Some(s) = &mut edit.hide_idle {
            slider(ui, "After", s, 1.0..=10.0, &|v| format!("{v:.1} s"));
            self.rest = *s;
        }
    }
}

/// A box that stands out at the top.
pub fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let frame = egui::Frame::new().fill(Color32::from_rgb(26, 27, 31)).stroke(Stroke::new(1.0, ACCENT.gamma_multiply(0.5)));
    egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 10, bottom: 0 }).show(ui, |ui| {
        frame.corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    });
}

fn segment(ui: &mut Ui, cuts: &mut Cuts, i: usize) -> Option<Ask> {
    let mut ask = None;
    let (clip, count) = (cuts.clips()[i], cuts.clips().len());
    card(ui, |ui| {
        heading(ui, &format!("SEGMENT {} OF {count}", i + 1));
        let recorded = clip.end - clip.start;
        ui.label(if clip.speed == 1.0 { dim(length(recorded)) } else { dim(format!("{} in the video, {} recorded", length(clip.length()), length(recorded))) });
        speed(ui, cuts, &[i]);
        ui.horizontal(|ui| {
            let now = cuts.clips()[i].speed;
            let same = cuts.clips().iter().all(|c| c.speed == now);
            if ui.add_enabled(count > 1 && !same, egui::Button::new("Same for all")).clicked() {
                (0..count).for_each(|k| cuts.set_speed(k, now));
            }
            if ui.add_enabled(count > 1, egui::Button::new("Delete")).on_hover_text("Delete or X").clicked() {
                ask = Some(Ask::Delete);
            }
        });
    });
    ask
}

/// E17. For several things at once.
fn several(ui: &mut Ui, cuts: &mut Cuts, chosen: &Chosen) -> Option<Ask> {
    let mut ask = None;
    card(ui, |ui| {
        heading(ui, &chosen.say().to_uppercase());
        let clips = chosen.numbers(Thing::Clip);
        if !clips.is_empty() {
            let long = clips.iter().map(|i| cuts.clips()[*i].length()).sum();
            ui.label(dim(format!("{} in the video", length(long))));
            speed(ui, cuts, &clips);
        }
        let parts = chosen.numbers(Thing::Part).len();
        if ui.button(if parts == chosen.len() { "Hide the camera there" } else { "Delete all of these" }).on_hover_text("Delete or X").clicked() {
            ask = Some(Ask::Delete);
        }
        ui.label(dim("Click with Ctrl to add one or take one out."));
    });
    ask
}

/// The speed of these segments. There is at least one.
fn speed(ui: &mut Ui, cuts: &mut Cuts, which: &[usize]) {
    let first = cuts.clips()[which[0]].speed;
    let same = which.iter().all(|i| cuts.clips()[*i].speed == first);
    // If they differ, no button is lit.
    let now = same.then_some(first);
    let mut to = now;
    segments(ui, &mut to, &[(Some(0.5), "0.5×"), (Some(1.0), "1×"), (Some(1.5), "1.5×"), (Some(2.0), "2×"), (Some(4.0), "4×"), (Some(8.0), "8×")]);
    let mut pulled = first;
    slider(ui, "Speed", &mut pulled, SPEEDS, &|v| if same { times(v) } else { "Mixed".into() });
    if pulled != first {
        // The slider stops at steps of 0.05.
        to = Some((pulled * 20.0).round() / 20.0);
    }
    if let Some(v) = to.filter(|_| to != now) {
        which.iter().for_each(|i| cuts.set_speed(*i, v));
    }
    if which.iter().any(|i| cuts.clips()[*i].speed > 4.0) {
        ui.label(dim("Faster than 4×, the sound is off."));
    }
}

fn clicks(ui: &mut Ui, edit: &mut Edit) {
    heading(ui, "CLICKS");
    segments(ui, &mut edit.click.kind, &[(Effect::None, "Off"), (Effect::Circle, "Circle"), (Effect::Ripple, "Ripple"), (Effect::Rings, "Rings")]);
    if edit.click.kind != Effect::None {
        ui.horizontal(|ui| {
            for (i, c) in COLORS.iter().enumerate() {
                let (r, b) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let on = edit.click.color == *c;
                ui.painter().circle(r.center(), 10.0, Color32::from_rgb(c[0], c[1], c[2]), Stroke::new(1.0, Color32::from_white_alpha(50)));
                if on || b.hovered() || b.has_focus() {
                    ui.painter().circle_stroke(r.center(), 12.5, Stroke::new(2.0, if on { ACCENT } else { DIM }));
                }
                named(&b, &format!("Click colour {}", i + 1), Some(on));
                if b.clicked() {
                    edit.click.color = *c;
                }
            }
            ui.color_edit_button_srgb(&mut edit.click.color).on_hover_text("Another colour");
        });
        slider(ui, "Size", &mut edit.click.size, 0.5..=2.5, &|v| format!("{v:.1}×"));
    }
    ui.add_enabled_ui(edit.cursor_style != CursorStyle::Recorded, |ui| switch(ui, &mut edit.click_dip, "Cursor shrinks with a click"));
}
