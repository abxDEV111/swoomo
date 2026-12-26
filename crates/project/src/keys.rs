use serde::{Deserialize, Serialize};
use std::ops::RangeInclusive;

/// C10. How the pressed shortcuts look in the video. All of them look the same.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyLook {
    pub style: KeyStyle,
    pub dark: bool,
    /// 1.0 is the usual size.
    pub size: f32,
    /// Seconds in the video, whatever its speed is.
    pub stays: f32,
    pub place: KeyPlace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyStyle {
    /// Each key as it is on a keyboard.
    Drawn,
    /// All in one line of text.
    Label,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyPlace {
    TopLeft,
    Top,
    TopRight,
    BottomLeft,
    Bottom,
    BottomRight,
}

/// C10. What somebody changed about one pressed shortcut.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyPart {
    /// When it was pressed, in recording time. That says which one it is.
    pub t: i64,
    /// From when to when it shows, if that is not as usual. In recording time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    pub hidden: bool,
}

/// C10. Everything about the shortcuts that belongs to one recording.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pressed {
    /// All of these are hidden, such as ["Ctrl", "C"].
    pub hidden: Vec<Vec<String>>,
    /// Only those that were changed, in order.
    pub parts: Vec<KeyPart>,
}

impl KeyPlace {
    pub const ALL: [Self; 6] = [Self::TopLeft, Self::Top, Self::TopRight, Self::BottomLeft, Self::Bottom, Self::BottomRight];
}

impl KeyStyle {
    /// The usual colour: white keys, and a dark label.
    pub fn is_dark(self) -> bool {
        self == Self::Label
    }
}

impl Default for KeyLook {
    fn default() -> Self {
        Self { style: KeyStyle::Drawn, dark: false, size: 1.0, stays: 1.5, place: KeyPlace::Bottom }
    }
}

impl KeyLook {
    pub const SIZES: RangeInclusive<f32> = 0.5..=2.0;
    pub const STAYS: RangeInclusive<f32> = 0.5..=5.0;

    pub(crate) fn repair(&mut self) {
        let usual = Self::default();
        let within = |v: &mut f32, r: RangeInclusive<f32>, usual: f32| *v = if v.is_finite() { v.clamp(*r.start(), *r.end()) } else { usual };
        within(&mut self.size, Self::SIZES, usual.size);
        within(&mut self.stays, Self::STAYS, usual.stays);
    }
}

impl Pressed {
    pub fn hides(&self, keys: &[String]) -> bool {
        self.hidden.iter().any(|h| h == keys)
    }

    /// Hides all shortcuts of a kind, or shows them again.
    pub fn hide(&mut self, keys: &[String], hidden: bool) {
        self.hidden.retain(|h| h != keys);
        if hidden {
            self.hidden.push(keys.to_vec());
        }
    }

    pub fn part(&self, t: i64) -> KeyPart {
        self.parts.iter().find(|p| p.t == t).copied().unwrap_or(KeyPart { t, ..KeyPart::default() })
    }

    /// Changes one shortcut. What is as usual again is not kept.
    pub fn change(&mut self, t: i64, change: impl FnOnce(&mut KeyPart)) {
        let mut p = self.part(t);
        change(&mut p);
        self.parts.retain(|p| p.t != t);
        if p != (KeyPart { t, ..KeyPart::default() }) {
            self.parts.insert(self.parts.partition_point(|p| p.t < t), p);
        }
    }

    pub(crate) fn repair(&mut self) {
        self.parts.sort_by_key(|p| p.t);
        self.parts.dedup_by_key(|p| p.t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_only_changes_are_kept() {
        let mut p = Pressed::default();
        p.change(7, |k| k.hidden = true);
        p.change(3, |k| k.end = Some(9));
        assert_eq!(p.parts.iter().map(|k| k.t).collect::<Vec<_>>(), [3, 7]);
        assert!(p.part(7).hidden && !p.part(5).hidden);
        p.change(7, |k| k.hidden = false);
        assert_eq!(p.parts.len(), 1);
        let copy = ["Ctrl", "C"].map(String::from);
        p.hide(&copy, true);
        p.hide(&copy, true);
        assert!(p.hides(&copy) && p.hidden.len() == 1 && !p.hides(&copy[..1]));
        p.hide(&copy, false);
        assert!(!p.hides(&copy));
    }

    #[test]
    fn c10_broken_numbers_are_repaired() {
        let mut l = KeyLook { size: f32::NAN, stays: 99.0, ..KeyLook::default() };
        l.repair();
        assert_eq!((l.size, l.stays), (1.0, 5.0));
    }
}
