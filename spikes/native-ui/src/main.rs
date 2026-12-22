//! "Dark studio" editor mock-up in egui, with a live wgpu preview.
//! Draws the same 1280x720 scene as `spikes/preview`, but needs no copy.
//!
//! Usage: native-ui [seconds] [screenshot.png]   (0 seconds = stay open)

mod scene;
mod scene_gl;

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use spike_common::now_ns;
use std::path::PathBuf;

const BG: Color32 = Color32::from_rgb(13, 14, 16);
const PANEL: Color32 = Color32::from_rgb(20, 21, 24);
const RAISED: Color32 = Color32::from_rgb(32, 34, 39);
const LINE: Color32 = Color32::from_rgb(42, 44, 50);
const TEXT: Color32 = Color32::from_rgb(222, 224, 229);
const DIM: Color32 = Color32::from_rgb(145, 149, 159);
const ACCENT: Color32 = Color32::from_rgb(255, 122, 69);
const LENGTH: f32 = 100.0;
/// Skip start-up when measuring.
const WARM_NS: i64 = 2_000_000_000;

const FALLBACK: &str = "SWOOMO_RENDERER";

/// Tries wgpu, then starts again with plain OpenGL. A process can open its
/// event loop only once, so the second try needs a fresh process.
fn main() -> eframe::Result {
    let gl = std::env::var(FALLBACK).is_ok_and(|v| v == "gl");
    let result = run(gl);
    if let Err(e) = &result && !gl {
        use std::os::unix::process::CommandExt;
        println!("wgpu failed ({e}); trying plain OpenGL");
        let exe = std::env::current_exe().expect("own path");
        let e = std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(FALLBACK, "gl").exec();
        eprintln!("restart failed: {e}");
    }
    result
}

/// The start of Xlib's `XErrorEvent`.
#[repr(C)]
struct XError {
    kind: std::ffi::c_int,
    display: *mut std::ffi::c_void,
    resource: std::ffi::c_ulong,
    serial: std::ffi::c_ulong,
    code: u8,
    request: u8,
    minor: u8,
}

/// Mesa 18.3 (Debian 10, CentOS 7) sends a late error about an old GL context.
/// winit treats any X error as fatal, so drop this one: an extension request
/// (128 and up) with GLX minor code 16, `X_GLXVendorPrivate`.
fn ignore_stale_glx_error() {
    winit::platform::x11::register_xlib_error_hook(Box::new(|_, event| {
        // SAFETY: Xlib passes a valid XErrorEvent for the length of the call.
        let e = unsafe { &*event.cast::<XError>() };
        let stale = e.request >= 128 && e.minor == 16;
        if stale {
            println!("ignored a stale GLX error (code {})", e.code);
        }
        stale
    }));
}

enum Preview {
    Wgpu(scene::Scene),
    Gl(scene_gl::Scene),
}

fn run(gl: bool) -> eframe::Result {
    if gl {
        ignore_stale_glx_error();
    }
    let mut args = std::env::args().skip(1);
    let secs = args.next().map_or(0, |s| s.parse().expect("seconds"));
    let shot = args.next().map(PathBuf::from);
    let options = eframe::NativeOptions {
        renderer: if gl { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu },
        viewport: egui::ViewportBuilder::default()
            .with_title("Swoomo native UI spike")
            .with_app_id("dev.swoomo.nativespike")
            .with_inner_size([1600.0, 960.0]),
        ..Default::default()
    };
    eframe::run_native("swoomo-native-spike", options, Box::new(move |cc| {
        style(&cc.egui_ctx);
        let scene = if let Some(gpu) = &cc.wgpu_render_state {
            let info = gpu.adapter.get_info();
            println!("gpu: {} ({:?})", info.name, info.backend);
            // Without a graphics card, plain OpenGL is about ten times faster.
            if info.device_type == eframe::wgpu::DeviceType::Cpu {
                return Err("no graphics card".into());
            }
            Preview::Wgpu(scene::Scene::new(gpu))
        } else {
            use eframe::glow::HasContext;
            let gl = cc.gl.as_ref().ok_or("no OpenGL")?;
            // SAFETY: reads two strings from the current context.
            let (name, version) = unsafe { (gl.get_parameter_string(eframe::glow::RENDERER), gl.get_parameter_string(eframe::glow::VERSION)) };
            println!("gpu: {name} (plain OpenGL {version})");
            Preview::Gl(scene_gl::Scene::new(gl)?)
        };
        Ok(Box::new(App {
            scene,
            start: now_ns(), secs, shot, frames: vec![], cpu: None,
            tab: 0, playing: true, time: 12.0, last: now_ns(),
            padding: 48.0, corners: 14.0, shadow: 60.0, background: 1, smooth: true, zoom: 1,
        }))
    }))
}

fn style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.slider_width = 170.0;
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = BG;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT.gamma_multiply(0.35);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.slider_trailing_fill = true;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.corner_radius = CornerRadius::same(6);
            w.bg_fill = RAISED;
            w.weak_bg_fill = RAISED;
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, DIM);
    });
}

struct App {
    scene: Preview,
    start: i64,
    secs: i64,
    shot: Option<PathBuf>,
    frames: Vec<i64>,
    cpu: Option<(i64, f64)>,
    tab: usize,
    playing: bool,
    time: f32,
    last: i64,
    padding: f32,
    corners: f32,
    shadow: f32,
    background: usize,
    smooth: bool,
    zoom: usize,
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let now = now_ns();
        let dt = (now - self.last) as f32 / 1e9;
        self.last = now;
        if ui.input(|i| i.key_pressed(egui::Key::Space)) {
            self.playing = !self.playing;
        }
        if self.playing {
            self.time = (self.time + dt) % LENGTH;
            ui.ctx().request_repaint();
        }
        self.measure(ui.ctx(), now);
        if let (Preview::Wgpu(s), Some(gpu)) = (&self.scene, frame.wgpu_render_state()) {
            s.draw(gpu, self.time);
        }

        let fill = |c| egui::Frame::new().fill(c).inner_margin(12);
        egui::Panel::top("bar").frame(fill(PANEL)).show(ui, |ui| self.top_bar(ui));
        egui::Panel::bottom("timeline").frame(fill(PANEL)).show(ui, |ui| self.timeline(ui));
        egui::Panel::right("settings").exact_size(320.0).resizable(false).frame(fill(PANEL)).show(ui, |ui| self.settings(ui));
        egui::CentralPanel::default().frame(fill(BG)).show(ui, |ui| self.preview(ui));
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
            ui.painter().circle_stroke(r.center(), 7.0, Stroke::new(2.5, ACCENT));
            ui.label(RichText::new("Swoomo").strong().size(15.0));
            ui.add_space(8.0);
            ui.label(RichText::new("My recording").color(DIM));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let _ = ui.add(egui::Button::new(RichText::new("Export").color(BG).strong()).fill(ACCENT));
                let _ = ui.button("Share");
                ui.label(RichText::new("16:9   1080p   60 fps").color(DIM));
            });
        });
    }

    fn settings(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            for (i, t) in ["Look", "Cursor", "Camera", "Audio"].iter().enumerate() {
                let on = self.tab == i;
                if ui.add(egui::Button::new(RichText::new(*t).color(if on { TEXT } else { DIM })).fill(if on { RAISED } else { PANEL })).clicked() {
                    self.tab = i;
                }
            }
        });
        ui.separator();
        heading(ui, "BACKGROUND");
        ui.horizontal_wrapped(|ui| {
            for (i, (a, b)) in SWATCHES.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(66.0, 44.0), Sense::click());
                gradient(ui, r, *a, *b);
                if self.background == i {
                    ui.painter().rect_stroke(r.expand(2.0), 4.0, Stroke::new(2.0, ACCENT), StrokeKind::Outside);
                }
                if resp.clicked() {
                    self.background = i;
                }
            }
        });
        heading(ui, "FRAME");
        slider(ui, "Padding", &mut self.padding, 0.0..=120.0);
        slider(ui, "Corners", &mut self.corners, 0.0..=40.0);
        slider(ui, "Shadow", &mut self.shadow, 0.0..=100.0);
        heading(ui, "ANIMATION");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.smooth, false, "Focused");
            ui.selectable_value(&mut self.smooth, true, "Smooth");
        });
    }

    fn preview(&mut self, ui: &mut Ui) {
        let area = ui.available_rect_before_wrap();
        let size = fit(area.size() - Vec2::splat(16.0));
        let canvas = Rect::from_center_size(area.center(), size);
        let (a, b) = SWATCHES[self.background];
        gradient(ui, canvas, a, b);
        let k = size.x / 1280.0;
        let shot = Rect::from_center_size(canvas.center(), fit(size - Vec2::splat(self.padding * 2.0 * k)));
        let radius = CornerRadius::same((self.corners * k) as u8);
        ui.painter().add(egui::epaint::Shadow {
            offset: [0, 10], blur: (self.shadow * 0.6) as u8, spread: 0,
            color: Color32::from_black_alpha((self.shadow * 1.6) as u8),
        }.as_shape(shot, radius));
        match &self.scene {
            Preview::Wgpu(s) => egui::Image::new((s.id, shot.size())).corner_radius(radius).paint_at(ui, shot),
            Preview::Gl(s) => {
                ui.painter().add(s.paint(shot, self.time));
            }
        }
    }

    fn timeline(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.button(if self.playing { "Pause" } else { "Play" }).clicked() {
                self.playing = !self.playing;
            }
            let t = |s: f32| format!("{:02}:{:04.1}", (s / 60.0) as u32, s % 60.0);
            ui.label(RichText::new(t(self.time)).monospace());
            ui.label(RichText::new(format!("/ {}", t(LENGTH))).monospace().color(DIM));
        });
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 150.0), Sense::click_and_drag());
        let p = ui.painter_at(r);
        let x = |s: f32| r.left() + s / LENGTH * r.width();
        let row = |a: f32, b: f32, y: f32, h: f32| Rect::from_min_max(pos2(x(a) + 1.0, r.top() + y), pos2(x(b) - 1.0, r.top() + y + h));
        for s in (0..=100).step_by(5) {
            let major = s % 10 == 0;
            p.line_segment([pos2(x(s as f32), r.top()), pos2(x(s as f32), r.top() + if major { 8.0 } else { 4.0 })], Stroke::new(1.0, LINE));
            if major && s < 100 {
                p.text(pos2(x(s as f32) + 4.0, r.top()), Align2::LEFT_TOP, format!("{s}s"), FontId::proportional(10.0), DIM);
            }
        }
        for (a, b) in [(0.0, 57.0), (57.0, 100.0)] {
            let c = row(a, b, 20.0, 50.0);
            p.rect_filled(c, 6.0, RAISED);
            let n = (c.width() / 3.0) as usize;
            for i in 0..n {
                let s = i as f32 * 0.7 + a;
                let h = ((s * 0.31).sin() * (s * 0.083).cos()).abs() * 16.0 + 1.5;
                let cx = c.left() + 2.0 + i as f32 * 3.0;
                p.line_segment([pos2(cx, c.center().y - h), pos2(cx, c.center().y + h)], Stroke::new(1.5, Color32::from_rgb(86, 91, 103)));
            }
        }
        for (i, (a, b, level)) in [(8.0, 22.0, "2.0x"), (31.0, 44.0, "1.8x"), (63.0, 82.0, "2.2x")].into_iter().enumerate() {
            let z = row(a, b, 80.0, 28.0);
            let on = self.zoom == i;
            p.rect(z, 6.0, ACCENT.gamma_multiply(if on { 0.45 } else { 0.2 }), Stroke::new(if on { 1.5 } else { 1.0 }, ACCENT.gamma_multiply(if on { 1.0 } else { 0.5 })), StrokeKind::Inside);
            p.text(z.center(), Align2::CENTER_CENTER, level, FontId::proportional(12.0), TEXT);
        }
        let m = row(0.0, 100.0, 118.0, 22.0);
        p.rect_filled(m, 6.0, Color32::from_rgb(26, 40, 44));
        p.text(m.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, "Microphone", FontId::proportional(11.0), Color32::from_rgb(120, 180, 190));
        if let Some(at) = resp.interact_pointer_pos() {
            self.time = ((at.x - r.left()) / r.width() * LENGTH).clamp(0.0, LENGTH - 0.01);
        }
        let px = x(self.time);
        p.line_segment([pos2(px, r.top()), pos2(px, r.bottom())], Stroke::new(1.5, Color32::WHITE));
        p.circle_filled(pos2(px, r.top() + 4.0), 5.0, Color32::WHITE);
    }

    fn measure(&mut self, ctx: &egui::Context, now: i64) {
        let run = now - self.start;
        if run < WARM_NS || self.secs == 0 {
            return;
        }
        self.cpu.get_or_insert_with(|| (now, cpu_seconds()));
        if let Some(gap) = self.frames.last().map(|l| (now - l) / 1_000_000).filter(|g| *g > 100) {
            let (focused, occluded) = ctx.input(|i| (i.viewport().focused, i.viewport().occluded));
            println!("gap of {gap} ms at {:.1} s; focused {focused:?}, occluded {occluded:?}", run as f64 / 1e9);
        }
        self.frames.push(now);
        if let Some(path) = self.shot.take() {
            ctx.request_screenshot(move |i| {
                let rgba: Vec<u8> = i.pixels().iter().flat_map(|c| c.to_array()).collect();
                spike_common::write_png(&path, i.resolution()[0] as u32, i.resolution()[1] as u32, &rgba).expect("write screenshot");
            });
        }
        if run > WARM_NS + self.secs * 1_000_000_000 && self.frames.len() > 2 {
            let (t0, c0) = self.cpu.unwrap();
            let secs = (now - t0) as f64 / 1e9;
            let mut gaps: Vec<f64> = self.frames.windows(2).map(|w| (w[1] - w[0]) as f64 / 1e6).collect();
            gaps.sort_by(f64::total_cmp);
            let at = |q: f64| gaps[((gaps.len() - 1) as f64 * q) as usize];
            println!("{:.1} fps over {secs:.1} s; gap p50 {:.1}, p95 {:.1}, p99 {:.1}, max {:.1} ms", gaps.len() as f64 / secs, at(0.5), at(0.95), at(0.99), at(1.0));
            println!("cpu: {:.0}% of one core", (cpu_seconds() - c0) / secs * 100.0);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            self.secs = 0;
        }
    }
}

const SWATCHES: [(Color32, Color32); 4] = [
    (Color32::from_rgb(38, 70, 160), Color32::from_rgb(120, 60, 190)),
    (Color32::from_rgb(255, 140, 90), Color32::from_rgb(190, 50, 110)),
    (Color32::from_rgb(20, 120, 110), Color32::from_rgb(20, 50, 90)),
    (Color32::from_rgb(70, 74, 84), Color32::from_rgb(30, 32, 38)),
];

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).size(10.5).color(DIM));
}

fn slider(ui: &mut Ui, name: &str, v: &mut f32, range: std::ops::RangeInclusive<f32>) {
    ui.horizontal(|ui| {
        ui.add_sized([62.0, 20.0], egui::Label::new(name).halign(egui::Align::LEFT));
        ui.add(egui::Slider::new(v, range).max_decimals(0));
    });
}

fn fit(s: Vec2) -> Vec2 {
    let w = s.x.min(s.y * 16.0 / 9.0).max(1.0);
    vec2(w, w * 9.0 / 16.0)
}

fn gradient(ui: &Ui, r: Rect, a: Color32, b: Color32) {
    let mid = Color32::from_rgb(a.r().midpoint(b.r()), a.g().midpoint(b.g()), a.b().midpoint(b.b()));
    let mut m = egui::Mesh::default();
    let corners: [(Pos2, Color32); 4] = [(r.left_top(), a), (r.right_top(), mid), (r.right_bottom(), b), (r.left_bottom(), mid)];
    for (p, c) in corners {
        m.colored_vertex(p, c);
    }
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    ui.painter().add(m);
}

fn cpu_seconds() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let f: Vec<&str> = s.rsplit(") ").next().unwrap_or("").split(' ').collect();
    let t = |i: usize| f.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    (t(11) + t(12)) / 100.0
}
