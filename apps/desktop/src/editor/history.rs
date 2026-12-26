//! E14. Undo and redo. It keeps earlier copies of the settings. They are
//! small, and going back can never miss a detail.

use swoomo_project::Edit;

pub struct History {
    past: Vec<Edit>,
    /// As it was at the last finished change.
    now: Edit,
    future: Vec<Edit>,
}

impl History {
    pub fn new(now: Edit) -> Self {
        Self { past: vec![], now, future: vec![] }
    }

    /// Notices a change. While `busy`, for example during a drag, it is not
    /// finished yet: one movement is one step.
    pub fn note(&mut self, edit: &Edit, busy: bool) {
        if !busy && *edit != self.now {
            self.past.push(std::mem::replace(&mut self.now, edit.clone()));
            self.future.clear();
        }
    }

    /// Changes all steps, so that going back and forth never changes it.
    pub fn always(&mut self, change: impl Fn(&mut Edit)) {
        self.past.iter_mut().chain(&mut self.future).chain([&mut self.now]).for_each(change);
    }

    pub fn can_undo(&self, edit: &Edit) -> bool {
        !self.past.is_empty() || *edit != self.now
    }

    pub fn can_redo(&self, edit: &Edit) -> bool {
        !self.future.is_empty() && *edit == self.now
    }

    /// Changes `edit` back. False when there is nothing left to undo.
    pub fn undo(&mut self, edit: &mut Edit) -> bool {
        self.note(edit, false);
        let Some(before) = self.past.pop() else { return false };
        self.future.push(std::mem::replace(&mut self.now, before));
        *edit = self.now.clone();
        true
    }

    pub fn redo(&mut self, edit: &mut Edit) -> bool {
        self.note(edit, false);
        let Some(after) = self.future.pop() else { return false };
        self.past.push(std::mem::replace(&mut self.now, after));
        *edit = self.now.clone();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::chosen::{Chosen, Thing};
    use crate::editor::zoom::Zooms;
    use swoomo_project::{ClickSound, Crop, Cuts, Effect, Item, Kind, Marker, Music, Note, NoteKind, Title, ZoomPart};

    #[test]
    fn a1_what_was_always_so_is_no_step() {
        let mut edit = Edit::default();
        let mut h = History::new(edit.clone());
        edit.cursor_size = 2.0;
        h.note(&edit, false);
        edit.cursor_size = 3.0;
        h.note(&edit, false);
        h.undo(&mut edit);
        let mute = |e: &mut Edit| e.rows.microphone.hidden = true;
        mute(&mut edit);
        h.always(mute);
        assert!(h.can_redo(&edit), "it is no change of its own");
        h.redo(&mut edit);
        assert_eq!((edit.cursor_size, edit.rows.microphone.hidden), (3.0, true));
        while h.undo(&mut edit) {
            assert!(edit.rows.microphone.hidden);
        }
        assert!(edit.cursor_size == Edit::default().cursor_size);
    }

    #[test]
    fn e14_a_thousand_changes_can_be_undone_and_redone() {
        const LENGTH: i64 = 90_000_000_000;
        let mut seed = 11u64;
        let mut random = |most: i64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i64 % most
        };
        let first = Edit::default();
        let mut edit = first.clone();
        let mut h = History::new(edit.clone());
        let mut steps = vec![first.clone()];
        let (mut together, mut titles) = (0, 0);
        while steps.len() <= 1000 {
            let mut c = Cuts::new(&edit.clips, LENGTH);
            let i = random(c.clips().len() as i64) as usize;
            // The first change to a zoom takes over the automatic ones.
            let auto = || (0..9).map(|i| ZoomPart { start: i * 9_000_000_000, end: i * 9_000_000_000 + 4_000_000_000, exact: false, auto: true, ..ZoomPart::default() }).collect();
            let zooms = Zooms::new(edit.zooms.clone().unwrap_or_else(auto), edit.auto_zoom, &c);
            match random(39) {
                0 | 1 => drop(c.cut(random(c.length()))),
                2 => drop(c.remove(i)),
                3 => c.set_speed(i, [0.5, 1.0, 2.0, 8.0][random(4) as usize]),
                4 => c.set_end(i, random(LENGTH)),
                5 => drop(c.bring_back(i)),
                6 | 21 | 22 => edit.markers.push(Marker { t: random(LENGTH), name: format!("{}", random(99)) }),
                7 => drop(edit.markers.pop()),
                8 => edit.crop = (random(3) > 0).then(|| Crop { x: random(50) as f32 / 100.0, y: 0.1, width: 0.5, height: 0.4 }),
                36 => (edit.click.sound, edit.click.volume) = ([ClickSound::Soft, ClickSound::Drop][random(2) as usize], random(20) as f32 / 10.0),
                37 => edit.music = (random(4) > 0).then(|| Music { file: format!("{}.wav", random(9)), ..Music::default() }),
                38 => {
                    if let Some(m) = &mut edit.music {
                        let start = random(c.length() / 2);
                        m.put(&(start..start + random(c.length() / 2)), &c);
                    }
                }
                9 => edit.click.kind = [Effect::None, Effect::Circle, Effect::Ripple, Effect::Rings][random(4) as usize],
                12 => {
                    if let Some(place) = zooms.free(c.wait(c.run(random(c.length()))), 0, &c) {
                        edit.zooms = Some(zooms.with_new(&place, &c).0);
                    }
                }
                13 if !zooms.shown.is_empty() => {
                    let n = random(zooms.shown.len() as i64) as usize;
                    let room = zooms.room(n, &c);
                    let start = room.start + random(room.end - room.start);
                    edit.zooms = Some(zooms.moved(n, &c.place_of(&(start..room.end)), &c).0);
                }
                14 if !zooms.all.is_empty() => {
                    let mut all = zooms.all.clone();
                    let z = &mut all[random(zooms.all.len() as i64) as usize];
                    (z.level, z.stay, z.at_once) = (1.1 + random(39) as f32 / 10.0, random(2) == 0, random(2) == 0);
                    edit.zooms = Some(all);
                }
                15 => edit.zooms = if random(4) == 0 || zooms.all.is_empty() { None } else { Some(zooms.without(&[random(zooms.all.len() as i64) as usize], &c)) },
                16 => edit.auto_zoom = !edit.auto_zoom,
                17 => {
                    for m in &edit.markers {
                        c.cut_there(m.t);
                    }
                }
                18..=20 => {
                    // Several things at once are one step.
                    let mut chosen = Chosen::default();
                    chosen.add((0..c.clips().len()).map(Thing::Clip).filter(|_| random(3) == 0));
                    chosen.add((0..edit.markers.len()).map(Thing::Marker).filter(|_| random(2) == 0));
                    chosen.add(zooms.shown.iter().map(|z| Thing::Zoom(z.0)).filter(|_| random(3) == 0));
                    chosen.add((0..edit.items.len()).map(Thing::Item).filter(|_| random(2) == 0));
                    chosen.add((0..edit.notes.len()).map(Thing::Note).filter(|_| random(2) == 0));
                    let before = (edit.clone(), c.clone());
                    if chosen.delete(&mut edit, &mut c, &zooms) {
                        together += usize::from(chosen.len() > 1);
                    } else {
                        assert_eq!((&edit, &c), (&before.0, &before.1));
                    }
                }
                23 | 24 => {
                    let start = random(LENGTH - 5_000_000_000);
                    let kind = [Kind::Highlight, Kind::Blur, Kind::Pixels, Kind::Cover, Kind::Magnify][random(5) as usize];
                    edit.items.push(Item { start, end: start + 3_000_000_000, kind, ..Item::default() });
                }
                25 if !edit.items.is_empty() => {
                    let n = random(edit.items.len() as i64) as usize;
                    (edit.items[n].x, edit.items[n].dim, edit.items[n].follow) = (random(70) as f32 / 100.0, random(100) as f32 / 100.0, random(2) == 0);
                }
                28 | 29 => {
                    let start = random(LENGTH - 5_000_000_000);
                    let kind = [NoteKind::Text, NoteKind::Arrow, NoteKind::Drawing, NoteKind::Number][random(4) as usize];
                    edit.notes.push(Note { start, end: start + 3_000_000_000, words: format!("{}", random(99)), ..Note::new(kind, 1.6) });
                }
                30 if !edit.notes.is_empty() => {
                    let n = random(edit.notes.len() as i64) as usize;
                    let n = &mut edit.notes[n];
                    (n.x, n.size, n.moves) = (random(70) as f32 / 100.0, 20.0 + random(100) as f32, random(2) == 0);
                    n.strokes.push(vec![(random(100) as f32 / 100.0, 0.5)]);
                }
                31 | 32 => {
                    let words = format!("{}", random(99));
                    c.add_title(random(c.length()), Title { length: 500_000_000 + random(9_000_000_000), text: Note { words, ..Title::default().text }, ..Title::default() });
                    titles += 1;
                }
                33 | 34 if c.clips()[i].is_card() => match (random(2), c.clips()[i].title.clone()) {
                    (0, Some(t)) => c.set_title(i, Title { length: 500_000_000 + random(9_000_000_000), ..t }),
                    _ => drop(c.move_title(i, random(c.length()))),
                },
                26 => edit.pressed.change(random(9) * 1_000_000_000, |k| (k.hidden, k.end) = (!k.hidden, Some(LENGTH))),
                27 => {
                    let kind = vec!["Ctrl".into(), format!("{}", random(5))];
                    edit.pressed.hide(&kind, !edit.pressed.hides(&kind));
                }
                10 => edit.hide_idle = (random(2) > 0).then_some(random(10) as f32),
                _ => {
                    // A slider that is still held is not a step yet.
                    for _ in 0..5 {
                        edit.cursor_size = 1.0 + random(300) as f32 / 100.0;
                        h.note(&edit, true);
                    }
                }
            }
            edit.clips = c.to_clips();
            h.note(&edit, false);
            if steps.last() != Some(&edit) {
                steps.push(edit.clone());
            }
        }
        assert!(together > 50, "{together} times two things or more");
        assert!(titles > 30, "{titles} title cards");
        for want in steps.iter().rev().skip(1) {
            assert!(h.can_undo(&edit) && h.undo(&mut edit));
            assert_eq!(edit, *want);
        }
        assert_eq!(edit, first);
        assert!(!h.can_undo(&edit) && !h.undo(&mut edit));
        for want in &steps[1..] {
            assert!(h.can_redo(&edit) && h.redo(&mut edit));
            assert_eq!(edit, *want);
        }
        assert!(!h.redo(&mut edit));
        // A new change ends the way forward.
        h.undo(&mut edit);
        edit.auto_zoom = !edit.auto_zoom;
        assert!(!h.redo(&mut edit) && h.undo(&mut edit));
        assert_eq!(edit, steps[999]);
    }
}
