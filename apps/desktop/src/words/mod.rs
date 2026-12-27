//! U5. Every text that the window shows, in one place. A text with something in
//! it is a function, because other languages put the words in another order and
//! count in other ways.
//!
//! `bar`, `editor`, `projects`, `settings` and `numbers` have the tables and their English
//! texts. Every other language has a file of its own with the same texts in the
//! same order, and nothing builds while one of them is missing. What went wrong
//! in the recorder or in an export arrives in English, and `reasons` translates it.
//!
//! The rules for each language are at the top of its file. After a change to
//! `chinese`, `scripts/chinese-font.py` puts new letters into the font.

pub mod bar;
mod chinese;
pub mod editor;
mod french;
mod german;
mod italian;
pub mod numbers;
pub mod projects;
pub mod reasons;
mod russian;
pub mod settings;

use crate::settings::Language;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Makes a table of texts and its English list at once:
///
/// ```text
/// words! { Editor {
///     cut: "Cut",
///     segments(n: usize): if n == 1 { "1 segment".into() } else { format!("{n} segments") },
/// } }
/// ```
macro_rules! words {
    ($table:ident { $($(#[$about:meta])* $name:ident $(($($arg:ident: $kind:ty),*))?: $text:expr,)* }) => {
        pub struct $table {
            $($(#[$about])* pub $name: words!(@kind $(($($kind),*))?),)*
        }

        pub const ENGLISH: $table = $table {
            $($name: words!(@text $text $(, $($arg),*)?),)*
        };
    };
    (@kind) => { &'static str };
    (@kind ($($kind:ty),*)) => { fn($($kind),*) -> String };
    (@text $text:expr) => { $text };
    (@text $text:expr, $($arg:ident),*) => { |$($arg),*| $text };
}
use words;

/// The same table in another language:
///
/// ```text
/// texts! { EDITOR: Editor {
///     cut: "Schneiden",
///     segments(n): if n == 1 { "1 Segment".into() } else { format!("{n} Segmente") },
/// } }
/// ```
macro_rules! texts {
    ($list:ident: $table:ident { $($name:ident $(($($arg:ident),*))?: $text:expr,)* }) => {
        pub const $list: $table = $table { $($name: words!(@text $text $(, $($arg),*)?),)* };
    };
}
use texts;

/// All texts in one language.
pub struct Words {
    /// What its speakers call it.
    pub own: &'static str,
    /// As the system writes it.
    code: &'static str,
    pub bar: bar::Bar,
    pub editor: editor::Editor,
    pub projects: projects::Projects,
    pub settings: settings::Settings,
    pub numbers: numbers::Numbers,
    reasons: reasons::Reasons,
}

/// In the order of `LANGUAGES`. English comes first: it speaks when nobody asked
/// for anything else.
pub static ALL: [Words; 6] = [
    Words { own: "English", code: "en", bar: bar::ENGLISH, editor: editor::ENGLISH, projects: projects::ENGLISH, settings: settings::ENGLISH, numbers: numbers::ENGLISH, reasons: &[] },
    Words { own: "Deutsch", code: "de", bar: german::BAR, editor: german::EDITOR, projects: german::PROJECTS, settings: german::SETTINGS, numbers: german::NUMBERS, reasons: german::REASONS },
    Words { own: "Français", code: "fr", bar: french::BAR, editor: french::EDITOR, projects: french::PROJECTS, settings: french::SETTINGS, numbers: french::NUMBERS, reasons: french::REASONS },
    Words { own: "Italiano", code: "it", bar: italian::BAR, editor: italian::EDITOR, projects: italian::PROJECTS, settings: italian::SETTINGS, numbers: italian::NUMBERS, reasons: italian::REASONS },
    Words { own: "Русский", code: "ru", bar: russian::BAR, editor: russian::EDITOR, projects: russian::PROJECTS, settings: russian::SETTINGS, numbers: russian::NUMBERS, reasons: russian::REASONS },
    Words { own: "简体中文", code: "zh", bar: chinese::BAR, editor: chinese::EDITOR, projects: chinese::PROJECTS, settings: chinese::SETTINGS, numbers: chinese::NUMBERS, reasons: chinese::REASONS },
];

/// The languages to choose from, as their speakers call them.
pub const LANGUAGES: [Language; 6] = [Language::English, Language::German, Language::French, Language::Italian, Language::Russian, Language::Chinese];

static NOW: AtomicUsize = AtomicUsize::new(0);

/// Which one of `ALL` it is.
fn number_of(wish: Language) -> usize {
    LANGUAGES.iter().position(|l| *l == wish).unwrap_or_else(system)
}

/// The name of a language in that language.
pub fn own_name(l: Language) -> &'static str {
    ALL[number_of(l)].own
}

/// From now on, all windows of this program speak this language. Returns true if
/// that is new.
pub fn follow(wish: Language) -> bool {
    let new = number_of(wish);
    NOW.swap(new, Relaxed) != new
}

/// Which one of `ALL` speaks now, for what is kept for each language.
pub fn number() -> usize {
    NOW.load(Relaxed)
}

/// The code of the language that speaks now, such as "de".
pub fn code() -> &'static str {
    now().code
}

fn now() -> &'static Words {
    &ALL[number()]
}

pub fn bar() -> &'static bar::Bar {
    &now().bar
}

pub fn editor() -> &'static editor::Editor {
    &now().editor
}

pub fn projects() -> &'static projects::Projects {
    &now().projects
}

pub fn settings() -> &'static settings::Settings {
    &now().settings
}

pub fn numbers() -> &'static numbers::Numbers {
    &now().numbers
}

/// What went wrong, and why, in the language of now.
pub fn why(e: &anyhow::Error) -> String {
    reason(&format!("{e:#}"))
}

/// The same for what somebody can put right at once, such as keys that are no
/// shortcut. A report does not need it.
pub fn why_not(e: &anyhow::Error) -> String {
    reasons::translate(&format!("{e:#}"), now())
}

/// The same for what another program of Swoomo says. Both are kept for a report (U10).
pub fn reason(english: &str) -> String {
    crate::report::remember(english);
    reasons::translate(english, now())
}

/// The language of the system. A program can only read it when it starts.
fn system() -> usize {
    let get = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    first_known(&["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(get).unwrap_or_default(), &get("LANGUAGE").unwrap_or_default())
}

/// The first of the user's languages that is here. `list` has them in their order,
/// such as `de_AT:fr`, but plain C means that nobody chose anything.
fn first_known(locale: &str, list: &str) -> usize {
    if ["", "C", "POSIX"].contains(&locale.split('.').next().unwrap_or_default()) {
        return 0;
    }
    let known = |one: &str| {
        let name = one.split(['.', '@']).next()?;
        let (language, place) = name.split_once(['_', '-']).unwrap_or((name, ""));
        // Traditional characters are another way of writing.
        let other = language == "zh" && ["TW", "HK", "MO", "Hant"].iter().any(|p| place.starts_with(p));
        ALL.iter().position(|w| w.code == language && !other)
    };
    list.split(':').chain([locale]).find_map(known).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn u5_the_system_says_its_language() {
        let of = |locale, list| ALL[first_known(locale, list)].code;
        assert_eq!([of("de_AT.UTF-8", ""), of("ru_RU.UTF-8", ""), of("it_CH@euro", ""), of("fr", "")], ["de", "ru", "it", "fr"]);
        // The list comes first. A language that is not here is passed over.
        assert_eq!([of("en_US.UTF-8", "es_ES:fr_CA:de"), of("nl_NL.UTF-8", "nl:pt")], ["fr", "en"]);
        // Traditional characters are not simplified ones.
        assert_eq!([of("zh_CN.UTF-8", "zh_CN:zh"), of("zh_SG.UTF-8", ""), of("zh_TW.UTF-8", "zh_Hant_TW"), of("zh_HK.UTF-8", "zh_HK:de")], ["zh", "zh", "en", "de"]);
        // Nobody has chosen anything.
        assert_eq!([of("C.UTF-8", "de"), of("POSIX", "de"), of("", "de")], ["en"; 3]);
    }

    #[test]
    fn u5_every_language_counts_in_its_own_way() {
        let segments = |code: &str, n| (ALL.iter().find(|w| w.code == code).unwrap().editor.segments)(n);
        assert_eq!([1, 2].map(|n| segments("en", n)), ["1 segment", "2 segments"]);
        assert_eq!([1, 2].map(|n| segments("it", n)), ["1 segmento", "2 segmenti"]);
        assert_eq!([1, 2].map(|n| segments("zh", n)), ["1 个片段", "2 个片段"]);
        let russian = [1, 2, 4, 5, 11, 12, 14, 20, 21, 22, 25, 101, 111, 112].map(|n| segments("ru", n));
        let form = |n, form| format!("{n} фрагмент{form}");
        let of = [(1, ""), (2, "а"), (4, "а"), (5, "ов"), (11, "ов"), (12, "ов"), (14, "ов"), (20, "ов"), (21, ""), (22, "а"), (25, "ов"), (101, ""), (111, "ов"), (112, "ов")];
        assert_eq!(russian, of.map(|(n, f)| form(n, f)));
    }

    /// The texts of a language as they are written in its file.
    fn written(file: &str) -> Vec<String> {
        let code: String = file.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| [l, "\n"]).collect();
        let code = code.replace("\\\"", "\u{1}").replace("\\u{a0}", "\u{a0}").replace("\\u{202f}", "\u{202f}");
        code.split('"').skip(1).step_by(2).map(|t| t.replace('\u{1}', "\"")).collect()
    }

    /// What stands before and behind every place that has one of these signs.
    fn around(text: &str, signs: &[char]) -> Vec<(char, char, char)> {
        let all: Vec<char> = std::iter::once(' ').chain(text.chars()).chain([' ']).collect();
        all.windows(3).filter(|w| signs.contains(&w[1])).map(|w| (w[0], w[1], w[2])).collect()
    }

    #[test]
    fn u5_every_language_keeps_its_own_signs() {
        let files = [
            ("de", include_str!("german.rs")),
            ("fr", include_str!("french.rs")),
            ("it", include_str!("italian.rs")),
            ("ru", include_str!("russian.rs")),
            ("zh", include_str!("chinese.rs")),
        ];
        // The first text of a reason is English.
        let english: Vec<_> = REASONS_IN_ENGLISH.iter().flat_map(|r| r.iter().map(|(e, _)| *e)).collect();
        let mut wrong = vec![];
        for (code, file) in files {
            let all: Vec<_> = written(file).into_iter().filter(|t| !english.contains(&t.as_str())).collect();
            assert!(all.len() > 700, "{code} has only {} texts", all.len());
            for t in &all {
                let mut bad = |what: &str| wrong.push(format!("{code}: {what} in “{t}”"));
                let count = |c| t.matches(c).count();
                if t.contains(['\'', '"']) && !t.contains("Ubuntu on") {
                    bad("a sign from the typewriter");
                }
                if t.contains("...") || t.contains("  ") || t.trim() != t && code != "zh" && ![", ", ": ", "\u{a0}: "].contains(&t.as_str()) && !t.starts_with([' ', '\u{a0}', '\u{202f}']) {
                    bad("dots or spaces");
                }
                match code {
                    "de" if count('„') != count('“') || t.contains(['«', '»', '”']) => bad("a quotation mark"),
                    "ru" | "it" if count('«') != count('»') || around(t, &['«']).iter().any(|a| a.2.is_whitespace()) || around(t, &['»']).iter().any(|a| a.0.is_whitespace()) => bad("a quotation mark"),
                    "fr" => {
                        let narrow = around(t, &[';', '!', '?']).iter().any(|a| a.0 != '\u{202f}');
                        // Not in `{:02}`, in links and between numbers.
                        let colon = around(t, &[':']).iter().any(|a| a.2.is_whitespace() && a.0 != '\u{a0}');
                        let quote = around(t, &['«']).iter().any(|a| a.2 != '\u{a0}') || around(t, &['»']).iter().any(|a| a.0 != '\u{a0}');
                        if narrow || colon || quote {
                            bad("a space");
                        }
                    }
                    "zh" => {
                        let chinese = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c);
                        let half = around(t, &[',', ':', ';', '!', '?', '.']).iter().any(|a| chinese(a.0));
                        let pairs: Vec<char> = t.chars().collect();
                        let close = pairs.windows(2).any(|w| chinese(w[0]) && w[1].is_ascii_alphanumeric() || chinese(w[1]) && w[0].is_ascii_alphanumeric());
                        if half || close || count('“') != count('”') {
                            bad("a sign or a space");
                        }
                    }
                    _ => {}
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    const REASONS_IN_ENGLISH: [reasons::Reasons; 5] = [german::REASONS, french::REASONS, italian::REASONS, russian::REASONS, chinese::REASONS];
}
