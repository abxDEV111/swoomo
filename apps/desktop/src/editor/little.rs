//! E6. The small pictures in the timeline, and the one under the mouse. A
//! thread of its own reads them, and the window shows what is there already.

use super::background::be_nice;
use crate::engine::lock;
use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;
use swoomo_export::{Glance, Movie, Small};
use swoomo_project::Crop;

/// Rows of a picture in the timeline: enough for a high row or a sharp screen.
const ROWS: u32 = 108;
/// So many are kept. Each one takes about 80 kB on the graphics card.
const MOST: usize = 500;

struct Tile {
    /// None if it cannot be read.
    texture: Option<TextureHandle>,
    /// Without the small copy, it may show an earlier moment.
    right: bool,
    /// The turn in which it was last wanted.
    used: u64,
}

#[derive(Default)]
struct State {
    quit: bool,
    crop: Option<Crop>,
    /// The moments of the recording that the timeline shows now.
    wanted: Vec<i64>,
    turn: u64,
    tiles: BTreeMap<i64, Tile>,
    /// The moment under the mouse, and its number of rows.
    under: Option<(i64, u32)>,
    /// The last one of these, and its moment.
    found: Option<(i64, TextureHandle)>,
}

pub struct Little {
    shared: Arc<(Mutex<State>, Condvar)>,
    /// What the timeline has asked for since the last `finish`.
    asked: RefCell<Vec<i64>>,
    under: RefCell<Option<(i64, u32)>>,
}

impl Little {
    pub fn start(movie: Arc<Movie>, small: Arc<Small>, ctx: egui::Context) -> Self {
        let shared: Arc<(Mutex<State>, Condvar)> = Arc::default();
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("small pictures".into()).spawn(move || {
            be_nice(5);
            work(Glance::new(movie, small.clone()), &small, &s, &ctx);
        });
        Self { shared, asked: RefCell::default(), under: RefCell::default() }
    }

    /// The picture at this moment of the recording, or the nearest one that is
    /// there already and not further away than `near`.
    pub fn tile(&self, t: i64, near: i64) -> Option<TextureHandle> {
        self.asked.borrow_mut().push(t);
        let s = lock(&self.shared.0);
        let shown = |t: &Tile| t.texture.clone();
        if let Some(v) = s.tiles.get(&t) {
            return shown(v);
        }
        s.tiles.range(t - near..=t + near).min_by_key(|v| (v.0 - t).abs()).and_then(|v| shown(v.1))
    }

    /// For the picture under the mouse. Returns the last one that is ready.
    pub fn under(&self, t: i64, rows: u32) -> Option<TextureHandle> {
        *self.under.borrow_mut() = Some((t, rows));
        lock(&self.shared.0).found.as_ref().map(|f| f.1.clone())
    }

    /// Once after everything was asked for.
    pub fn finish(&self, crop: Option<Crop>) {
        let (asked, under) = (self.asked.take(), self.under.take());
        let mut s = lock(&self.shared.0);
        if s.crop != crop {
            s.crop = crop;
            (s.tiles, s.found) = (BTreeMap::new(), None);
        }
        if s.wanted == asked && s.under == under {
            return;
        }
        s.turn += 1;
        let turn = s.turn;
        for t in &asked {
            if let Some(v) = s.tiles.get_mut(t) {
                v.used = turn;
            }
        }
        if under.is_none() {
            // It would show for a moment when the mouse comes back.
            s.found = None;
        }
        (s.wanted, s.under) = (asked, under);
        self.shared.1.notify_one();
    }
}

impl Drop for Little {
    fn drop(&mut self) {
        lock(&self.shared.0).quit = true;
        self.shared.1.notify_one();
    }
}

enum Job {
    Tile(i64),
    Under(i64, u32),
}

impl State {
    /// What to read next. The mouse goes first.
    fn job(&self, small: &Small) -> Option<Job> {
        if let Some((t, rows)) = self.under.filter(|u| self.found.as_ref().is_none_or(|f| f.0 != u.0)) {
            return Some(Job::Under(t, rows));
        }
        let missing = |t: &&i64| self.tiles.get(t).is_none_or(|v| !v.right && small.has(**t));
        self.wanted.iter().find(missing).map(|t| Job::Tile(*t))
    }

    fn add(&mut self, t: i64, texture: Option<TextureHandle>, right: bool) {
        let used = self.turn;
        self.tiles.insert(t, Tile { texture, right, used });
        while self.tiles.len() > MOST {
            let Some(old) = self.tiles.iter().min_by_key(|v| v.1.used).map(|v| *v.0) else { return };
            self.tiles.remove(&old);
        }
    }
}

fn work(mut glance: Glance, small: &Small, shared: &(Mutex<State>, Condvar), ctx: &egui::Context) {
    loop {
        let (job, crop) = {
            let mut s = lock(&shared.0);
            loop {
                if s.quit {
                    return;
                }
                if let Some(j) = s.job(small) {
                    break (j, s.crop);
                }
                // Better ones come as the small copy grows.
                let rest = if s.wanted.iter().any(|t| s.tiles.get(t).is_some_and(|v| !v.right)) { 1 } else { 3600 };
                s = shared.1.wait_timeout(s, Duration::from_secs(rest)).unwrap_or_else(PoisonError::into_inner).0;
            }
        };
        let (t, rows, exact) = match job {
            Job::Tile(t) => (t, ROWS, false),
            Job::Under(t, rows) => (t, rows, true),
        };
        let read = glance.at(t, crop, rows, exact);
        let right = read.as_ref().map_or(true, |l| l.right);
        let texture = read.map_err(|e| eprintln!("a small picture is missing: {e:#}")).ok().map(|l| {
            let pixels = l.image.data.as_chunks::<4>().0.iter().map(|p| egui::Color32::from_rgb(p[2], p[1], p[0])).collect();
            let image = ColorImage::new([l.image.width as usize, l.image.height as usize], pixels);
            ctx.load_texture("small picture", image, TextureOptions::LINEAR)
        });
        let mut s = lock(&shared.0);
        // Another part of the picture is wanted by now.
        if s.crop != crop {
            continue;
        }
        match (job, texture) {
            (Job::Tile(t), texture) => s.add(t, texture, right),
            (Job::Under(t, _), Some(texture)) => s.found = Some((t, texture)),
            (Job::Under(..), None) => s.under = None,
        }
        drop(s);
        ctx.request_repaint();
    }
}
