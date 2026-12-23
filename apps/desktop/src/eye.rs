//! R5. Your own picture before recording starts, like a mirror. It closes when
//! the recording begins, or it would be in the video.

use crate::app::App;
use crate::engine::{Shared, lock};
use crate::theme::colors;
use crate::words::bar as w;
use anyhow::ensure;
use eframe::egui::{self, Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, ViewportCommand, ViewportId, pos2, vec2};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use swoomo_camera::{Camera, Choice};
use swoomo_media::{Image, JpegDecoder};

const WIDTH: f32 = 224.0;
/// Room around it for the shadow, and to the screen's edge.
const MARGIN: f32 = 14.0;
/// The camera goes off when nobody has seen it for this long. Wayland does not
/// say that a window is minimised or covered: it only stops drawing it.
const UNSEEN: Duration = Duration::from_secs(2);
/// A camera that shows nothing for this long does not work.
const PATIENCE: Duration = Duration::from_secs(4);

enum Sight {
    Waiting,
    /// Not taken over by the window yet.
    New(ColorImage),
    Shown,
    Blind(String),
}

/// What the camera's thread and the window share.
struct Look {
    sight: Sight,
    /// When the window last drew it.
    drawn: Instant,
}

/// The camera, for as long as this is here.
pub struct Eye {
    choice: Choice,
    look: Shared<Look>,
    picture: Option<egui::TextureHandle>,
    /// Where it was put, once.
    at: Option<Pos2>,
}

fn viewport() -> ViewportId {
    ViewportId::from_hash_of("mirror")
}

impl Eye {
    /// Opens, changes or closes the camera.
    pub fn look(eye: &mut Option<Self>, want: Option<Choice>, ctx: &egui::Context) {
        if eye.as_ref().map(|e| &e.choice) == want.as_ref() {
            return;
        }
        let at = eye.take().and_then(|e| e.at);
        *eye = want.map(|choice| {
            let look = Arc::new(Mutex::new(Look { sight: Sight::Waiting, drawn: Instant::now() }));
            let watcher = Watcher { choice: choice.clone(), look: Arc::downgrade(&look), ctx: ctx.clone() };
            std::thread::spawn(move || watcher.watch());
            Self { choice, look, picture: None, at }
        });
    }
}

#[derive(PartialEq)]
enum Viewer {
    Here,
    /// The window is not drawn at the moment.
    Away,
    /// The window wants no camera any more.
    Gone,
}

/// Runs on its own thread.
struct Watcher {
    choice: Choice,
    look: Weak<Mutex<Look>>,
    ctx: egui::Context,
}

impl Watcher {
    fn viewer(&self) -> Viewer {
        match self.look.upgrade() {
            None => Viewer::Gone,
            Some(l) if lock(&l).drawn.elapsed() > UNSEEN => Viewer::Away,
            Some(_) => Viewer::Here,
        }
    }

    fn show(&self, s: Sight) {
        if let Some(l) = self.look.upgrade() {
            lock(&l).sight = s;
            self.ctx.request_repaint_of(ViewportId::ROOT);
        }
    }

    /// Shows pictures while someone looks. A camera that is missing may come
    /// back.
    fn watch(&self) {
        let tell = |what: &str| if std::env::var_os("SWOOMO_STATS").is_some() { eprintln!("camera {what}") };
        loop {
            match self.viewer() {
                Viewer::Gone => return,
                Viewer::Away => {}
                Viewer::Here => {
                    tell("on");
                    let end = self.film();
                    tell("off");
                    match end {
                        Ok(()) => self.show(Sight::Waiting),
                        Err(e) => {
                            self.show(Sight::Blind(format!("{e:#}")));
                            std::thread::sleep(Duration::from_secs(2));
                        }
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// Returns when nobody looks any more.
    fn film(&self) -> anyhow::Result<()> {
        let (mut camera, mut decoder, mut image) = (Camera::open(&self.choice)?, JpegDecoder::new()?, Image::default());
        let mut last = Instant::now();
        while self.viewer() == Viewer::Here {
            // If this one is damaged, the next one may be good.
            if camera.shot()?.is_none_or(|s| decoder.decode_camera(&s.jpeg, 200, &mut image).is_err()) {
                ensure!(last.elapsed() < PATIENCE, w().camera_sleeps);
                // The window would look unused if it had nothing to draw.
                self.ctx.request_repaint_of(ViewportId::ROOT);
                continue;
            }
            last = Instant::now();
            let size = [image.width as usize, image.height as usize];
            let pixels = image.data.as_chunks::<4>().0.iter().map(|p| Color32::from_rgb(p[2], p[1], p[0])).collect();
            self.show(Sight::New(ColorImage::new(size, pixels)));
        }
        Ok(())
    }
}

impl App {
    /// Shows it at the corner where the video will have it. Returns its place
    /// if it is in the bar's own window.
    pub fn mirror(&mut self, ctx: &egui::Context, bar: Rect) -> Option<Rect> {
        let mut eye = self.eye.take()?;
        let margin = if self.composited { MARGIN } else { 0.0 };
        let size = vec2(WIDTH, (WIDTH * 9.0 / 16.0).round()) + Vec2::splat(2.0 * margin);
        let corner = |free: Rect| free.right_bottom() - size - Vec2::splat(24.0 - margin);
        if self.cover(ctx).is_some() {
            let room = self.around(ctx, bar)?.0;
            let r = Rect::from_min_size(corner(room), size).shrink(margin);
            egui::Area::new(egui::Id::unique("mirror")).fixed_pos(r.min).show(ctx, |ui| face(ui, r, &mut eye, self.composited));
            self.eye = Some(eye);
            return Some(r);
        }
        let mut b = egui::ViewportBuilder::default()
            .with_title(w().camera_window)
            .with_app_id("swoomo")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false)
            .with_window_type(egui::X11WindowType::Utility)
            .with_resizable(false)
            .with_inner_size(size);
        if eye.at.is_none() {
            eye.at = self.around(ctx, bar).map(|(free, _)| corner(free));
        }
        // Only at first: it may be pulled away.
        b = eye.at.map_or(b.clone(), |p| b.with_position(p));
        let composited = self.composited;
        ctx.show_viewport_immediate(viewport(), b, |ui, _| {
            let r = Rect::from_min_size(Pos2::ZERO, size).shrink(margin);
            if face(ui, r, &mut eye, composited) {
                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
            }
        });
        self.eye = Some(eye);
        None
    }
}

/// Returns true when it is pulled.
fn face(ui: &mut Ui, r: Rect, eye: &mut Eye, composited: bool) -> bool {
    let b = ui.interact(r, ui.scope_id().with("face"), Sense::drag());
    b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, w().your_camera));
    let mut look = lock(&eye.look);
    look.drawn = Instant::now();
    if let Sight::New(_) = look.sight
        && let Sight::New(i) = std::mem::replace(&mut look.sight, Sight::Shown)
    {
        match &mut eye.picture {
            Some(t) => t.set(i, egui::TextureOptions::LINEAR),
            None => eye.picture = Some(ui.ctx().load_texture("camera", i, egui::TextureOptions::LINEAR)),
        }
    }
    let round = CornerRadius::same(if composited { 14 } else { 0 });
    let p = ui.painter();
    p.add(ui.visuals().popup_shadow.as_shape(r, round));
    p.rect_filled(r, round, colors().panel);
    let text = |t: &str, color| {
        let g = p.layout(t.to_owned(), FontId::proportional(12.5), color, r.width() - 24.0);
        p.galley(r.center() - g.size() / 2.0, g, color);
    };
    match (&look.sight, &eye.picture) {
        (Sight::Blind(why), _) => {
            let mut c = why.chars();
            let first: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
            text(&format!("{first}."), colors().text);
        }
        (Sight::Shown | Sight::New(_), Some(t)) => {
            // Fills the frame, and left stays left, as in a mirror.
            let size = t.resolution_vec2();
            let k = (r.width() / size.x).max(r.height() / size.y);
            let part = vec2(r.width() / k / size.x, r.height() / k / size.y);
            let (from, to) = (pos2(0.5, 0.5) - part / 2.0, pos2(0.5, 0.5) + part / 2.0);
            let uv = Rect::from_min_max(pos2(to.x, from.y), pos2(from.x, to.y));
            p.add(egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(t.id(), uv));
        }
        _ => {
            text(w().starting_camera, colors().dim);
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
    }
    p.rect_stroke(r, round, Stroke::new(1.0, if b.dragged() { colors().accent } else { colors().line }), StrokeKind::Inside);
    b.drag_started()
}
