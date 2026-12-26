//! C10. What is written on the keys of this keyboard. The key between T and U is
//! a Y in America and a Z in Germany, so Ctrl+Z is another key there.

use std::collections::HashMap;
use swoomo_keys::{Held, Kind, kind_of, kind_of_code, name, name_of_code, named};

/// Which symbols are on each key, by the kernel's number of the key. In each
/// layout there is one without Shift and one with it.
#[derive(Debug, Default)]
pub struct Keymap(HashMap<u32, Vec<[u32; 2]>>);

impl Keymap {
    pub fn insert(&mut self, code: u32, layouts: Vec<[u32; 2]>) {
        self.0.insert(code, layouts);
    }

    /// The symbol on a key in this layout. If it has none, that of the first one
    /// that has.
    fn symbols(&self, code: u32, layout: usize) -> Option<[u32; 2]> {
        let all = self.0.get(&code)?;
        all.get(layout).filter(|s| s[0] != 0).or(all.iter().find(|s| s[0] != 0)).copied()
    }

    pub fn kind(&self, code: u32, layout: usize) -> Kind {
        match self.symbols(code, layout) {
            Some(s) => kind_of(s[0]),
            // Without a keymap, the place of a key has to do.
            None if self.0.is_empty() => kind_of_code(code),
            None => Kind::Writes,
        }
    }

    pub fn name(&self, code: u32, layout: usize) -> Option<String> {
        let digit = |s: u32| (0x30..=0x39).contains(&s);
        // In France, the digits need Shift, and shortcuts work without it.
        let of = |s: [u32; 2]| name(if digit(s[1]) && (2..=11).contains(&code) { s[1] } else { s[0] });
        let latin = |n: &String| n.chars().all(|c| c < '\u{250}');
        let own = self.symbols(code, layout).and_then(of).filter(latin);
        // Programs in Russian or Greek know their shortcuts by Latin letters too.
        let other = || self.0.get(&code)?.iter().copied().filter_map(of).find(latin);
        own.or_else(other).or_else(|| name_of_code(code).map(str::to_owned))
    }

    /// A press on a keyboard, if it is a shortcut.
    pub fn press(&self, held: &mut Held, code: u32, layout: usize, alone: bool) -> Option<Vec<String>> {
        let with = held.press(code, self.kind(code, layout), alone)?;
        let with: Vec<_> = with.into_iter().map(|w| w.1).collect();
        Some(named(&with, self.name(code, layout)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// America, Germany, France and Russia.
    fn keymap() -> Keymap {
        let mut k = Keymap::default();
        k.insert(29, vec![[0xffe3; 2]; 4]);
        k.insert(56, vec![[0xffe9; 2]; 4]);
        k.insert(100, vec![[0xffea; 2], [0xfe03; 2], [0xfe03; 2], [0xffea; 2]]);
        k.insert(21, vec![[0x79, 0x59], [0x7a, 0x5a], [0x79, 0x59], [0x6ce, 0x6ee]]);
        k.insert(2, vec![[0x31, 0x21], [0x31, 0x21], [0x26, 0x31], [0x31, 0x21]]);
        k.insert(103, vec![[0xff52, 0]]);
        k
    }

    #[test]
    fn c10_keys_are_called_as_they_look() {
        let k = keymap();
        assert_eq!([0, 1, 2, 3].map(|l| k.name(21, l).unwrap()), ["Y", "Z", "Y", "Y"]);
        assert_eq!([0, 1, 2, 3].map(|l| k.name(2, l).unwrap()), ["1"; 4]);
        assert_eq!((k.name(103, 3).unwrap(), k.name(31, 0).unwrap()), ("Up".into(), "S".into()));
    }

    #[test]
    fn c10_altgr_writes_and_alt_does_not() {
        let k = keymap();
        let with = |code: u32, layout| {
            let mut h = Held::default();
            k.press(&mut h, code, layout, false);
            k.press(&mut h, 21, layout, false)
        };
        assert_eq!((with(56, 1), with(29, 1)), (Some(vec!["Alt".into(), "Z".into()]), Some(vec!["Ctrl".into(), "Z".into()])));
        assert_eq!((with(100, 0), with(100, 1)), (Some(vec!["Alt".into(), "Y".into()]), None));
        assert_eq!(k.press(&mut Held::default(), 103, 0, true), Some(vec!["Up".into()]));
        assert_eq!(k.press(&mut Held::default(), 21, 0, true), None);
    }
}
