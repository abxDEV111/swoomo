//! Z2, Z3, Z4. Zooms in the editor: changing the list, the settings of one, and
//! choosing in the picture what it shows.

use crate::theme::{TIMES, advice, colors, dim, named, pulled, segments, slider, switch};
use crate::words::editor as w;
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::ops::Range;
use swoomo_export::{Ground, in_video};
use swoomo_motion::LEAD;
use swoomo_project::{Cuts, ZoomPart};

/// Less room than this is not worth a new zoom.
const ROOM: i64 = 300_000_000;

/// All zooms, and those that are left after the cuts.
#[derive(Clone)]
pub struct Zooms {
    pub all: Vec<ZoomPart>,
    /// Their number in `all`, and from when to when they show in the video.
    pub shown: Vec<(usize, Range<i64>)>,
    /// Z1. The automatic ones are switched on.
    pub auto: bool,
    /// L3. For `ZoomPart::enlarges`.
    pub closer: f32,
}

impl Default for Zooms {
    fn default() -> Self {
        Self { all: vec![], shown: vec![], auto: false, closer: 1.0 }
    }
}

/// Moves both ends to moments of the video.
fn set(z: &mut ZoomPart, to: &Range<i64>, cuts: &Cuts) {
    (z.start, z.end, z.exact) = (cuts.recording_start(to.start), cuts.recording_end(to.end), true);
}

impl Zooms {
    pub fn new(all: Vec<ZoomPart>, auto: bool, cuts: &Cuts) -> Self {
        let on: Vec<usize> = (0..all.len()).filter(|i| auto || !all[*i].auto).collect();
        let zooms: Vec<ZoomPart> = on.iter().map(|i| all[*i]).collect();
        let shown = in_video(&zooms, cuts).into_iter().map(|(n, r)| (on[n], r)).collect();
        Self { all, shown, auto, closer: 1.0 }
    }

    /// How many times larger this one makes the picture in this video.
    pub fn times(&self, z: &ZoomPart) -> f32 {
        ZoomPart::enlarges(z.level, self.closer)
    }

    /// Where number `i` shows.
    pub fn place(&self, i: usize) -> Option<&Range<i64>> {
        self.shown.iter().find(|s| s.0 == i).map(|s| &s.1)
    }

    /// The zoom that shows at a moment of the video.
    pub fn at(&self, t: i64) -> Option<usize> {
        self.shown.iter().find(|s| s.1.contains(&t)).map(|s| s.0)
    }

    /// From the zoom before to the one after the `n`th that shows, in running time.
    pub fn room(&self, n: usize, cuts: &Cuts) -> Range<i64> {
        let before = n.checked_sub(1).map_or(0, |n| self.shown[n].1.end);
        cuts.run(before)..cuts.run(self.shown.get(n + 1).map_or(cuts.length(), |s| s.1.start))
    }

    /// Where a new zoom would go: `lead` before a moment of the video, or as
    /// near as others allow. None without room. In a title card, that is after
    /// it.
    pub fn free(&self, t: i64, lead: i64, cuts: &Cuts) -> Option<Range<i64>> {
        let lead = if cuts.card_at(t).is_some() { 0 } else { lead };
        let t = cuts.run(t);
        let n = self.shown.partition_point(|s| cuts.run(s.1.start) <= t);
        let from = n.checked_sub(1).map_or(0, |n| cuts.run(self.shown[n].1.end));
        let to = cuts.run(self.shown.get(n).map_or(cuts.length(), |s| s.1.start));
        if t < from || to - from < ROOM {
            return None;
        }
        let long = ZoomPart::LENGTH.min(to - from);
        let start = (t - lead).clamp(from, to - long);
        Some(cuts.place_of(&(start..start + long)))
    }

    /// The `n`th that shows now shows from when to when. Returns the new list
    /// and its number there.
    pub fn moved(&self, n: usize, to: &Range<i64>, cuts: &Cuts) -> (Vec<ZoomPart>, usize) {
        let mut all = self.all.clone();
        self.hold(&mut all, n, cuts);
        let own = &mut all[self.shown[n].0];
        set(own, to, cuts);
        own.auto = false;
        self.sorted(all, self.shown[n].0)
    }

    pub fn with_new(&self, place: &Range<i64>, cuts: &Cuts) -> (Vec<ZoomPart>, usize) {
        let mut all = self.all.clone();
        let mut new = ZoomPart::default();
        set(&mut new, place, cuts);
        all.push(new);
        let last = all.len() - 1;
        self.sorted(all, last)
    }

    pub fn without(&self, gone: &[usize], cuts: &Cuts) -> Vec<ZoomPart> {
        let mut all = self.all.clone();
        for (n, _) in self.shown.iter().enumerate().filter(|s| gone.contains(&s.1.0)) {
            self.hold(&mut all, n, cuts);
        }
        let stays = |(i, z)| (!gone.contains(&i)).then_some(z);
        all.into_iter().enumerate().filter_map(stays).collect()
    }

    /// Where an automatic zoom ends can depend on the one right beside it. That
    /// one is about to change, and nothing else should.
    fn hold(&self, all: &mut [ZoomPart], n: usize, cuts: &Cuts) {
        let own = cuts.run_of(&self.shown[n].1);
        for (i, place) in &self.shown {
            let run = cuts.run_of(place);
            if (!all[*i].exact || all[*i].auto) && (run.end == own.start || run.start == own.end) {
                set(&mut all[*i], place, cuts);
            }
        }
    }

    /// In order, and without zooms in cut-out parts that number `i` now covers.
    /// They would be in its way if someone brought those parts back. Automatic
    /// ones never are, because they give way by themselves.
    fn sorted(&self, all: Vec<ZoomPart>, i: usize) -> (Vec<ZoomPart>, usize) {
        let own = all[i].start..all[i].end;
        let stays = |k: usize, z: &ZoomPart| k == i || k >= self.all.len() || z.auto || self.place(k).is_some() || !own.contains(&(z.start + (z.end - z.start) / 2));
        let mut all: Vec<(usize, ZoomPart)> = all.into_iter().enumerate().filter(|(k, z)| stays(*k, z)).collect();
        all.sort_by_key(|z| z.1.start);
        let now = all.iter().position(|z| z.0 == i).unwrap_or(0);
        (all.into_iter().map(|z| z.1).collect(), now)
    }
}

/// The moment of the video at which the camera has arrived.
pub fn arrives(place: &Range<i64>, cuts: &Cuts) -> i64 {
    let run = cuts.run_of(place);
    cuts.wait(run.start + LEAD.min((run.end - run.start) / 2))
}

/// The settings of one zoom. `closer` is that of `Zooms`. Without a pointer to
/// follow, it always stays at a spot.
pub fn settings(ui: &mut Ui, z: &mut ZoomPart, closer: f32, pointer: bool) {
    let before = *z;
    let [least, now, most] = [*ZoomPart::LEVELS.start(), z.level, *ZoomPart::LEVELS.end()].map(|l| ZoomPart::enlarges(l, closer));
    let mut times = now;
    slider(ui, w().size, &mut times, least..=most, TIMES, None);
    if times != now {
        z.level = ZoomPart::level_for(times, closer).clamp(*ZoomPart::LEVELS.start(), *ZoomPart::LEVELS.end());
    }
    if pointer {
        segments(ui, &mut z.stay, &[(false, w().follow_mouse), (true, w().stay)]);
    }
    if z.stay {
        ui.label(dim(w().stay_hint));
    }
    switch(ui, &mut z.at_once, w().at_once);
    // From here on it is someone's own.
    z.auto &= *z == before;
}

/// The corners of the frame, seen from its middle.
const SIDES: [(i8, i8); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

/// Z2. A frame around what the zoom shows. It can be moved, and its corners
/// change the size. `picture` is the canvas behind it, at `place`.
pub fn over(ui: &mut Ui, place: Rect, picture: &Response, ground: &Ground, z: &mut ZoomPart) {
    let frame = |z: &ZoomPart| {
        let a = ground.window(z.level, (z.x, z.y));
        Rect::from_min_size(place.min + vec2(a.x, a.y) * place.size(), vec2(a.width, a.height) * place.size())
    };
    let look_at = |z: &mut ZoomPart, middle: Pos2| {
        let m = (middle - place.min) / place.size();
        (z.x, z.y) = ground.spot(m.x, m.y);
    };
    let at = frame(z);
    if let Some(m) = picture.interact_pointer_pos().filter(|_| picture.clicked()) {
        look_at(z, m);
    }
    let id = ui.scope_id().with("zoom frame");
    let body = ui.interact(at, id, Sense::drag()).on_hover_cursor(CursorIcon::Grab);
    named(&body, w().zoom_frame, None);
    if let Some(middle) = pulled(&body, at.center()) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        // At an edge it stops, and comes back as soon as the mouse does.
        look_at(z, middle);
    }
    for s in SIDES {
        let side = vec2(s.0.into(), s.1.into());
        let corner = at.center() + at.size() / 2.0 * side;
        let look = if s.0 == s.1 { CursorIcon::ResizeNwSe } else { CursorIcon::ResizeNeSw };
        let r = ui.interact(Rect::from_center_size(corner, vec2(20.0, 20.0)), id.with(s), Sense::drag()).on_hover_cursor(look);
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, w().zoom_corner));
        if let Some(m) = pulled(&r, corner) {
            // The corner on the other side stays where it is.
            let still = at.center() - at.size() / 2.0 * side;
            let pull = (m - still) * side;
            let width = (at.width() * (pull.x / at.width() + pull.y / at.height()) / 2.0).max(1.0);
            z.level = ground.level(width / place.width()).clamp(*ZoomPart::LEVELS.start(), *ZoomPart::LEVELS.end());
            look_at(z, still + frame(z).size() / 2.0 * side);
        }
    }
    let at = frame(z);
    let p = ui.painter().with_clip_rect(place);
    let shade = Color32::from_black_alpha(130);
    for r in [
        Rect::from_min_max(place.min, pos2(place.right(), at.top())),
        Rect::from_min_max(pos2(place.left(), at.bottom()), place.max),
        Rect::from_min_max(pos2(place.left(), at.top()), at.left_bottom()),
        Rect::from_min_max(at.right_top(), pos2(place.right(), at.bottom())),
    ] {
        p.rect_filled(r, 0.0, shade);
    }
    p.rect_stroke(at, 0.0, Stroke::new(2.0, colors().accent), StrokeKind::Middle);
    super::crop::squares(&p, at);
    advice(&p, place, w().zoom_fills);
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::{Clip, Title};

    const S: i64 = 1_000_000_000;

    fn auto(start: i64, end: i64) -> ZoomPart {
        ZoomPart { start: start * S / 10, end: end * S / 10, exact: false, auto: true, ..ZoomPart::default() }
    }

    #[test]
    fn z3_a_zoom_ends_up_exactly_where_it_was_pulled() {
        let clip = |start: i64, end: i64, speed| Clip::new(start * S, end * S, speed);
        let mut seed = 21u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        for (clips, cards) in [(vec![], false), (vec![clip(0, 12, 1.0), clip(15, 30, 2.0), clip(30, 60, 1.0)], false), (vec![clip(3, 20, 0.5), clip(26, 58, 4.0)], false), (vec![], true), (vec![clip(0, 12, 1.0), clip(15, 30, 2.0), clip(30, 60, 1.0)], true)] {
            let mut cuts = Cuts::new(&clips, 60 * S);
            // E20. One in the middle of a zoom, one where two touch, and one first.
            for t in [105 * S / 10, 6 * S, 25 * S / 10, 0].into_iter().filter(|_| cards) {
                cuts.add_title(cuts.nearest(t), Title::default());
            }
            let cuts = cuts;
            // Two that touch, some alone, and two in what was cut out.
            let on = |all, cuts: &Cuts| Zooms::new(all, true, cuts);
            let first = on(vec![auto(20, 60), auto(60, 90), auto(105, 130), auto(135, 147), auto(210, 240), auto(400, 440), auto(500, 530)], &cuts);
            assert!(first.all.iter().all(|z| z.auto));
            for _ in 0..300 {
                let n = random(first.shown.len() as i64) as usize;
                let room = first.room(n, &cuts);
                let a = room.start + random((room.end - room.start - ZoomPart::LEAST).max(1));
                let to = cuts.place_of(&(a..(a + ZoomPart::LEAST + random(4 * S)).min(room.end)));
                let (all, i) = first.moved(n, &to, &cuts);
                assert!(all.is_sorted_by_key(|z| z.start) && all[i].exact);
                assert_eq!(all.iter().filter(|z| !z.auto).count(), 1, "only this one is no longer automatic");
                let now = on(all, &cuts);
                // It did, and nothing else has moved.
                assert_eq!(now.shown.len(), first.shown.len());
                for (k, (was, is)) in first.shown.iter().zip(&now.shown).enumerate() {
                    let want = if k == n { &to } else { &was.1 };
                    assert!((want.start - is.1.start).abs() < 20 && (want.end - is.1.end).abs() < 20, "{k} {n}: {want:?} {:?}", is.1);
                }
                assert_eq!(now.shown[n].0, i);
                let left = on(first.without(&[first.shown[n].0], &cuts), &cuts);
                let others: Vec<_> = first.shown.iter().enumerate().filter(|s| s.0 != n).map(|s| &s.1.1).collect();
                assert!(left.shown.len() == others.len() && left.shown.iter().zip(others).all(|(a, b)| (a.1.start - b.start).abs() < 20 && (a.1.end - b.end).abs() < 20));
            }
        }
    }

    #[test]
    fn z3_a_new_zoom_uses_the_room_there_is() {
        let cuts = Cuts::new(&[], 10 * S);
        let z = Zooms::new([(20, 40), (42, 50), (60, 80)].map(|z| ZoomPart { exact: true, ..auto(z.0, z.1) }).to_vec(), true, &cuts);
        assert_eq!(z.free(0, 0, &cuts), Some(0..2 * S));
        assert_eq!(z.free(S, 0, &cuts), Some(0..2 * S), "it moves to the left when it is in the way");
        assert_eq!(z.free(3 * S, 0, &cuts), None, "one is there already");
        assert_eq!(z.free(41 * S / 10, 0, &cuts), None, "too narrow");
        assert_eq!(z.free(55 * S / 10, 0, &cuts), Some(5 * S..6 * S));
        assert_eq!(z.free(99 * S / 10, LEAD, &cuts), Some(8 * S..10 * S));
        let (all, i) = z.with_new(&(5 * S..6 * S), &cuts);
        assert_eq!((i, all.len(), all[2].start, all[2].end), (2, 4, 5 * S, 6 * S));
        assert_eq!((z.at(3 * S), z.at(41 * S / 10), z.at(5 * S)), (Some(0), None, None));
    }

    #[test]
    fn z3_a_cut_out_zoom_does_not_lie_under_another_one() {
        let clip = |start: i64, end: i64| Clip::new(start * S, end * S, 1.0);
        let cuts = Cuts::new(&[clip(0, 4), clip(8, 12)], 12 * S);
        let mine = |start: i64, end: i64| ZoomPart { auto: false, ..auto(start, end) };
        let z = Zooms::new(vec![mine(5, 20), mine(50, 70)], true, &cuts);
        assert_eq!(z.shown.len(), 1);
        // Pulled over the join, it covers the cut-out part and the zoom there.
        let (all, _) = z.moved(0, &(3 * S..5 * S), &cuts);
        assert_eq!(all.iter().map(|z| (z.start / S, z.end / S)).collect::<Vec<_>>(), [(3, 9)]);
        // Beside the join, it does not.
        assert_eq!(z.moved(0, &(S..4 * S), &cuts).0.len(), 2);
    }

    #[test]
    fn e20_a_new_zoom_passes_over_a_title_card() {
        let mut cuts = Cuts::new(&[], 20 * S);
        cuts.add_title(10 * S, Title::default());
        let z = Zooms::new(vec![], true, &cuts);
        assert_eq!(z.free(9 * S, 0, &cuts), Some(9 * S..14 * S), "one second before it and one after it");
        assert_eq!(arrives(&(9 * S + S / 2..15 * S), &cuts), 13 * S + LEAD - S / 2, "the camera waits under it");
        for t in [10 * S, 12 * S, 13 * S - 1] {
            assert_eq!(z.free(t, LEAD, &cuts), Some(13 * S..15 * S), "after the card, not before it");
        }
        let (all, i) = z.with_new(&(13 * S..15 * S), &cuts);
        assert_eq!((all[i].start, all[i].end), (10 * S, 12 * S));
        // Nothing comes after the last one.
        cuts.add_title(cuts.length(), Title::default());
        assert_eq!(z.free(cuts.length() - S, LEAD, &cuts), Some(21 * S..23 * S));
    }

    #[test]
    fn z1_hidden_zooms_come_back_as_they_were() {
        let cuts = Cuts::new(&[], 60 * S);
        let first = Zooms::new(vec![auto(20, 60), auto(60, 90), auto(300, 340)], true, &cuts);
        // Hidden, they are in nobody's way, and none is lost under a new one.
        let off = Zooms::new(first.all.clone(), false, &cuts);
        assert!(off.shown.is_empty() && off.free(3 * S, 0, &cuts) == Some(3 * S..5 * S));
        let (all, i) = off.with_new(&(29 * S..35 * S), &cuts);
        assert_eq!((all.len(), all[i].auto, &all[..2]), (4, false, &first.all[..2]));
        // Back again, the new one covers one of them. The others are the same.
        let on = Zooms::new(all.clone(), true, &cuts);
        assert_eq!(on.shown, [first.shown[0].clone(), first.shown[1].clone(), (i, 29 * S..35 * S)]);
        assert_eq!(Zooms::new(on.without(&[i], &cuts), true, &cuts).shown, first.shown);
        // Two that touch go together, and what was beside them stays.
        let two = Zooms::new(first.without(&[0, 1], &cuts), true, &cuts);
        assert_eq!(two.shown, [(0, first.shown[2].1.clone())]);
    }
}
