//! E17. What is chosen on the timeline, and what happens to all of it at once.

use super::timeline::Lane;
use super::zoom::Zooms;
use crate::words::editor as w;
use swoomo_project::{Clip, Cuts, Edit, View};

/// One thing on the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Thing {
    /// A segment or, E20, a title card.
    Clip(usize),
    Marker(usize),
    /// L5. A part of the camera's strip.
    Part(usize),
    /// Z3. Its number among all zooms.
    Zoom(usize),
    /// E9, E10. A highlight or a mask.
    Item(usize),
    /// E18, E19. A text or a shape.
    Note(usize),
    /// C10. A pressed shortcut: its number among all presses.
    Key(usize),
    /// A8. A voice that was recorded afterwards.
    Take(usize),
}

/// One of the kinds above, such as `Thing::Clip`.
type Kind = fn(usize) -> Thing;
/// Says how many there are, such as "2 zooms".
type Say = fn(usize) -> String;

impl Thing {
    fn number(self) -> usize {
        match self {
            Self::Clip(i) | Self::Marker(i) | Self::Part(i) | Self::Zoom(i) | Self::Item(i) | Self::Note(i) | Self::Key(i) | Self::Take(i) => i,
        }
    }

    /// The row it is in. Markers stand above all rows.
    pub fn lane(self) -> Option<Lane> {
        match self {
            Self::Clip(_) => Some(Lane::Video),
            Self::Marker(_) => None,
            Self::Part(_) => Some(Lane::Camera),
            Self::Zoom(_) => Some(Lane::Zoom),
            Self::Item(_) => Some(Lane::Items),
            Self::Note(_) => Some(Lane::Notes),
            Self::Key(_) => Some(Lane::Keys),
            Self::Take(_) => Some(Lane::Microphone),
        }
    }
}

/// All that is chosen. The one that was clicked last comes last.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chosen(Vec<Thing>);

impl Chosen {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn has(&self, t: Thing) -> bool {
        self.0.contains(&t)
    }

    /// If it is a single one.
    pub fn only(&self) -> Option<Thing> {
        if let [t] = self.0[..] { Some(t) } else { None }
    }

    pub fn last(&self) -> Option<Thing> {
        self.0.last().copied()
    }

    pub fn all(&self) -> impl Iterator<Item = Thing> {
        self.0.iter().copied()
    }

    /// The numbers of all of this kind. The highest comes first, so taking one
    /// away leaves the next ones where they are.
    pub fn numbers(&self, kind: Kind) -> Vec<usize> {
        let mut all: Vec<usize> = self.0.iter().filter(|t| kind(t.number()) == **t).map(|t| t.number()).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn set(&mut self, t: Thing) {
        self.0 = vec![t];
    }

    pub fn retain(&mut self, stays: impl Fn(Thing) -> bool) {
        self.0.retain(|t| stays(*t));
    }

    /// When things have got other numbers.
    pub fn renumber(&mut self, now: impl Fn(Thing) -> Thing) {
        self.0.iter_mut().for_each(|t| *t = now(*t));
    }

    /// All of these too.
    pub fn add(&mut self, all: impl IntoIterator<Item = Thing>) {
        for t in all {
            if !self.has(t) {
                self.0.push(t);
            }
        }
    }

    /// Adds one, or takes it away.
    pub fn toggle(&mut self, t: Thing) {
        if self.has(t) { self.retain(|o| o != t) } else { self.0.push(t) }
    }

    /// From the one that was clicked last to this one. `row` has all that show
    /// beside it, in order. Another one of these starts at the same place.
    pub fn reach(&mut self, t: Thing, row: &[Thing]) {
        let place = |t: Thing| row.iter().position(|r| *r == t);
        let Some((from, a)) = self.last().and_then(|l| Some((l, place(l)?))) else { return self.add([t]) };
        let Some(b) = place(t) else { return };
        self.0 = row[a.min(b)..=a.max(b)].iter().copied().filter(|r| *r != from).chain([from]).collect();
    }

    /// Whether there is something that `delete` would change.
    pub fn can_go(&self, edit: &Edit, cuts: &Cuts) -> bool {
        self.0.iter().any(|t| match *t {
            Thing::Clip(i) => cuts.clips().get(i).is_some_and(|c| c.is_card() || cuts.segments() > 1),
            Thing::Part(i) => edit.camera.parts.get(i).is_some_and(|p| p.view != View::Screen),
            Thing::Marker(_) | Thing::Zoom(_) | Thing::Item(_) | Thing::Note(_) | Thing::Key(_) | Thing::Take(_) => true,
        })
    }

    /// Deletes everything that is chosen. A camera part stays, but without the
    /// camera. Shortcuts stay too, and the editor hides them. False if no segment
    /// would be left: then nothing happens.
    pub fn delete(&self, edit: &mut Edit, cuts: &mut Cuts, zooms: &Zooms) -> bool {
        let (clips, mut left) = (self.numbers(Thing::Clip), cuts.clone());
        if !clips.is_empty() && !left.remove_all(&clips) {
            return false;
        }
        // The zooms count in the video as it is now.
        let gone = self.numbers(Thing::Zoom);
        if !gone.is_empty() {
            edit.zooms = Some(zooms.without(&gone, cuts));
        }
        for i in self.numbers(Thing::Marker) {
            if i < edit.markers.len() {
                edit.markers.remove(i);
            }
        }
        for i in self.numbers(Thing::Item) {
            if i < edit.items.len() {
                edit.items.remove(i);
            }
        }
        for i in self.numbers(Thing::Note) {
            if i < edit.notes.len() {
                edit.notes.remove(i);
            }
        }
        for i in self.numbers(Thing::Take) {
            if i < edit.takes.len() {
                edit.takes.remove(i);
            }
        }
        for i in self.numbers(Thing::Part) {
            if let Some(p) = edit.camera.parts.get_mut(i) {
                p.view = View::Screen;
            }
        }
        *cuts = left;
        edit.clips = cuts.to_clips();
        true
    }

    /// "2 segments and 1 marker".
    pub fn say(&self, cuts: &Cuts) -> String {
        let clips = self.numbers(Thing::Clip);
        let cards = clips.iter().filter(|i| cuts.clips().get(**i).is_some_and(Clip::is_card)).count();
        let count = |kind: Kind| self.numbers(kind).len();
        let all: [(usize, Say); 9] = [(clips.len() - cards, w().segments), (cards, w().titles), (count(Thing::Zoom), w().zooms), (count(Thing::Note), w().notes), (count(Thing::Item), w().items), (count(Thing::Key), w().shortcuts), (count(Thing::Take), w().new_voices), (count(Thing::Marker), w().markers), (count(Thing::Part), w().camera_parts)];
        let all: Vec<String> = all.into_iter().filter(|(n, _)| *n > 0).map(|(n, say)| say(n)).collect();
        crate::words::numbers().list(&all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::{CameraPart, Marker, Title, ZoomPart};

    const S: i64 = 1_000_000_000;

    #[test]
    fn e17_clicks_with_ctrl_and_shift_choose_several() {
        let row: Vec<Thing> = (0..6).map(Thing::Clip).collect();
        let mut cuts = Cuts::new(&[], 50 * S);
        assert!([10, 20, 30, 40].iter().all(|t| cuts.cut_there(t * S)));
        cuts.add_title(50 * S, Title::default());
        let numbers = |c: &Chosen| c.numbers(Thing::Clip);
        let mut c = Chosen::default();
        c.reach(Thing::Clip(2), &row);
        assert_eq!((numbers(&c), c.only()), (vec![2], Some(Thing::Clip(2))), "nothing was chosen before");
        c.reach(Thing::Clip(4), &row);
        assert_eq!((numbers(&c), c.only()), (vec![4, 3, 2], None));
        // The other way, from the same one.
        c.reach(Thing::Clip(0), &row);
        assert_eq!((numbers(&c), c.last()), (vec![2, 1, 0], Some(Thing::Clip(2))));
        c.toggle(Thing::Clip(5));
        c.toggle(Thing::Clip(1));
        assert_eq!(numbers(&c), [5, 2, 0]);
        // Another row joins in.
        c.reach(Thing::Marker(1), &[Thing::Marker(0), Thing::Marker(1)]);
        assert_eq!((numbers(&c), c.numbers(Thing::Marker), c.numbers(Thing::Zoom)), (vec![5, 2, 0], vec![1], vec![]));
        assert_eq!(c.say(&cuts), "2 segments, 1 title card and 1 marker");
        c.add([Thing::Marker(1), Thing::Zoom(7), Thing::Part(0)]);
        assert_eq!((c.say(&cuts), c.len()), ("2 segments, 1 title card, 1 zoom, 1 marker and 1 camera part".into(), 6));
        c.set(Thing::Zoom(3));
        assert_eq!(c.say(&cuts), "1 zoom");
    }

    #[test]
    fn e17_everything_chosen_goes_at_once_and_the_rest_stays_at_its_moment() {
        let zoom = |a: i64, b: i64| ZoomPart { start: a * S, end: b * S, ..ZoomPart::default() };
        let mut edit = Edit { zooms: Some(vec![zoom(1, 3), zoom(11, 13), zoom(21, 23), zoom(41, 43)]), markers: [2, 12, 22, 42].map(|t| Marker { t: t * S, name: t.to_string() }).to_vec(), ..Edit::default() };
        edit.camera.parts = [0, 15, 30].map(|t| CameraPart::new(t * S, View::Small)).to_vec();
        let mut cuts = Cuts::new(&[], 50 * S);
        assert!([10, 20, 30, 40].iter().all(|t| cuts.cut_there(t * S)));
        let zooms = Zooms::new(edit.zooms.clone().unwrap(), true, &cuts);
        let mut c = Chosen::default();
        c.add([Thing::Clip(1), Thing::Zoom(0), Thing::Marker(3), Thing::Clip(3), Thing::Marker(0), Thing::Part(1)]);
        assert!(c.can_go(&edit, &cuts) && c.delete(&mut edit, &mut cuts, &zooms));
        let clip = |a: i64, b: i64| Clip::new(a * S, b * S, 1.0);
        assert_eq!(edit.clips, [clip(0, 10), clip(20, 30), clip(40, 50)]);
        assert_eq!(edit.markers.iter().map(|m| m.t / S).collect::<Vec<_>>(), [12, 22]);
        assert_eq!(edit.zooms.as_ref().unwrap()[..], [zoom(11, 13), zoom(21, 23), zoom(41, 43)], "also the one that was cut out");
        assert_eq!(edit.camera.parts.iter().map(|p| p.view).collect::<Vec<_>>(), [View::Small, View::Screen, View::Small]);
        // The others show at the same moments of the recording as before.
        let now = Zooms::new(edit.zooms.clone().unwrap(), true, &cuts);
        assert_eq!(now.shown, [(1, 11 * S..13 * S), (2, 21 * S..23 * S)]);

        // Many times by chance: what is left of a zoom shows the same moments.
        let mut seed = 5u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        for _ in 0..300 {
            let mut cuts = Cuts::new(&[], 90 * S);
            for _ in 0..12 {
                cuts.cut_there(random(90 * S));
            }
            (0..cuts.clips().len()).for_each(|i| cuts.set_speed(i, [0.5, 1.0, 2.0][random(3) as usize]));
            for _ in 0..random(5) {
                cuts.add_title(random(cuts.length()), Title::default());
            }
            let all = (0..9).map(|i| { let a = i * 10 * S + random(5 * S); ZoomPart { start: a, end: a + S / 2 + random(4 * S), ..ZoomPart::default() } }).collect();
            let before = Zooms::new(all, true, &cuts);
            let mut c = Chosen::default();
            c.add((0..cuts.clips().len()).filter(|_| random(3) == 0).map(Thing::Clip));
            let mut edit = Edit { zooms: Some(before.all.clone()), ..Edit::default() };
            let was = cuts.clone();
            if !c.delete(&mut edit, &mut cuts, &before) {
                continue;
            }
            assert_eq!(edit.zooms.as_ref(), Some(&before.all), "deleting segments changes no zoom");
            let now = Zooms::new(before.all.clone(), true, &cuts);
            for (i, r) in &now.shown {
                let z = &before.all[*i];
                let shows = |t: i64| cuts.video(t).is_some();
                assert!(!shows(z.start) || (cuts.recording(r.start) - z.start).abs() < 20, "{z:?} {r:?}");
                assert!(!shows(z.end) || (cuts.recording_end(r.end) - z.end).abs() < 20, "{z:?} {r:?}");
            }
            let gone = before.shown.iter().filter(|s| now.place(s.0).is_none());
            assert!(gone.into_iter().all(|s| was.clips().iter().filter(|k| !k.is_card() && cuts.clips().contains(k)).all(|k| before.all[s.0].end <= k.start || before.all[s.0].start >= k.end)), "only those in deleted segments go");
        }

        // All segments, together with something else: nothing goes at all.
        let before = (edit.clone(), cuts.clone());
        c.set(Thing::Marker(0));
        c.add((0..3).map(Thing::Clip));
        assert!(!c.delete(&mut edit, &mut cuts, &now));
        assert_eq!((&edit, &cuts), (&before.0, &before.1));
    }

    #[test]
    fn e20_a_title_card_can_always_go() {
        let (mut edit, mut cuts) = (Edit::default(), Cuts::new(&[], 50 * S));
        let mut c = Chosen::default();
        c.set(Thing::Clip(0));
        assert!(!c.can_go(&edit, &cuts), "the only segment");
        cuts.add_title(50 * S, Title::default());
        assert!(!c.can_go(&edit, &cuts), "it still is");
        c.add([Thing::Clip(1)]);
        assert!(c.can_go(&edit, &cuts) && !c.delete(&mut edit, &mut cuts, &Zooms::default()), "both together would leave nothing");
        c.set(Thing::Clip(1));
        assert!(c.can_go(&edit, &cuts) && c.delete(&mut edit, &mut cuts, &Zooms::default()));
        assert_eq!((cuts, edit), (Cuts::new(&[], 50 * S), Edit::default()));
    }
}
