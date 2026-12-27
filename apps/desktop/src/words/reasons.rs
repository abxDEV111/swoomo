//! U5. What went wrong in the recorder, in the player or in an export. All of
//! that arrives in English, also from other programs and from the system, so the
//! logs and the command line stay in one language. Here the window translates it.
//!
//! What nobody translated stays English: better that than nothing.

use super::{ALL, Words};

/// What it is in English, and in this language. `{}` stands for a name, a path
/// or a number. The first row that fits counts.
pub type Reasons = &'static [(&'static str, &'static str)];

/// A whole chain, such as "cannot open a.json: Permission denied (os error 13)".
/// The numbers of the system mean nothing to most people, in any language.
pub fn translate(english: &str, to: &Words) -> String {
    let mut text = english.to_owned();
    while let Some(from) = text.find(" (os error ") {
        let end = text[from..].find(')').map_or(text.len(), |n| from + n + 1);
        text.replace_range(from..end, "");
    }
    if to.reasons.is_empty() { text } else { pieces(&text, to) }
}

fn pieces(text: &str, to: &Words) -> String {
    let row = to.reasons.iter().find_map(|(english, own)| {
        let found = holes(english, text)?;
        // Otherwise the end of a path would take the next reason with it.
        let whole = english.contains("({})") || found.iter().all(|f| !f.contains(": "));
        whole.then_some((found, own))
    });
    if let Some((found, own)) = row {
        let mut between = own.split("{}");
        let first = between.next().unwrap_or_default().to_owned();
        return found.iter().zip(between).fold(first, |all, (f, after)| all + &pieces(f, to) + after);
    }
    match text.split_once(": ") {
        // French has a space before the colon.
        Some((what, why)) => pieces(what.trim_end_matches('\u{a0}'), to) + to.numbers.colon + &pieces(why, to),
        None => text.to_owned(),
    }
}

/// What stands in `text` where the pattern has `{}`. None if it is another text.
fn holes<'a>(pattern: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let mut parts = pattern.split("{}").peekable();
    let mut rest = text.strip_prefix(parts.next()?)?;
    let mut found = vec![];
    while let Some(part) = parts.next() {
        // The last part ends the text.
        let end = if parts.peek().is_none() { rest.strip_suffix(part)?.len() } else { rest.find(part)? };
        found.push(&rest[..end]);
        rest = &rest[end + part.len()..];
    }
    rest.is_empty().then_some(found)
}

/// They only say that a program has a mistake, or stand in the terminal.
const ENGLISH_ONLY: &[&str] = &[
    "a GIF plays at least once",
    "a GIF shows 1 to {} pictures a second",
    "a highlight has no place",
    "a magnifying glass has no place",
    "a part of the scene has no size",
    "a picture has the wrong size",
    "a piece is not complete",
    "a text or a shape has no picture",
    "a text or a shape has no place",
    "a made-up voice needs one channel",
    "a video needs an even size",
    "already finished",
    "an area can only be recorded on a screen",
    "an area looks like 100,50,1280,720",
    "bad factor",
    "bad H.264 header",
    "bad H.264 output",
    "bad picture size",
    "bad rows",
    "broken H.264 decoder",
    "broken H.264 encoder",
    "cancelled",
    "cannot start the H.264 decoder",
    "cannot start the H.264 decoder (error {})",
    "cannot start the H.264 encoder",
    "cannot start {}",
    "colour conversion failed",
    "disk_full",
    "empty H.264 unit",
    "frames must be written in order",
    "H.264 data is cut short",
    "it has no room for pictures",
    "its pictures have an impossible size",
    "no frame was drawn",
    "no permission to read mice and touchpads",
    "no picture buffers",
    "no pipe",
    "not a plain picture",
    "on Wayland the desktop asks what to record",
    "only a GIF can play several times",
    "on X11, choose with --monitor or --window. See `swoomo sources`",
    "path has no folder",
    "path has no name",
    "picture data is too short",
    "picture is too large",
    "recording without {}",
    "that name cannot be used for a folder",
    "the background has no picture",
    "the camera has no place",
    "the decoder returned no picture",
    "the H.264 encoder failed (error {})",
    "the H.264 encoder rejected {}x{} (error {})",
    "the JPEG threads stopped",
    "the picture size changed",
    "the recording ended early",
    "the {} stopped sending sound",
    "this cursor is too large",
    "this frame rate is not possible",
    "this video size is not possible",
    "too many frames on the way",
    "unexpected cursor format",
    "unknown command {}. See `swoomo --help`",
    "unknown cursor image",
    "unknown cursor {}. Use pop, comic, classic, dark, light or recorded",
    "unknown quality {}. A GIF can have high or balanced",
    "unknown quality {}. Use high, medium or small",
    "unknown size {}. A GIF can have 480, 720 or 1080",
    "unknown size {}. Use 720, 1080, 4k or original",
    "use --ask or --pick-window",
    "use 24, 30 or 60 frames a second",
    "which project?",
    "which video?",
    "{} exists. Add --force to replace it",
    "{} has no pictures",
    // U10. Only for a report.
    "the recorder is gone",
    // C1. The pointer is then a part of the picture.
    "it is not known which screen is recorded",
    "there is no mouse",
    // A picture of a project that cannot be read is made again.
    "not a cover",
    // U9. Only for `swoomo update` and `swoomo install` in a terminal.
    "it does not answer",
    "it does not start",
    "it is not Swoomo",
    "no answer",
    "only the AppImage of Swoomo can be added to the menu",
    "Swoomo is not installed here",
    "there is no version to go back to",
    "this Swoomo is not an AppImage, so it cannot go back",
    "this Swoomo is not an AppImage, so it cannot update itself. The newest one is here",
    "too large",
];

/// U10. The same error with only what Swoomo says itself. Names, folders and whatever
/// else nobody knows becomes "…", so a report can never tell more than it should.
pub fn without_names(english: &str) -> String {
    if let Some((before, number)) = english.strip_suffix(')').and_then(|t| t.rsplit_once(" (os error ")).filter(|(_, n)| is_number(n)) {
        return format!("{} (os error {number})", without_names(before));
    }
    let known = ALL[1].reasons.iter().map(|(e, _)| *e).chain(ENGLISH_ONLY.iter().copied());
    let row = known.filter_map(|pattern| {
        let found = holes(pattern, english)?;
        let whole = pattern.contains("({})") || found.iter().all(|f| !f.contains(": "));
        whole.then_some((found, pattern))
    });
    // The one that says the most.
    if let Some((found, pattern)) = row.max_by_key(|(_, p)| p.replace("{}", "").len()) {
        let mut parts = pattern.split("{}");
        let mut out = parts.next().unwrap_or_default().to_owned();
        for (f, after) in found.iter().zip(parts) {
            // What a library answered, or a size. Any other number may be a name.
            let tells = is_number(f) && (out.ends_with("(error ") || out.ends_with('x') || after.starts_with('x'));
            out += &if tells { (*f).to_owned() } else { without_names(f) };
            out += after;
        }
        return out;
    }
    match english.split_once(": ") {
        Some((what, why)) => match (without_names(what), without_names(why)) {
            (a, b) if a == HIDDEN && b == HIDDEN => a,
            (a, b) => format!("{a}: {b}"),
        },
        None => HIDDEN.into(),
    }
}

const HIDDEN: &str = "…";

fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    (1..=11).contains(&digits.len()) && digits.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// C10. Only a terminal ever shows what goes wrong in this one.
    const TERMINAL: &str = "cli/src/allow.rs";

    /// The sources put them together, from a sentence and a name.
    const TOGETHER: &[&str] = &["recording without microphone", "recording without desktop sound", "the microphone stopped sending sound", "the desktop sound stopped sending sound"];

    /// The sources of all crates, in Rust and in C, without their tests.
    fn sources() -> Vec<(String, String)> {
        fn files(dir: &Path, all: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                match p.is_dir() {
                    true => files(&p, all),
                    false if p.extension().is_some_and(|e| e == "rs" || e == "c") => all.push(p),
                    false => {}
                }
            }
        }
        let mut all = vec![];
        for one in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates")).unwrap() {
            files(&one.unwrap().path().join("src"), &mut all);
        }
        all.iter().map(|f| (f.display().to_string(), std::fs::read_to_string(f).unwrap().split("#[cfg(test)]").next().unwrap().to_owned())).collect()
    }

    /// The texts of all errors in the sources, in pieces, with `{}` for what is
    /// filled in, and where they stand.
    fn all_errors() -> Vec<(String, String)> {
        let mut texts = vec![];
        for (file, source) in sources() {
            for start in ["bail!(", "ensure!(", "anyhow!(", "context(", "Err(", ".fail(", "Warning::", "snprintf(error, "] {
                for (at, _) in source.match_indices(start) {
                    for text in literals(&source[at + start.len()..], start == "Warning::") {
                        texts.extend(text.split(": ").filter(|t| !["{}", "%s"].contains(t)).map(|t| (t.to_owned(), file.clone())));
                    }
                }
            }
        }
        texts
    }

    /// The texts between here and the bracket that closes, or the end of the line.
    fn literals(source: &str, line: bool) -> Vec<String> {
        let (mut found, mut depth, mut all) = (vec![], 1, source.chars().peekable());
        while let Some(c) = all.next() {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                '\n' if line => break,
                '\'' if all.peek() == Some(&'"') => drop(all.next()),
                // `b"RIFF"` is no text for people.
                'b' if all.peek() == Some(&'"') => drop(all.by_ref().skip(1).find(|c| *c == '"')),
                '"' => {
                    let mut text = String::new();
                    while let Some(c) = all.next().filter(|c| *c != '"') {
                        match c {
                            '\\' => match all.next() {
                                Some('\n') => while all.next_if(|c| c.is_whitespace()).is_some() {},
                                Some(c) => text.push(c),
                                None => {}
                            },
                            '{' => {
                                while all.next().is_some_and(|c| c != '}') {}
                                text += "{}";
                            }
                            c => text.push(c),
                        }
                    }
                    found.push(text);
                }
                _ => {}
            }
            if depth == 0 && !line {
                break;
            }
        }
        found
    }

    #[test]
    fn u5_every_reason_has_a_translation() {
        let rows = ALL[1].reasons;
        let missing: Vec<_> = all_errors().into_iter().filter(|(_, file)| !file.ends_with(TERMINAL)).filter(|(t, _)| !ENGLISH_ONLY.contains(&t.as_str()) && !rows.iter().any(|(e, _)| holes(e, t).is_some())).collect();
        assert!(missing.is_empty(), "{missing:#?}");
    }

    #[test]
    fn u5_every_translation_is_still_needed() {
        let (said, sources) = (all_errors(), sources());
        // Not every text stands behind one of the words that `all_errors` knows.
        let there = |e: &str| said.iter().any(|(t, _)| t == e) || sources.iter().any(|(_, s)| s.contains(&format!("\"{e}")));
        // The ones of the system stand at the end.
        let ours = ALL[1].reasons.iter().take_while(|(e, _)| *e != "No such file or directory");
        let old: Vec<_> = ours.filter(|(e, _)| !TOGETHER.contains(e) && !there(e)).collect();
        assert!(old.is_empty(), "{old:#?}");
    }

    #[test]
    fn u5_all_languages_have_the_same_reasons() {
        assert!(ALL[0].reasons.is_empty());
        for other in &ALL[1..] {
            assert_eq!(other.reasons.len(), ALL[1].reasons.len(), "{}", other.own);
            for ((english, own), (first, _)) in other.reasons.iter().zip(ALL[1].reasons) {
                assert_eq!(english, first, "{}", other.own);
                assert_eq!(english.matches("{}").count(), own.matches("{}").count(), "{}: {own}", other.own);
                assert_ne!(english, own, "{}", other.own);
            }
        }
    }

    #[test]
    fn u5_reasons_change_their_language() {
        let all = |t: &str| ALL.iter().map(|l| translate(t, l)).collect::<Vec<_>>();
        // A chain with a path, and with the number of the system.
        let t = all("cannot open /home/me/a b/recording.json: Permission denied (os error 13)");
        assert_eq!(t[0], "cannot open /home/me/a b/recording.json: Permission denied");
        assert_eq!(t[1], "/home/me/a b/recording.json lässt sich nicht öffnen: der Zugriff ist nicht erlaubt");
        assert_eq!(t[2], "impossible d’ouvrir /home/me/a b/recording.json\u{a0}: accès refusé");
        assert_eq!(t[5], "无法打开 /home/me/a b/recording.json：没有权限");
        // A reason inside a reason.
        let t = all("cannot use X11 (cannot reach an X server: Connection refused (os error 111)) or the desktop's screen sharing");
        assert_eq!(t[1], "weder X11 (kein X-Server antwortet: die Verbindung wurde abgelehnt) noch die Bildschirmfreigabe des Desktops geht");
        // Three numbers.
        assert_eq!(all("that area is not inside DP-1 (1920x1080)")[4], "эта область не помещается в DP-1 (1920x1080)");
        // A part of it, and nothing of it.
        assert_eq!(all("zbus: Permission denied")[3], "zbus: permesso negato");
        assert_eq!(all("something else")[5], "something else");
        // The first words are translated already.
        assert_eq!(all("gibt es nicht: File exists")[1], "gibt es nicht: die Datei gibt es schon");
        assert_eq!(all("déjà\u{a0}: File exists")[2], "déjà\u{a0}: le fichier existe déjà");
    }

    #[test]
    fn u10_a_report_has_no_names() {
        for (english, safe) in [
            ("cannot open /home/me/Köln: 1/recording.json: Permission denied (os error 13)", "cannot open …: …: Permission denied (os error 13)"),
            ("cannot open /home/me/a b/recording.json: No such file or directory (os error 2)", "cannot open …: No such file or directory (os error 2)"),
            ("cannot use X11 (cannot reach an X server: Connection refused (os error 111)) or the desktop's screen sharing", "cannot use X11 (cannot reach an X server: Connection refused (os error 111)) or the desktop's screen sharing"),
            ("that area is not inside DP-1 (1920x1080)", "that area is not inside … (1920x1080)"),
            ("the H.264 encoder rejected 1921x1080 (error -5)", "the H.264 encoder rejected 1921x1080 (error -5)"),
            ("Meeting with Anna: something new", "…"),
            ("2024", "…"),
            ("Input/output error (os error 5)", "Input/output error (os error 5)"),
            ("Etwas von Anna (os error 7)", "… (os error 7)"),
        ] {
            let got = without_names(english);
            assert!(!["/home", "Köln", "Anna", "DP-1", "a b"].iter().any(|n| got.contains(n)), "{got}");
            assert_eq!(got, safe);
        }
        // Everything that Swoomo says itself stays readable.
        for (text, _) in all_errors().into_iter().filter(|(_, file)| !file.ends_with(TERMINAL)) {
            assert_ne!(without_names(&text), HIDDEN, "{text}");
        }
    }
}
