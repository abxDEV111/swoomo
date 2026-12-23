//! Draws the preview on its own thread, so decoding never holds up the window.
//! It asks `swoomo_export` what to draw, just as the export does.

use crate::engine::lock;
use eframe::egui;
use eframe::wgpu;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use swoomo_export::{Ground, Look, Movie, Shot};
use swoomo_project::{Edit, Project};
use swoomo_render::{Cpu, Format, Gpu};

/// The processor draws smaller pictures, to keep up.
const CPU_WIDTH: u32 = 960;
const GPU_WIDTH: u32 = 2560;
/// Pictures to read before looking whether another moment is wanted.
const STEPS: usize = 6;

#[derive(Clone, PartialEq)]
pub struct Want {
    pub edit: Arc<Edit>,
    pub size: (u32, u32),
    pub t: i64,
}

/// Three, so that one is free while one is on the screen and one waits.
pub type Set = [wgpu::TextureView; 3];

#[derive(Clone)]
pub enum Picture {
    /// Already on the graphics card.
    Card(Arc<Set>, usize),
    Pixels(Arc<egui::ColorImage>),
}

/// A finished picture.
#[derive(Clone)]
pub struct Drawn {
    /// Counts up.
    pub number: u64,
    /// The moment it shows.
    pub t: i64,
    pub picture: Picture,
    /// The camera's small box, in parts of the picture.
    pub small: Option<egui::Rect>,
    /// Z2. For choosing what a zoom shows, while the picture is not zoomed.
    pub ground: Option<Ground>,
    /// Z2. The middle of what shows, and how close the zoom is.
    pub looks_at: ((f32, f32), f32),
}

#[derive(Default)]
struct State {
    want: Option<Want>,
    quit: bool,
    movie: Option<Result<Arc<Movie>, String>>,
    picture: Option<Drawn>,
    /// Which of the three the window shows.
    showing: usize,
    error: Option<String>,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

pub struct Preview {
    shared: Shared,
}

/// The window's graphics device.
pub type Card = (wgpu::Device, wgpu::Queue);

impl Preview {
    pub fn start(project: Project, card: Option<Card>, ctx: egui::Context) -> Self {
        let shared = Shared::default();
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("preview".into()).spawn(move || {
            let movie = Movie::open(&project).map(Arc::new).map_err(|e| format!("{e:#}"));
            lock(&s.0).movie = Some(movie.clone());
            ctx.request_repaint();
            if let Ok(m) = movie
                && let Err(e) = work(&m, &s, card, &ctx)
            {
                lock(&s.0).error = Some(format!("{e:#}"));
                ctx.request_repaint();
            }
        });
        Self { shared }
    }

    /// The opened recording, or why it cannot be opened.
    pub fn movie(&self) -> Option<Result<Arc<Movie>, String>> {
        lock(&self.shared.0).movie.clone()
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.shared.0).error.clone()
    }

    pub fn ask(&self, w: Want) {
        let mut s = lock(&self.shared.0);
        if s.want.as_ref() != Some(&w) {
            s.want = Some(w);
            self.shared.1.notify_one();
        }
    }

    /// The newest picture. It stays untouched until the next call.
    pub fn picture(&self) -> Option<Drawn> {
        let mut s = lock(&self.shared.0);
        let p = s.picture.clone();
        if let Some(Drawn { picture: Picture::Card(_, i), .. }) = &p {
            s.showing = *i;
        }
        p
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        lock(&self.shared.0).quit = true;
        self.shared.1.notify_one();
    }
}

enum Drawer {
    Card(Box<Gpu>, Arc<Set>),
    Cpu(Cpu),
}

/// The size to draw in: even, and not larger than is any use.
fn fitting((w, h): (u32, u32), most: u32) -> (u32, u32) {
    let k = (most as f32 / w.max(1) as f32).min(1.0);
    let even = |v: u32| ((v as f32 * k / 2.0).round() as u32 * 2).max(16);
    (even(w), even(h))
}

fn work(movie: &Movie, shared: &Shared, mut card: Option<Card>, ctx: &egui::Context) -> anyhow::Result<()> {
    let failure: Arc<Mutex<Option<String>>> = Arc::default();
    if let Some((device, _)) = &card {
        // Otherwise any trouble with the card would end the program.
        let f = failure.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            let text = e.to_string();
            // The window waited too long for a very busy card, and tries again
            // with its next picture. That is no reason to stop using the card.
            if text.contains("Surface::configure") {
                return eprintln!("the graphics card is very busy");
            }
            lock(&f).get_or_insert(text);
        }));
    }
    let mut player = movie.player();
    let mut done: Option<Want> = None;
    let mut look: Option<Look> = None;
    let mut drawer: Option<Drawer> = None;
    let mut number = 0;
    // Whether the drawer still needs the current picture.
    let (mut fresh, mut film_fresh) = (true, true);
    // Still on the way to this moment.
    let mut going: Option<Want> = None;
    loop {
        let (want, showing, latest) = {
            let mut s = lock(&shared.0);
            loop {
                if s.quit {
                    return Ok(());
                }
                if let Some(w) = s.want.clone().filter(|w| Some(w) != done.as_ref() || going.is_some()) {
                    let latest = match &s.picture {
                        Some(Drawn { picture: Picture::Card(_, i), .. }) => *i,
                        _ => usize::MAX,
                    };
                    break (w, s.showing, latest);
                }
                s = shared.1.wait(s).unwrap_or_else(PoisonError::into_inner);
            }
        };
        // The look before, until its pointers are compared.
        let mut old = None;
        if look.is_none() || done.as_ref().is_none_or(|d| d.edit != want.edit) {
            let l = Look::new(movie, &want.edit)?;
            old = look.replace(l);
        }
        let look = look.as_ref().expect("made above");
        if lock(&failure).is_some() && card.take().is_some() {
            eprintln!("the graphics card failed, drawing the preview without it: {:?}", lock(&failure));
            drawer = None;
        }
        let size = fitting(want.size, if card.is_some() { GPU_WIDTH } else { CPU_WIDTH });
        let new_size = drawer.is_none() || done.as_ref().is_none_or(|d| d.size != want.size);
        if new_size {
            let cursors = look.cursors(size);
            drawer = Some(match &card {
                Some((device, queue)) => {
                    let g = Gpu::with(device.clone(), queue.clone(), "window".into(), size.0, size.1, Format::Bgrx, cursors)?;
                    let set = [0; 3].map(|_| g.screen().create_view(&Default::default()));
                    Drawer::Card(Box::new(g), Arc::new(set))
                }
                None => Drawer::Cpu(Cpu::new(size.0, size.1, Format::Bgrx, cursors)?),
            });
            (fresh, film_fresh) = (true, true);
        } else if old.is_some_and(|o: Look| !o.same_cursors(look, size)) {
            match drawer.as_mut().expect("made above") {
                Drawer::Card(g, _) => g.set_cursors(look.cursors(size)),
                Drawer::Cpu(c) => c.set_cursors(look.cursors(size)),
            }
        }
        let scene = look.scene(want.t, size);
        let Shot { screen: frame, new, film, there } = player.approach(look, want.t, &scene, STEPS)?;
        fresh |= new;
        film_fresh |= film.is_some_and(|f| f.1);
        let film = film.map(|f| (f.0, film_fresh));
        let first = going.as_ref() != Some(&want);
        going = (!there).then(|| want.clone());
        done = Some(want.clone());
        // After a jump, the nearest picture shows at once, and the right one
        // as soon as it is read.
        if !there && !first {
            continue;
        }
        let picture = match drawer.as_mut().expect("made above") {
            Drawer::Card(g, set) => {
                let latest = if new_size { usize::MAX } else { latest };
                let free = (0..3).find(|i| *i != showing && *i != latest).unwrap_or(0);
                if let Err(e) = g.show(&scene, frame, fresh, film, &set[free]) {
                    lock(&failure).get_or_insert(format!("{e:#}"));
                    (done, going) = (None, None);
                    continue;
                }
                Picture::Card(set.clone(), free)
            }
            Drawer::Cpu(c) => {
                c.draw(&scene, frame, fresh, film)?;
                let mut out = vec![];
                c.take(&mut out)?;
                let pixels = out.as_chunks::<4>().0.iter().map(|p| egui::Color32::from_rgb(p[2], p[1], p[0])).collect();
                Picture::Pixels(Arc::new(egui::ColorImage::new([size.0 as usize, size.1 as usize], pixels)))
            }
        };
        let small = look.small_box(want.t).map(|a| egui::Rect::from_min_size(egui::pos2(a.x, a.y), egui::vec2(a.width, a.height)));
        let ground = look.zooms().is_empty().then(|| look.ground(want.t)).flatten();
        (fresh, film_fresh) = (false, film_fresh && film.is_none());
        number += 1;
        lock(&shared.0).picture = Some(Drawn { number, t: want.t, picture, small, ground, looks_at: look.looks_at(want.t) });
        ctx.request_repaint();
    }
}

/// Shows the pictures in the window.
#[derive(Default)]
pub struct Screen {
    card: Option<(Arc<Set>, [egui::TextureId; 3])>,
    pixels: Option<(u64, egui::TextureHandle)>,
}

impl Screen {
    pub fn texture(&mut self, d: &Drawn, ctx: &egui::Context, frame: &eframe::Frame) -> Option<egui::TextureId> {
        let number = d.number;
        match &d.picture {
            Picture::Card(set, i) => {
                let gpu = frame.wgpu_render_state()?;
                if self.card.as_ref().is_none_or(|(s, _)| !Arc::ptr_eq(s, set)) {
                    let mut r = gpu.renderer.write();
                    if let Some((_, old)) = self.card.take() {
                        old.iter().for_each(|id| r.free_texture(id));
                    }
                    let ids = std::array::from_fn(|i| r.register_native_texture(&gpu.device, &set[i], wgpu::FilterMode::Linear));
                    self.card = Some((set.clone(), ids));
                }
                self.card.as_ref().map(|c| c.1[*i])
            }
            Picture::Pixels(image) => {
                match &mut self.pixels {
                    Some((n, _)) if *n == number => {}
                    Some((n, t)) => {
                        t.set(image.clone(), egui::TextureOptions::LINEAR);
                        *n = number;
                    }
                    None => self.pixels = Some((number, ctx.load_texture("preview", image.clone(), egui::TextureOptions::LINEAR))),
                }
                self.pixels.as_ref().map(|p| p.1.id())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_preview_has_an_even_size() {
        assert_eq!(fitting((1281, 721), 2560), (1282, 722));
        assert_eq!(fitting((1920, 1080), 960), (960, 540));
        assert_eq!(fitting((0, 0), 960), (16, 16));
    }
}
