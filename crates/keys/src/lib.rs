//! C10. Which pressed keys are a shortcut that may be saved, and what they are
//! called. Everything that hears a keyboard asks here before a key goes
//! anywhere, so this is the place to read whether typed text can get out.
//!
//! The rule: a key counts while Ctrl, Alt or Super is down on the same keyboard.
//! Shift and AltGr do not count, because people write with them, and with AltGr
//! nothing counts at all. Without those keys, only the few in `Kind::Alone` can
//! be told, and only if somebody has switched that on.

mod names;

pub use names::{kind_of, kind_of_code, name, name_of_code, sign};

use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Modifier {
    // In the order in which they are named.
    Ctrl,
    Alt,
    Shift,
    Super,
    /// AltGr and what does the same: it writes other letters.
    Writes,
}

impl Modifier {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ctrl => "Ctrl",
            Self::Alt => "Alt",
            Self::Shift => "Shift",
            Self::Super => "Super",
            Self::Writes => "AltGr",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Modifier(Modifier),
    /// It writes nothing: Esc, Enter, Tab, Delete, the arrows and F1 to F12.
    Alone,
    /// Everything else, also what nobody knows. It may be a part of a text.
    Writes,
}

/// Whether a press of this key may be told while these others are down.
pub fn may_tell(held: &[Modifier], key: Kind, alone: bool) -> bool {
    let has = |m| held.contains(&m);
    match key {
        Kind::Modifier(_) => false,
        _ if has(Modifier::Writes) => false,
        _ if has(Modifier::Ctrl) || has(Modifier::Alt) || has(Modifier::Super) => true,
        Kind::Alone => alone,
        Kind::Writes => false,
    }
}

/// What is down on one keyboard. It remembers no key that writes: only whether
/// the last one is still down.
#[derive(Debug, Default)]
pub struct Held {
    modifiers: BTreeMap<u32, Modifier>,
    last: Option<u32>,
    /// Modifiers that the system did not know about a moment ago.
    doubted: Vec<u32>,
}

impl Held {
    /// The modifiers that are down with this press, if it may be told.
    pub fn press(&mut self, code: u32, kind: Kind, alone: bool) -> Option<Vec<(u32, Modifier)>> {
        if let Kind::Modifier(m) = kind {
            self.modifiers.insert(code, m);
            return None;
        }
        // A key that stays down comes again and again.
        if self.last.replace(code) == Some(code) {
            return None;
        }
        let held: Vec<Modifier> = self.modifiers.values().copied().collect();
        may_tell(&held, kind, alone).then(|| self.modifiers.iter().map(|(c, m)| (*c, *m)).collect())
    }

    pub fn release(&mut self, code: u32) {
        self.modifiers.remove(&code);
        if self.last == Some(code) {
            self.last = None;
        }
    }

    /// Something was missed, perhaps that Ctrl went up. Better to miss a shortcut
    /// than to take a text for one.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn is_empty(&self) -> bool {
        self.modifiers.is_empty()
    }

    /// Compares with what the system says. A modifier that is up there twice in
    /// a row is up, also if nobody told so. Once is not enough: the news may
    /// still be on its way.
    pub fn compare(&mut self, is_down: impl Fn(u32) -> bool) {
        let up: Vec<u32> = self.modifiers.keys().copied().filter(|c| !is_down(*c)).collect();
        for c in up.iter().filter(|c| self.doubted.contains(c)) {
            self.modifiers.remove(c);
        }
        self.doubted = up;
    }
}

/// The names, in the usual order: "Ctrl", "Shift", "P".
pub fn named(held: &[Modifier], key: String) -> Vec<String> {
    let mut all = held.to_vec();
    all.sort_unstable();
    all.dedup();
    all.into_iter().map(|m| m.name().to_owned()).chain([key]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Modifier::*;

    #[test]
    fn c10_only_shortcuts_are_told() {
        for alone in [false, true] {
            assert!(may_tell(&[Ctrl], Kind::Writes, alone) && may_tell(&[Ctrl, Shift], Kind::Writes, alone));
            assert!(may_tell(&[Alt], Kind::Alone, alone) && may_tell(&[Super], Kind::Writes, alone));
            // Capitals, and letters that need AltGr.
            assert!(!may_tell(&[], Kind::Writes, alone) && !may_tell(&[Shift], Kind::Writes, alone));
            assert!(!may_tell(&[Writes], Kind::Writes, alone) && !may_tell(&[Ctrl, Writes], Kind::Writes, alone));
            assert!(!may_tell(&[Ctrl], Kind::Modifier(Shift), alone));
            assert_eq!(may_tell(&[], Kind::Alone, alone), alone);
            assert_eq!(may_tell(&[Shift], Kind::Alone, alone), alone);
        }
    }

    #[test]
    fn c10_a_key_that_stays_down_counts_once() {
        let mut h = Held::default();
        assert_eq!(h.press(29, Kind::Modifier(Ctrl), false), None);
        assert_eq!(h.press(31, Kind::Writes, false), Some(vec![(29, Ctrl)]));
        assert_eq!(h.press(31, Kind::Writes, false), None);
        h.release(31);
        assert!(h.press(31, Kind::Writes, false).is_some());
        h.release(31);
        h.release(29);
        assert_eq!(h.press(31, Kind::Writes, false), None);
    }

    /// The worst that could happen: Ctrl goes up, nobody hears it, and everything
    /// after that would count as a shortcut.
    #[test]
    fn c10_a_missed_release_opens_nothing() {
        let mut h = Held::default();
        h.press(29, Kind::Modifier(Ctrl), false);
        h.compare(|_| false);
        // Perhaps it was only pressed a moment ago.
        assert!(h.press(31, Kind::Writes, false).is_some());
        h.compare(|_| true);
        h.compare(|_| false);
        assert!(!h.is_empty());
        h.compare(|_| false);
        assert!(h.is_empty() && h.press(32, Kind::Writes, false).is_none());
        h.press(29, Kind::Modifier(Ctrl), false);
        h.forget();
        assert!(h.press(33, Kind::Writes, false).is_none());
    }

    #[test]
    fn c10_keys_have_their_usual_order() {
        assert_eq!(named(&[Shift, Ctrl, Ctrl], "P".into()), ["Ctrl", "Shift", "P"]);
        assert_eq!(named(&[Super, Alt], "Tab".into()), ["Alt", "Super", "Tab"]);
    }
}
