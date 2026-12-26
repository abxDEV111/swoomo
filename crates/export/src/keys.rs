//! C10. Pressed shortcuts: when each one shows, where, and how it comes and goes.
//! How they are drawn is in `crates/notes`, and what may be saved at all in
//! `crates/keys`.
//!
//! One shows for some time after it was pressed, counted in the video. The next
//! one takes its place. The same one again only stays longer, and dips.

use crate::note::{Notes, soft};
use std::ops::Range;
use std::sync::Arc;
use swoomo_keys::sign;
use swoomo_notes::Caps;
use swoomo_project::{Cuts, Edit, KeyLook, KeyPlace};
use swoomo_render::{Area, NoteAt};

/// A shortcut that was recorded.
#[derive(Debug, Clone, PartialEq)]
pub struct Press {
    /// In recording time.
    pub t: i64,
    /// Such as "Ctrl" and "S".
    pub keys: Vec<String>,
}

/// One on the timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    /// Its number among all presses. If the same one came again, that of the first.
    pub number: usize,
    /// From when to when it shows in the video.
    pub place: Range<i64>,
    /// The numbers of all presses, and when they were, in running time.
    pub presses: Vec<(usize, i64)>,
    /// Somebody hid it, or all of its kind. `place` is where it would show.
    pub hidden: bool,
}

/// The shortest one.
const LEAST: i64 = 100_000_000;
/// How long it takes to come, and to go.
const COMES: i64 = 130_000_000;
const GOES: i64 = 220_000_000;
/// How long it dips when it is pressed again.
const DIPS: i64 = 160_000_000;
/// To the edges of the video, on the canvas.
const EDGE: f32 = 72.0;

/// All shortcuts that are left after the cuts, in order. Those that are hidden
/// come last.
pub fn shortcuts(all: &[Press], edit: &Edit, cuts: &Cuts) -> Vec<Shortcut> {
    let length = cuts.run(cuts.length());
    let stays = (edit.keys.stays * 1e9) as i64;
    let (mut shown, mut hidden): (Vec<Shortcut>, Vec<Shortcut>) = (vec![], vec![]);
    // Somebody chose where the last one ends.
    let mut fixed = false;
    for (number, p) in all.iter().enumerate() {
        // What was cut out was not pressed in this video.
        let Some(at) = cuts.video(p.t).map(|v| cuts.run(v)) else { continue };
        let part = edit.pressed.part(p.t);
        let start = part.start.map_or(at, |s| cuts.run(cuts.nearest(s)));
        let end = part.end.map_or(at + stays, |e| cuts.run(cuts.nearest_end(e))).min(length);
        let one = |start: i64, end: i64, hidden: bool| Shortcut { number, place: start..end, presses: vec![(number, at)], hidden };
        if part.hidden || edit.pressed.hides(&p.keys) {
            // They were hidden together, and come back together.
            let alike = |l: &&mut Shortcut| all[l.number].keys == p.keys && l.presses.last().is_some_and(|n| n.0 + 1 == number) && edit.pressed.part(all[l.number].t).hidden == part.hidden;
            if let Some(last) = hidden.last_mut().filter(|l| at < l.place.end).filter(alike) {
                last.presses.push((number, at));
                last.place.end = last.place.end.max(end);
            } else if start < end {
                hidden.push(one(start, end, true));
            }
            continue;
        }
        let mut from = start;
        if let Some(last) = shown.last_mut() {
            if all[last.number].keys == p.keys && at < last.place.end && part.start.is_none() {
                last.presses.push((number, at));
                if !fixed {
                    last.place.end = last.place.end.max(end);
                }
                if part.end.is_some() {
                    (last.place.end, fixed) = (end.max(last.place.start + LEAST), true);
                }
                continue;
            }
            from = from.max(last.place.start + LEAST);
        }
        let end = end.max(from + LEAST).min(length);
        if from >= end {
            continue;
        }
        if let Some(last) = shown.last_mut() {
            last.place.end = last.place.end.min(from);
        }
        shown.push(one(from, end, false));
        fixed = part.end.is_some();
    }
    shown.append(&mut hidden);
    for s in &mut shown {
        s.place = cuts.place_of(&s.place);
    }
    shown
}

/// Those that a video shows.
pub(crate) struct Keys {
    /// What stands on them, and from when to when, in running time.
    all: Vec<(Vec<String>, Shortcut)>,
    look: KeyLook,
    notes: Arc<Notes>,
}

/// How it looks at a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    alpha: f32,
    size: f32,
}

impl Keys {
    /// `cuts` have no title cards any more.
    pub fn new(all: &[Press], edit: &Edit, cuts: &Cuts, notes: Arc<Notes>) -> Self {
        let shown = if edit.rows.keys.hidden { vec![] } else { shortcuts(all, edit, cuts) };
        let words = |s: &Shortcut| all[s.number].keys.iter().map(|k| sign(k).to_owned()).collect();
        Self { all: shown.into_iter().filter(|s| !s.hidden).map(|s| (words(&s), s)).collect(), look: edit.keys, notes }
    }

    fn pose(&self, i: usize, t: i64) -> Pose {
        let s = &self.all[i].1;
        let long = s.place.end - s.place.start;
        // One that takes the place of another does not fade: that would flicker.
        let beside = |other: Option<usize>, near: &dyn Fn(&Range<i64>) -> i64| other.and_then(|o| self.all.get(o)).is_some_and(|o| near(&o.1.place).abs() < 1_000_000);
        let after = beside(i.checked_sub(1), &|o| o.end - s.place.start);
        let before = beside(Some(i + 1), &|o| o.start - s.place.end);
        let (since, left) = (t - s.place.start, s.place.end - t);
        let (comes, goes) = (COMES.min(long / 3).max(1), GOES.min(long / 3).max(1));
        let mut p = Pose { alpha: 1.0, size: 1.0 };
        if since < comes {
            let v = soft(since as f32 / comes as f32);
            (p.alpha, p.size) = (if after { 1.0 } else { v }, 0.92 + 0.08 * v);
        }
        if left < goes && !before {
            p.alpha *= soft(left as f32 / goes as f32);
        }
        if let Some(d) = s.presses.iter().skip(1).map(|a| t - a.1).find(|d| (0..DIPS).contains(d)) {
            p.size *= 1.0 - 0.06 * (d as f32 / DIPS as f32 * std::f32::consts::PI).sin();
        }
        p
    }

    /// The one that shows at a moment, in running time. `scale` is how many
    /// pixels of the video each one of the canvas has.
    pub fn at(&self, t: i64, canvas: (f32, f32), size: (u32, u32), scale: f32) -> Option<NoteAt> {
        let i = self.all.iter().position(|s| s.1.place.contains(&t))?;
        let pose = self.pose(i, t);
        if pose.alpha <= 0.0 {
            return None;
        }
        // Long ones get smaller rather than wider than the video.
        let k = |wide: f32| scale * self.look.size.min((canvas.0 - 2.0 * EDGE) / wide);
        let c = Caps { keys: &self.all[i].0, style: self.look.style, dark: self.look.dark };
        let d = self.notes.caps(&c, k)?;
        let ((w, h), edge) = ((d.size.0 * d.pixels, d.size.1 * d.pixels), EDGE * scale);
        let (wide, high) = (size.0 as f32, size.1 as f32);
        let x = match self.look.place {
            KeyPlace::TopLeft | KeyPlace::BottomLeft => edge,
            KeyPlace::Top | KeyPlace::Bottom => (wide - w) / 2.0,
            KeyPlace::TopRight | KeyPlace::BottomRight => wide - w - edge,
        };
        let y = if matches!(self.look.place, KeyPlace::TopLeft | KeyPlace::Top | KeyPlace::TopRight) { edge } else { high - h - edge };
        // It grows and shrinks around its middle. At rest, its pixels are those of
        // the video.
        let (mx, my, s) = (x.round() + w / 2.0, y.round() + h / 2.0, pose.size);
        let area = Area::new(mx + (d.left - w / 2.0) * s, my + (d.top - h / 2.0) * s, d.image.width as f32 * s, d.image.height as f32 * s);
        let area = if s == 1.0 { Area::new(area.x.round(), area.y.round(), area.width, area.height) } else { area };
        Some(NoteAt { image: d.image, area, alpha: pose.alpha, above: true, clip: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Clip;

    const S: i64 = 1_000_000_000;

    fn presses(all: &[(i64, &str)]) -> Vec<Press> {
        all.iter().map(|(t, k)| Press { t: t * S / 10, keys: k.split('+').map(String::from).collect() }).collect()
    }

    /// Their numbers and places, in tenths of a second.
    fn places(all: &[Press], edit: &Edit, cuts: &Cuts) -> Vec<(usize, i64, i64)> {
        shortcuts(all, edit, cuts).iter().filter(|s| !s.hidden).map(|s| (s.number, s.place.start * 10 / S, s.place.end * 10 / S)).collect()
    }

    #[test]
    fn c10_one_shows_at_a_time() {
        let all = presses(&[(10, "Ctrl+S"), (20, "Ctrl+C"), (60, "Ctrl+Z"), (70, "Ctrl+Z"), (80, "Ctrl+Z"), (195, "Esc")]);
        let (mut edit, cuts) = (Edit::default(), Cuts::new(&[], 20 * S));
        assert_eq!(places(&all, &edit, &cuts), [(0, 10, 20), (1, 20, 35), (2, 60, 95), (5, 195, 200)]);
        assert_eq!(shortcuts(&all, &edit, &cuts)[2].presses.len(), 3);
        // All of a kind, and a single one. The one before gets its time back.
        edit.pressed.hide(&all[2].keys, true);
        edit.pressed.change(all[1].t, |p| p.hidden = true);
        assert_eq!(places(&all, &edit, &cuts), [(0, 10, 25), (5, 195, 200)]);
        let hidden: Vec<_> = shortcuts(&all, &edit, &cuts).into_iter().filter(|s| s.hidden).map(|s| (s.number, s.presses.len())).collect();
        assert_eq!(hidden, [(1, 1), (2, 3)], "three that came together stay together");
        // Pulled longer, it ends where the next one comes, and earlier not before
        // the one before.
        let mut edit = Edit::default();
        edit.pressed.change(all[1].t, |p| (p.start, p.end) = (Some(S / 2), Some(9 * S)));
        assert_eq!(places(&all, &edit, &cuts), [(0, 10, 11), (1, 11, 60), (2, 60, 95), (5, 195, 200)]);
        // The end of three together.
        let mut edit = Edit::default();
        edit.pressed.change(all[2].t, |p| p.end = Some(12 * S));
        assert_eq!(places(&all, &edit, &cuts)[2], (2, 60, 120));
    }

    #[test]
    fn c10_cuts_and_speed_do_not_shorten_them() {
        let all = presses(&[(10, "Ctrl+S"), (50, "Ctrl+C"), (90, "Ctrl+V")]);
        // Four times as fast, and the middle is gone.
        let cuts = Cuts::new(&[Clip::new(0, 4 * S, 4.0), Clip::new(8 * S, 20 * S, 1.0)], 20 * S);
        let shown = shortcuts(&all, &Edit::default(), &cuts);
        assert_eq!(shown.iter().map(|s| (s.number, s.place.clone())).collect::<Vec<_>>(), [(0, S / 4..7 * S / 4), (2, 2 * S..7 * S / 2)]);
    }

    #[test]
    fn c10_they_come_and_go_without_flicker() {
        let all = presses(&[(10, "Ctrl+S"), (20, "Ctrl+C"), (40, "Ctrl+C"), (45, "Ctrl+C")]);
        let keys = Keys::new(&all, &Edit::default(), &Cuts::new(&[], 20 * S), Arc::new(Notes::new(Default::default())));
        let look = |i: usize, t: i64| keys.pose(i, t * S / 1000);
        assert!(look(0, 1001).alpha < 0.1 && look(0, 1500) == Pose { alpha: 1.0, size: 1.0 });
        // The next one takes its place at once.
        assert_eq!((look(0, 1999).alpha, look(1, 2001).alpha), (1.0, 1.0));
        assert!(look(1, 3499).alpha < 0.1);
        assert!(look(2, 4580).size < 0.95 && look(2, 4700).size == 1.0);
    }
}
