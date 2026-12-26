//! What keys are called. X11 and the keymaps of Wayland know a key by its
//! symbol, and the kernel by its number, which says where it is.

use crate::{Kind, Modifier};

/// What the kernel calls the keys, as they are on an American keyboard. Others
/// say with their symbol what is on a key.
const PLACES: [(u32, &str); 92] = [
    (1, "Esc"), (2, "1"), (3, "2"), (4, "3"), (5, "4"), (6, "5"), (7, "6"), (8, "7"), (9, "8"), (10, "9"), (11, "0"), (12, "-"), (13, "="),
    (14, "Backspace"), (15, "Tab"), (16, "Q"), (17, "W"), (18, "E"), (19, "R"), (20, "T"), (21, "Y"), (22, "U"), (23, "I"), (24, "O"), (25, "P"),
    (26, "["), (27, "]"), (28, "Enter"), (30, "A"), (31, "S"), (32, "D"), (33, "F"), (34, "G"), (35, "H"), (36, "J"), (37, "K"), (38, "L"),
    (39, ";"), (40, "'"), (41, "`"), (43, "\\"), (44, "Z"), (45, "X"), (46, "C"), (47, "V"), (48, "B"), (49, "N"), (50, "M"), (51, ","), (52, "."),
    (53, "/"), (55, "*"), (57, "Space"), (59, "F1"), (60, "F2"), (61, "F3"), (62, "F4"), (63, "F5"), (64, "F6"), (65, "F7"), (66, "F8"),
    (67, "F9"), (68, "F10"), (71, "7"), (72, "8"), (73, "9"), (74, "-"), (75, "4"), (76, "5"), (77, "6"), (78, "+"), (79, "1"), (80, "2"),
    (81, "3"), (82, "0"), (83, "."), (87, "F11"), (88, "F12"), (96, "Enter"), (98, "/"), (99, "Print"), (102, "Home"), (103, "Up"),
    (104, "Page Up"), (105, "Left"), (106, "Right"), (107, "End"), (108, "Down"), (109, "Page Down"), (110, "Insert"), (111, "Delete"), (119, "Pause"),
];

pub fn name_of_code(code: u32) -> Option<&'static str> {
    PLACES.iter().find(|p| p.0 == code).map(|p| p.1)
}

fn alone(name: &str) -> bool {
    matches!(name, "Esc" | "Enter" | "Tab" | "Delete" | "Up" | "Down" | "Left" | "Right") || name.len() > 1 && name.starts_with('F')
}

/// The right Alt writes letters on most keyboards, so it counts as AltGr here.
pub fn kind_of_code(code: u32) -> Kind {
    match code {
        29 | 97 => Kind::Modifier(Modifier::Ctrl),
        42 | 54 => Kind::Modifier(Modifier::Shift),
        56 => Kind::Modifier(Modifier::Alt),
        100 => Kind::Modifier(Modifier::Writes),
        125 | 126 => Kind::Modifier(Modifier::Super),
        _ => if name_of_code(code).is_some_and(alone) { Kind::Alone } else { Kind::Writes },
    }
}

/// The same for the symbol of a key.
pub fn kind_of(symbol: u32) -> Kind {
    match symbol {
        0xffe1 | 0xffe2 => Kind::Modifier(Modifier::Shift),
        0xffe3 | 0xffe4 => Kind::Modifier(Modifier::Ctrl),
        // Meta and Alt are one key on today's keyboards.
        0xffe7..=0xffea => Kind::Modifier(Modifier::Alt),
        0xffeb..=0xffee => Kind::Modifier(Modifier::Super),
        // Mode_switch, and what the third and the fifth letter of a key need.
        0xff7e | 0xfe02..=0xfe13 => Kind::Modifier(Modifier::Writes),
        _ => if name(symbol).as_deref().is_some_and(alone) { Kind::Alone } else { Kind::Writes },
    }
}

/// The name of a key by its symbol, the one without Shift. None if there is
/// nothing on it that one could show.
pub fn name(symbol: u32) -> Option<String> {
    let of = match symbol {
        0x20 | 0xff80 => "Space",
        0xff08 => "Backspace",
        0xff09 | 0xfe20 => "Tab",
        0xff0d | 0xff8d => "Enter",
        0xff13 => "Pause",
        0xff1b => "Esc",
        0xff50 | 0xff95 => "Home",
        0xff51 | 0xff96 => "Left",
        0xff52 | 0xff97 => "Up",
        0xff53 | 0xff98 => "Right",
        0xff54 | 0xff99 => "Down",
        0xff55 | 0xff9a => "Page Up",
        0xff56 | 0xff9b => "Page Down",
        0xff57 | 0xff9c => "End",
        0xff61 => "Print",
        0xff63 | 0xff9e => "Insert",
        0xffff | 0xff9f => "Delete",
        0xffaa => "*",
        0xffab => "+",
        0xffac | 0xffae => ".",
        0xffad => "-",
        0xffaf => "/",
        0xffb0..=0xffb9 => return Some((symbol - 0xffb0).to_string()),
        0xffbe..=0xffc9 => return Some(format!("F{}", symbol - 0xffbd)),
        // Letters and signs of Western Europe have their own numbers, and other
        // ones have 0x1000000 before them.
        0x21..=0x7e | 0xa1..=0xff => return letter(symbol),
        0x100_0100..=0x110_ffff => return letter(symbol - 0x100_0000),
        _ => return None,
    };
    Some(of.into())
}

fn letter(number: u32) -> Option<String> {
    let c = char::from_u32(number).filter(|c| !c.is_control() && !c.is_whitespace())?;
    let mut large = c.to_uppercase();
    // "ß" would become two letters.
    Some(match (large.next(), large.next()) { (Some(l), None) => l, _ => c }.to_string())
}

/// What stands on the key in a picture. Arrows are easier to see than words.
pub fn sign(name: &str) -> &str {
    match name {
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c10_keys_have_names() {
        let of = |s| name(s).unwrap_or_default();
        assert_eq!([of(0x73), of(0x50), of(0xf6), of(0xdf), of(0x2b)], ["S", "P", "Ö", "ß", "+"]);
        assert_eq!([of(0xffbe), of(0xffc9), of(0xffb7), of(0xff1b), of(0xff8d)], ["F1", "F12", "7", "Esc", "Enter"]);
        assert_eq!([of(0x100_0142), of(0x100_044b)], ["Ł", "Ы"]);
        // Dead keys, loud and quiet, and nothing at all.
        assert_eq!([name(0xfe51), name(0x1008_ff13), name(0), name(0x100_0085)], [None, None, None, None]);
        assert_eq!([name_of_code(31), name_of_code(88), name_of_code(240)], [Some("S"), Some("F12"), None]);
    }

    /// Whatever is not on the list may be a letter.
    #[test]
    fn c10_nothing_that_writes_counts_as_a_key_alone() {
        let told: Vec<&str> = (0..=767).filter(|c| kind_of_code(*c) == Kind::Alone).filter_map(name_of_code).collect();
        let mut wanted = vec!["Esc", "Tab", "Enter"];
        let f: Vec<String> = (1..=12).map(|n| format!("F{n}")).collect();
        wanted.extend(f.iter().map(String::as_str));
        wanted.extend(["Enter", "Up", "Left", "Right", "Down", "Delete"]);
        assert_eq!(told, wanted);
        for symbol in (0x20..=0xff).chain(0x1a1..=0xfff).chain(0xfe50..=0xfe90).chain(0xffaa..=0xffb9).chain(0x100_0100..=0x100_ffff) {
            assert_eq!(kind_of(symbol), Kind::Writes, "{symbol:#x}");
        }
        for code in [57, 14, 102, 110, 0, 500] {
            assert_eq!(kind_of_code(code), Kind::Writes, "{code}");
        }
    }
}
