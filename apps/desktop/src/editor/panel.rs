//! The settings at the right of the editor.

use crate::theme::{ACCENT, DIM, HOVER, RAISED, TEXT, heading, named, segments, slider, switch};
use eframe::egui::{self, Align2, Color32, ColorImage, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, pos2, vec2};
use swoomo_cursors::{Shape, Style as CursorStyle, draw};
use swoomo_export::Movie;
use swoomo_motion::{Smoothing, Style};
use swoomo_project::{Edit, Frame};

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
    (CursorStyle::Mac, "Mac-like"),
    (CursorStyle::Dark, "Dark"),
    (CursorStyle::Light, "Light"),
    (CursorStyle::Recorded, "Original"),
];

pub struct Panel {
    /// Comes back when the background is switched on again.
    frame: Frame,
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
        Self { frame: edit.frame.clone().unwrap_or_default(), swatches: swatches.collect(), pointers: pointers.collect() }
    }

    pub fn show(&mut self, ui: &mut Ui, edit: &mut Edit) {
        ui.spacing_mut().item_spacing = vec2(8.0, 9.0);
        self.background(ui, edit);
        ui.add_space(12.0);
        self.cursor(ui, edit);
        ui.add_space(12.0);
        heading(ui, "ZOOM");
        switch(ui, &mut edit.auto_zoom, "Zoom in on clicks");
        ui.add_enabled_ui(edit.auto_zoom, |ui| {
            segments(ui, &mut edit.style, &[(Style::Focused, "Focused"), (Style::Smooth, "Smooth")]);
        });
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

    fn cursor(&self, ui: &mut Ui, edit: &mut Edit) {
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
    }
}
