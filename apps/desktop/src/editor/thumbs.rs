//! L1, L13. Small pictures in the settings that take a moment to read: pictures
//! of the user, and looks. One thread makes them, one after the other.

use crate::shelf::Shelf;
use eframe::egui::{Color32, ColorImage, Context, TextureHandle, TextureOptions};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;
use swoomo_export::{look_behind, picture_behind};
use swoomo_project::{Color, Edit};
use swoomo_render::NoteImage;

/// Their size in pixels, enough for a wide panel on a fine screen. They fill a
/// tile of this shape.
pub const SIZE: (u32, u32) = (224, 140);
pub const SHAPE: f32 = SIZE.0 as f32 / SIZE.1 as f32;

/// What to look at. The same always looks the same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum What {
    /// A picture, and the two colours below its clear parts.
    Picture(PathBuf, (Color, Color)),
    /// A look, as it was written then.
    Look(String, SystemTime),
}

pub struct Thumb {
    /// Only of a look.
    pub edit: Edit,
    pub picture: Option<TextureHandle>,
}

pub enum Found<'a> {
    Waiting,
    /// It is gone, or cannot be read.
    Missing,
    There(&'a Thumb),
}

pub struct Thumbs {
    ask: Sender<What>,
    done: Receiver<(What, Option<Thumb>)>,
    all: HashMap<What, Option<Option<Thumb>>>,
}

pub fn texture(ctx: &Context, image: &NoteImage) -> TextureHandle {
    let pixels = image.rgba.as_chunks::<4>().0.iter().map(|p| Color32::from_rgb(p[0], p[1], p[2])).collect();
    ctx.load_texture("thumb", ColorImage::new([image.width as usize, image.height as usize], pixels), TextureOptions::LINEAR)
}

impl Thumbs {
    pub fn new(shelf: Shelf, ctx: Context) -> Self {
        let (ask, wanted) = channel();
        let (tx, done) = channel();
        std::thread::spawn(move || {
            for what in wanted {
                let thumb = match &what {
                    What::Picture(path, colors) => picture_behind(path, SIZE, *colors).ok().map(|p| Thumb { edit: Edit::default(), picture: Some(texture(&ctx, &p)) }),
                    What::Look(name, _) => shelf.look(name).ok().map(|l| Thumb { picture: look_behind(&l, SIZE).map(|p| texture(&ctx, &p)), edit: l.edit }),
                };
                if tx.send((what, thumb)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Self { ask, done, all: HashMap::new() }
    }

    pub fn get(&mut self, what: &What) -> Found<'_> {
        while let Ok((what, thumb)) = self.done.try_recv() {
            self.all.insert(what, Some(thumb));
        }
        if !self.all.contains_key(what) {
            self.all.insert(what.clone(), None);
            let _ = self.ask.send(what.clone());
        }
        match self.all.get(what) {
            Some(Some(Some(t))) => Found::There(t),
            Some(Some(None)) => Found::Missing,
            _ => Found::Waiting,
        }
    }

    /// Looks again for what was missing.
    pub fn again(&mut self) {
        self.all.retain(|_, t| !matches!(t, Some(None)));
    }
}
