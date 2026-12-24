//! U5. How each language writes numbers, sizes, lists and the names of keys.

use super::words;

words! { Numbers {
    point: ".",
    // What stands behind a number, with the space before it.
    percent: "%",
    seconds: " s",
    milliseconds: " ms",
    kilobytes: " kB",
    megabytes: " MB",
    gigabytes: " GB",
    // Between the parts of a list, and before the last one.
    comma: ", ",
    and: " and ",
    // Before the reason of something, and at the end of a sentence.
    colon: ": ",
    full_stop: ".",
    // The keys that are not called the same everywhere.
    ctrl: "Ctrl",
    shift: "Shift",
    enter: "Enter",
    escape: "Esc",
} }

impl Numbers {
    pub fn number(&self, v: f64, digits: usize) -> String {
        format!("{v:.digits$}").replace('.', self.point)
    }

    /// `part` goes from 0.0 to 1.0.
    pub fn percent(&self, part: f32) -> String {
        format!("{:.0}{}", part * 100.0, self.percent)
    }

    /// "8.1 s"
    pub fn seconds(&self, s: f64) -> String {
        self.number(s, 1) + self.seconds
    }

    pub fn gigabytes(&self, b: f64, digits: usize) -> String {
        self.number(b / 1e9, digits) + self.gigabytes
    }

    pub fn megabytes(&self, b: f64, digits: usize) -> String {
        self.number(b / 1e6, digits) + self.megabytes
    }

    pub fn kilobytes(&self, b: f64) -> String {
        self.number(b / 1e3, 0) + self.kilobytes
    }

    /// "2 segments, 1 zoom and 1 marker"
    pub fn list(&self, all: &[String]) -> String {
        match all.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, others)) => format!("{}{}{last}", others.join(self.comma), self.and),
            None => String::new(),
        }
    }

    /// Keys as this language calls them. In the settings and in the code they
    /// have their English names, such as `Ctrl+Shift+R`.
    pub fn keys(&self, english: &str) -> String {
        let name = |k| match k {
            "Ctrl" => self.ctrl,
            "Shift" => self.shift,
            "Enter" => self.enter,
            "Esc" => self.escape,
            k => k,
        };
        english.split('+').map(name).collect::<Vec<_>>().join("+")
    }
}
