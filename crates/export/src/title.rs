//! E20. The title cards: what lies over the picture while the video waits.

use crate::item::COMES;
use crate::note::{Around, Shown, soft, typing};
use std::ops::Range;
use std::sync::Arc;
use swoomo_project::{Clip, Color, Cuts, Motion, Title};
use swoomo_render::{Area, NoteAt, NoteImage};

/// The background of each part that is a card.
pub(crate) struct Titles(Vec<Option<Arc<NoteImage>>>);

/// A background is a picture of this many pixels, made larger. The outermost
/// ones lie beside the video, because they get transparent towards the edge.
const SIDE: u32 = 64;
const INSIDE: f32 = (SIDE - 2) as f32;

/// The same colours as the shader makes for the background of a video.
fn background((first, last): (Color, Color)) -> Arc<NoteImage> {
    let part = |i: u32| (i as f32 - 0.5) / INSIDE;
    let pixel = |x: u32, y: u32| {
        let k = ((part(x) + part(y)) / 2.0).clamp(0.0, 1.0);
        let [r, g, b] = std::array::from_fn(|i| (f32::from(first[i]) * (1.0 - k) + f32::from(last[i]) * k).round() as u8);
        [r, g, b, 255]
    };
    Arc::new(NoteImage { width: SIDE, height: SIDE, rgba: (0..SIDE * SIDE).flat_map(|i| pixel(i % SIDE, i / SIDE)).collect() })
}

/// How long a card takes to come in and to go out again. It does so like its
/// words: softly, or at once. But a video starts and ends with a whole card, and
/// the next card comes over the one before.
fn times(cuts: &Cuts, i: usize, title: &Title) -> (i64, i64) {
    let time = COMES.min(title.length / 3);
    let goes_on = cuts.clips().get(i + 1).is_some_and(|c| !c.is_card());
    let when = |on: bool, how: Motion| if on && how != Motion::None { time } else { 0 };
    (when(i > 0, title.text.comes), when(goes_on, title.text.goes))
}

/// When the words show. They wait until half of the background is there.
fn words(place: Range<i64>, (comes, goes): (i64, i64)) -> Range<i64> {
    place.start + comes / 2..place.end - goes / 2
}

/// From when to when all of a card shows, also its words.
pub fn title_whole(cuts: &Cuts, i: usize) -> Range<i64> {
    let place = cuts.place(i);
    let Some(title) = &cuts.clips()[i].title else { return place };
    let when = words(place, times(cuts, i, title));
    let length = when.end - when.start;
    let time = COMES.min(length / 3);
    let comes = if title.text.comes == Motion::Typed { typing(&title.text, length).max(time) } else { time };
    when.start + comes..when.end - time
}

impl Titles {
    pub fn new(cuts: &Cuts) -> Self {
        Self(cuts.clips().iter().map(|c| c.title.as_ref().map(|t| background(t.background))).collect())
    }

    /// Card `i` at a moment of the video. While it comes in over another card,
    /// that one lies below it.
    pub fn at(&self, cuts: &Cuts, i: usize, t: i64, shown: &Shown, a: &Around) -> Vec<NoteAt> {
        let (Some(Clip { title: Some(title), .. }), Some(Some(image))) = (cuts.clips().get(i), self.0.get(i)) else { return vec![] };
        let (place, times) = (cuts.place(i), times(cuts, i, title));
        let part = |away: i64, time: i64| if away < time { soft(away as f32 / time as f32) } else { 1.0 };
        let alpha = part(t - place.start, times.0).min(part(place.end - t, times.1));
        let mut out = match i.checked_sub(1) {
            Some(before) if alpha < 1.0 && t - place.start < times.0 => self.at(cuts, before, place.start - 1, shown, a),
            _ => vec![],
        };
        if alpha > 0.0 {
            let (w, h) = (a.size.0 as f32, a.size.1 as f32);
            let area = Area::new(-w / INSIDE, -h / INSIDE, w + 2.0 * w / INSIDE, h + 2.0 * h / INSIDE);
            out.push(NoteAt { image: image.clone(), area, alpha, above: true, clip: None });
        }
        let when = words(place, times);
        if when.contains(&t) {
            out.extend(shown.one(&title.text, &when, t, a));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Note;

    const S: i64 = 1_000_000_000;

    fn title(length: i64, how: Motion) -> Title {
        let usual = Title::default();
        Title { length, text: Note { comes: how, goes: how, words: "Part 2".into(), ..usual.text.clone() }, ..usual }
    }

    /// The backgrounds that show, from the lowest to the uppermost, and whether
    /// there are words.
    fn shows(cuts: &Cuts, t: i64) -> (Vec<f32>, bool) {
        let shown = Shown::none();
        let around = Around::flat((1920.0, 1080.0), (1920, 1080));
        let all = cuts.card_at(t).map_or(vec![], |i| Titles::new(cuts).at(cuts, i, t, &shown, &around));
        assert!(all.iter().all(|n| n.above && n.clip.is_none()));
        let (grounds, words): (Vec<_>, Vec<_>) = all.into_iter().partition(|n| n.image.width == SIDE && n.image.height == SIDE);
        (grounds.iter().map(|n| (n.alpha * 100.0).round() / 100.0).collect(), !words.is_empty())
    }

    #[test]
    fn e20_a_card_comes_and_goes_like_its_words() {
        let mut c = Cuts::new(&[], 20 * S);
        c.add_title(10 * S, title(3 * S, Motion::Fade));
        let (half, all) = (COMES / 2, COMES);
        assert_eq!([10 * S - 1, 10 * S, 10 * S + half, 10 * S + all, 11 * S, 13 * S - all, 13 * S - half, 13 * S].map(|t| shows(&c, t)),
            [(vec![], false), (vec![], false), (vec![0.5], false), (vec![1.0], true), (vec![1.0], true), (vec![1.0], true), (vec![0.5], false), (vec![], false)]);
        c.set_title(1, title(3 * S, Motion::None));
        assert_eq!([10 * S, 13 * S - 1].map(|t| shows(&c, t)), [(vec![1.0], true), (vec![1.0], true)], "at once");
        // A short one is never only on its way.
        c.set_title(1, title(S / 2, Motion::Fade));
        assert_eq!(shows(&c, 10 * S + S / 4), (vec![1.0], true));
        for length in [S / 2, S, 3 * S, 30 * S] {
            c.set_title(1, title(length, Motion::Fade));
            let whole = title_whole(&c, 1);
            assert!(whole.start > 10 * S && whole.start < whole.end && whole.end < 10 * S + length, "{length}: {whole:?}");
            assert_eq!([whole.start, whole.end].map(|t| shows(&c, t)), [(vec![1.0], true), (vec![1.0], true)]);
        }
    }

    #[test]
    fn e20_a_whole_card_has_all_its_letters() {
        let (shown, around) = (Shown::none(), Around::flat((1920.0, 1080.0), (1920, 1080)));
        for length in [S / 2, 3 * S] {
            for words in ["Hi", "Привет 你好", &"Quite a lot of words. ".repeat(20)] {
                let mut c = Cuts::new(&[], 20 * S);
                let card = title(length, Motion::Typed);
                c.add_title(10 * S, Title { text: Note { words: words.into(), goes: Motion::None, ..card.text.clone() }, ..card });
                let image = |t| Titles::new(&c).at(&c, 1, t, &shown, &around).pop().unwrap().image;
                let whole = title_whole(&c, 1);
                assert!(whole.start < whole.end && Arc::ptr_eq(&image(whole.start), &image(whole.end)), "{words}: {whole:?}");
                assert!(!Arc::ptr_eq(&image(whole.start), &image(10 * S + COMES / 2 + 1)), "{words}");
            }
        }
    }

    #[test]
    fn e20_a_video_starts_and_ends_with_a_whole_card() {
        let mut c = Cuts::new(&[], 20 * S);
        c.add_title(0, title(3 * S, Motion::Fade));
        c.add_title(99 * S, title(3 * S, Motion::Fade));
        for t in [0, 1, S, 23 * S + COMES, 26 * S - 1] {
            assert_eq!(shows(&c, t).0, [1.0], "{t}");
        }
        assert_eq!([3 * S - COMES / 2, 23 * S + COMES / 2].map(|t| shows(&c, t).0), [[0.5], [0.5]]);
    }

    #[test]
    fn e20_the_next_card_comes_over_the_one_before() {
        let mut c = Cuts::new(&[], 20 * S);
        c.add_title(10 * S, title(2 * S, Motion::Fade));
        c.add_title(12 * S, title(2 * S, Motion::Fade));
        assert_eq!((c.place(1), c.place(2)), (10 * S..12 * S, 12 * S..14 * S));
        assert_eq!([12 * S - 1, 12 * S, 12 * S + COMES / 2, 12 * S + COMES, 14 * S - COMES / 2].map(|t| shows(&c, t).0), [vec![1.0], vec![1.0], vec![1.0, 0.5], vec![1.0], vec![0.5]]);
        // Words that stay until the end are still there below the next card.
        c.set_title(1, title(2 * S, Motion::None));
        assert_eq!(shows(&c, 12 * S), (vec![1.0], true));
    }

    #[test]
    fn e20_the_background_is_the_same_as_that_of_a_video() {
        let (first, last) = ([72, 61, 199], [226, 109, 146]);
        let image = background((first, last));
        let at = |x: u32, y: u32| image.rgba[((y * SIDE + x) * 4) as usize..][..4].to_vec();
        // The middle of the first pixel inside is half a pixel from the corner.
        for (x, y) in [(1, 1), (30, 7), (62, 62), (1, 62)] {
            let k = ((x as f32 - 0.5) / 62.0 + (y as f32 - 0.5) / 62.0) / 2.0;
            let c: Vec<u8> = (0..3).map(|i| (f32::from(first[i]) * (1.0 - k) + f32::from(last[i]) * k).round() as u8).collect();
            assert_eq!(at(x, y), [c[0], c[1], c[2], 255], "{x} {y}");
        }
    }
}
