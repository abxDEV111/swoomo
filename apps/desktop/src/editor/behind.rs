//! L1. What is behind the recording: our wallpapers, two colours, or a picture
//! of one's own. And favourites, which are the same for all videos.

use super::panel::{Ask, Pair, any_colour, backgrounds, ring, tiles};
use super::thumbs::{Found, SHAPE, SIZE, Thumbs, What, texture};
use crate::icons::{Icon, icon};
use crate::shelf::{Favourite, Shelf};
use crate::theme::{PERCENT, Unit, button, colors, cut_off, dim, focus_ring, gradient, heading, labelled, medium, named, segments, slider, small_button};
use crate::words::{editor as w, why};
use eframe::egui::{self, Color32, Context, Rect, Sense, Stroke, StrokeKind, TextureHandle, Ui, Vec2, pos2, vec2};
use std::hash::{BuildHasher, Hasher, RandomState};
use std::path::PathBuf;
use swoomo_export::{PAPERS, paper, paper_colors};
use swoomo_project::{Color, Frame, Wall};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Page {
    Papers,
    Colours,
    Own,
}

impl Page {
    fn of(wall: Option<&Wall>) -> Self {
        match wall {
            Some(Wall::Drawn(_)) => Self::Papers,
            Some(Wall::Own(_)) => Self::Own,
            None => Self::Colours,
        }
    }
}

/// How many small pictures are in a row.
const ROW: usize = 4;

pub struct Behind {
    page: Page,
    /// The background that `page` and `starred` were chosen for.
    seen: Option<(Pair, Option<Wall>)>,
    /// Small ones of all our wallpapers, as soon as they are needed.
    papers: Vec<TextureHandle>,
    favourites: Vec<Favourite>,
    /// The favourite that shows now.
    starred: Option<usize>,
    pub thumbs: Thumbs,
    pub shelf: Shelf,
    /// The folder for pictures of this recording.
    pub pictures: PathBuf,
    shown: u64,
}

/// Whether something shows again that was not there in the last picture. Another
/// window may have changed it meanwhile.
pub fn is_back(ctx: &Context, last: &mut u64) -> bool {
    let now = ctx.cumulative_frame_nr();
    std::mem::replace(last, now) + 1 < now
}

/// One of these by chance.
fn by_chance(count: usize) -> usize {
    (RandomState::new().build_hasher().finish() % count.max(1) as u64) as usize
}

/// One of the two colours, with its name. True if it is another one now.
fn well(ui: &mut Ui, name: &str, color: &mut Color) -> bool {
    let (r, b) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::click());
    ui.painter().rect_filled(r, 9.0, colors().under(&b));
    ui.painter().circle(r.left_center() + vec2(18.0, 0.0), 9.5, Color32::from_rgb(color[0], color[1], color[2]), Stroke::new(1.0, Color32::from_rgba_unmultiplied(127, 130, 150, 100)));
    let g = cut_off(ui, name, medium(12.5), colors().text, r.width() - 46.0);
    ui.painter().galley(r.left_center() + vec2(36.0, -g.size().y / 2.0), g, colors().text);
    named(&b, name, None);
    focus_ring(ui, &b, 9);
    any_colour(&b, color)
}

impl Behind {
    pub fn new(ctx: &Context, shelf: Shelf, pictures: PathBuf) -> Self {
        let thumbs = Thumbs::new(shelf.clone(), ctx.clone());
        Self { page: Page::Colours, seen: None, papers: vec![], favourites: vec![], starred: None, thumbs, shelf, pictures, shown: 0 }
    }

    /// Whether a picture of one's own would go here.
    pub fn wants_picture(&self) -> bool {
        self.page == Page::Own
    }

    fn paper(&mut self, ui: &Ui, name: &str) -> Option<&TextureHandle> {
        if self.papers.is_empty() {
            self.papers = PAPERS.iter().filter_map(|n| paper(n, SIZE)).map(|p| texture(ui.ctx(), &p)).collect();
        }
        self.papers.get(PAPERS.iter().position(|n| *n == name)?)
    }

    /// The background of a video in this place. `own` is the picture, if it is
    /// one of the user's.
    pub fn paint(&mut self, ui: &Ui, r: Rect, corner: u8, colors: Pair, wall: Option<&Wall>, own: Option<TextureHandle>) {
        let picture = if let Some(Wall::Drawn(name)) = wall { self.paper(ui, name).cloned() } else { own };
        let Some(t) = picture else { return gradient(ui.painter(), r, f32::from(corner), colors) };
        // Only the middle of it, if the place has another shape.
        let shape = r.width() / r.height();
        let part = vec2((shape / SHAPE).min(1.0), (SHAPE / shape).min(1.0));
        egui::Image::new((t.id(), r.size())).uv(Rect::from_center_size(pos2(0.5, 0.5), part)).corner_radius(corner).paint_at(ui, r);
    }

    /// The favourite that is this background.
    fn star(&self, now: &(Pair, Option<Wall>)) -> Option<usize> {
        self.favourites.iter().position(|f| match (&f.wall, &now.1) {
            (None, None) => f.colors == now.0,
            (Some(Wall::Drawn(a)), Some(Wall::Drawn(b))) => a == b,
            (Some(Wall::Own(a)), Some(Wall::Own(b))) => self.shelf.is_same(a, &self.pictures.join(b)),
            _ => false,
        })
    }

    pub fn show(&mut self, ui: &mut Ui, f: &mut Frame) -> Option<Ask> {
        let mut ask = None;
        if is_back(ui.ctx(), &mut self.shown) {
            (self.favourites, self.seen) = (self.shelf.favourites(), None);
            self.thumbs.again();
        }
        // After a click here, but also after undo, or with another look.
        let now = (f.background, f.wall.clone());
        if self.seen.as_ref() != Some(&now) {
            (self.page, self.starred) = (Page::of(f.wall.as_ref()), self.star(&now));
            self.seen = Some(now);
        }
        segments(ui, &mut self.page, &[(Page::Papers, w().wallpapers), (Page::Colours, w().colours), (Page::Own, w().own_picture)]);
        match self.page {
            Page::Papers => self.wallpapers(ui, f),
            Page::Colours => {
                let on = f.wall.is_none();
                let mut hit = backgrounds(ui, &mut f.background, on);
                ui.add_space(2.0);
                heading(ui, w().own_colours);
                hit |= well(ui, w().first_colour, &mut f.background.0);
                hit |= well(ui, w().last_colour, &mut f.background.1);
                if hit {
                    f.wall = None;
                }
            }
            Page::Own => {
                self.own(ui, f);
                if button(ui, w().choose_behind).clicked() {
                    ask = Some(Ask::ChooseBehind);
                }
                ui.label(dim(w().behind_hint));
            }
        }
        if f.wall.is_some() && self.page == Page::of(f.wall.as_ref()) {
            slider(ui, w().blur, &mut f.blur, 0.0..=1.0, Unit { zero: Some(w().off), ..PERCENT }, None);
        }
        ui.horizontal(|ui| {
            if labelled(ui, Icon::Dice, w().random).on_hover_text(w().random_hint).clicked() {
                self.random(f);
            }
            let (i, name) = if self.starred.is_some() { (Icon::StarOn, w().favourite_remove) } else { (Icon::Star, w().favourite_add) };
            if small_button(ui, i, name, 32.0, 18.0).clicked()
                && let Err(e) = self.set_star(f)
            {
                ask = Some(Ask::Failed(why(&e)));
            }
        });
        if !self.favourites.is_empty() {
            ui.add_space(2.0);
            heading(ui, w().favourites);
            if let Err(e) = self.favourites(ui, f) {
                ask = Some(Ask::Failed(why(&e)));
            }
        }
        ask
    }

    fn wallpapers(&mut self, ui: &mut Ui, f: &mut Frame) {
        tiles(ui, PAPERS.len(), ROW, height(ui), |ui, i, r, b| {
            let wall = Wall::Drawn(PAPERS[i].into());
            let on = f.wall.as_ref() == Some(&wall);
            self.paint(ui, r, 8, f.background, Some(&wall), None);
            ring(ui, r, &b, &(w().wallpaper_number)(i + 1), on);
            if b.clicked() {
                draw_paper(f, PAPERS[i]);
            }
        });
    }

    /// The picture that shows, or that nothing shows yet.
    fn own(&mut self, ui: &mut Ui, f: &Frame) {
        let Some(Wall::Own(file)) = &f.wall else { return };
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ui.available_width() / SHAPE), Sense::hover());
        let (mut own, mut missing) = (None, false);
        match self.thumbs.get(&What::Picture(self.pictures.join(file), f.background)) {
            Found::There(t) => own = t.picture.clone(),
            Found::Missing => missing = true,
            Found::Waiting => {}
        }
        self.paint(ui, r, 10, f.background, f.wall.as_ref(), own);
        if missing {
            icon(ui.painter(), Icon::Picture, r.center(), 28.0, Color32::WHITE);
            ui.add(egui::Label::new(egui::RichText::new(w().picture_missing).size(12.0).color(colors().yellow)).wrap());
        }
    }

    /// One of our wallpapers, but not the one that shows.
    fn random(&mut self, f: &mut Frame) {
        let now = f.wall.as_ref().and_then(|w| if let Wall::Drawn(n) = w { PAPERS.iter().position(|p| p == n) } else { None });
        // One less, because the one that shows does not count.
        let i = by_chance(PAPERS.len() - usize::from(now.is_some()));
        draw_paper(f, PAPERS[i + usize::from(now.is_some_and(|n| i >= n))]);
    }

    fn set_star(&mut self, f: &Frame) -> anyhow::Result<()> {
        // Another window may have changed them.
        let (old, mut all) = (self.starred.map(|i| self.favourites[i].clone()), self.shelf.favourites());
        match old {
            Some(old) => all.retain(|f| *f != old),
            None => all.push(self.shelf.favourite(f.background, f.wall.as_ref(), &self.pictures)?),
        }
        self.shelf.set_favourites(&all)?;
        self.favourites = all;
        self.starred = self.star(&(f.background, f.wall.clone()));
        Ok(())
    }

    fn favourites(&mut self, ui: &mut Ui, f: &mut Frame) -> anyhow::Result<()> {
        let (all, mut hit) = (self.favourites.clone(), None);
        tiles(ui, all.len(), ROW, height(ui), |ui, i, r, b| {
            let one = &all[i];
            let mut own = None;
            if let Some(Wall::Own(file)) = &one.wall
                && let Found::There(t) = self.thumbs.get(&What::Picture(self.shelf.pictures().join(file), one.colors))
            {
                own = t.picture.clone();
            }
            self.paint(ui, r, 8, one.colors, one.wall.as_ref(), own);
            ring(ui, r, &b, &(w().favourite_number)(i + 1), self.starred == Some(i));
            if b.clicked() {
                hit = Some(i);
            }
        });
        if let Some(i) = hit {
            (f.wall, f.background) = (self.shelf.taken(&all[i], &self.pictures)?, all[i].colors);
        }
        Ok(())
    }
}

/// Of a small picture in a row of them.
fn height(ui: &Ui) -> f32 {
    (ui.available_width() - 7.0 * (ROW - 1) as f32) / ROW as f32 / SHAPE
}

/// One of our wallpapers, and colours like it for what cannot show it.
fn draw_paper(f: &mut Frame, name: &str) {
    f.background = paper_colors(name).unwrap_or(f.background);
    f.wall = Some(Wall::Drawn(name.into()));
}

/// A small video with this background, as wide or as high as fits.
pub fn small_video(behind: &mut Behind, ui: &Ui, place: Rect, frame: Option<&Frame>, shape: f32, own: Option<TextureHandle>) {
    let most = place.size();
    let size = if shape > most.x / most.y { vec2(most.x, most.x / shape) } else { vec2(most.y * shape, most.y) };
    let r = Rect::from_center_size(place.center(), size.max(Vec2::splat(6.0)));
    let edge = Stroke::new(1.0, Color32::from_rgba_unmultiplied(127, 130, 150, 64));
    let paper = Color32::from_gray(240);
    match frame {
        Some(f) => {
            behind.paint(ui, r, 5, f.background, f.wall.as_ref(), own);
            // Where the recording would be. The margin is wider than in the video,
            // or one could not see the background.
            let least = r.size().min_elem();
            let by = least / 1080.0;
            let inside = r.shrink((f.padding * by * 3.0).min(least * 0.3));
            ui.painter().rect_filled(inside, (f.corners * by * 3.0).min(4.0), paper);
        }
        None => drop(ui.painter().rect_filled(r, 5.0, paper)),
    }
    ui.painter().rect_stroke(r, 5.0, edge, StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l1_by_chance_another_one_every_time() {
        let mut b = Behind::new(&Context::default(), Shelf::nowhere(), PathBuf::new());
        let mut f = Frame { wall: Some(Wall::Own("1.png".into())), ..Frame::default() };
        let mut all = std::collections::HashSet::new();
        for _ in 0..400 {
            let before = f.wall.clone();
            b.random(&mut f);
            assert!(f.wall.is_some() && f.wall != before, "{:?}", f.wall);
            let Some(Wall::Drawn(name)) = &f.wall else { panic!("{:?}", f.wall) };
            assert_eq!(Some(f.background), paper_colors(name));
            all.insert(name.clone());
        }
        assert_eq!(all.len(), PAPERS.len());
    }
}
