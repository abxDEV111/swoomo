//! U5. Every text that the window shows, in one place. A text with something in
//! it is a function, because other languages put the words in another order and
//! count in other ways.
//!
//! For another language, one more list like `ENGLISH` is needed for each table.
//! It does not build while one of its texts is missing.

pub mod bar;
pub mod editor;
pub mod settings;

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

pub fn bar() -> &'static bar::Bar {
    &bar::ENGLISH
}

pub fn editor() -> &'static editor::Editor {
    &editor::ENGLISH
}

pub fn settings() -> &'static settings::Settings {
    &settings::ENGLISH
}

/// "2 segments, 1 zoom and 1 marker"
pub fn list(all: &[String], and: &str) -> String {
    match all.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} {and} {last}", others.join(", ")),
        None => String::new(),
    }
}
