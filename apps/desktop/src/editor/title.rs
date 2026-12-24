//! E20. Title cards in the editor: a new one, and the settings of one.

use super::note;
use super::panel::{Panel, backgrounds};
use crate::theme::{SECONDS, dim, heading, on_background, slider};
use crate::words::editor as w;
use eframe::egui::Ui;
use swoomo_export::Notes;
use swoomo_project::{Color, Cuts, Edit, Note, TextStyle, Title};

/// For videos without a background of their own.
const DARK: (Color, Color) = ([18, 19, 23], [18, 19, 23]);

/// A new one for this moment of the video. It looks like the nearest one, or has
/// the background of the video.
pub fn new(edit: &Edit, cuts: &Cuts, t: i64) -> Title {
    let far = |i: &usize| { let p = cuts.place(*i); (p.start - t).max(t - p.end) };
    let nearest = (0..cuts.clips().len()).filter(|i| cuts.clips()[*i].is_card()).min_by_key(far);
    let like = nearest.and_then(|i| cuts.clips()[i].title.clone()).unwrap_or_else(|| {
        let (usual, background) = (Title::default(), edit.frame.as_ref().map_or(DARK, |f| f.background));
        Title { background, text: Note { color: on_background(background), ..usual.text.clone() }, ..usual }
    });
    Title { text: Note { words: w().new_title.into(), ..like.text.clone() }, ..like }
}

/// The colour of its words as long as nobody chooses another one.
fn usual(t: &Title) -> Color {
    if matches!(t.text.style, TextStyle::Plain | TextStyle::Title) { on_background(t.background) } else { t.text.style.color() }
}

/// So they can still be read after another style or background was chosen.
fn stay_readable(t: &mut Title, was: &Title) {
    if was.text.color == usual(was) {
        t.text.color = usual(t);
    }
}

pub fn settings(ui: &mut Ui, panel: &mut Panel, t: &mut Title, notes: &Notes) {
    let was = t.clone();
    note::text(ui, panel, &mut t.text, notes);
    let before = t.length as f32 / 1e9;
    let mut long = before;
    slider(ui, w().title_length, &mut long, *Title::LENGTHS.start() as f32 / 1e9..=*Title::LENGTHS.end() as f32 / 1e9, SECONDS, None);
    if long != before {
        t.length = (f64::from(long) * 1000.0).round() as i64 * 1_000_000;
    }
    heading(ui, w().background);
    backgrounds(ui, &mut t.background, true);
    stay_readable(t, &was);
    note::colour(ui, &mut t.text);
    note::ways(ui, &mut t.text);
    ui.label(dim(w().title_waits));
}

#[cfg(test)]
mod tests {
    use super::*;
    use swoomo_project::Frame;

    const S: i64 = 1_000_000_000;

    #[test]
    fn e20_words_can_be_read_on_every_background() {
        let (dark, bright, ink) = (DARK, ([242; 3], [242; 3]), [28, 29, 37]);
        let mut t = Title { background: dark, ..Title::default() };
        let mut change = |style: TextStyle, background: (Color, Color)| {
            let was = t.clone();
            (t.text.style, t.background) = (style, background);
            stay_readable(&mut t, &was);
            t.text.color
        };
        assert_eq!([change(TextStyle::Title, bright), change(TextStyle::Accent, bright), change(TextStyle::Plain, bright)], [ink, Note::ACCENT, ink]);
        assert_eq!([change(TextStyle::Label, bright), change(TextStyle::Label, dark), change(TextStyle::Title, dark)], [[255; 3]; 3]);
        // A colour that someone chose stays.
        t.text.color = [1, 2, 3];
        let was = t.clone();
        t.background = bright;
        stay_readable(&mut t, &was);
        assert_eq!(t.text.color, [1, 2, 3]);
    }

    #[test]
    fn e20_a_new_card_looks_like_the_nearest_one() {
        let (mut edit, mut cuts) = (Edit::default(), Cuts::new(&[], 60 * S));
        let first = new(&edit, &cuts, 9 * S);
        assert_eq!((first.background, first.text.color, first.text.words.as_str()), (Frame::default().background, [255; 3], w().new_title));
        // Dark letters on a bright background, and a dark one without a frame.
        let bright = ([242, 242, 245], [242, 242, 245]);
        edit.frame = Some(Frame { background: bright, ..Frame::default() });
        assert_eq!(new(&edit, &cuts, 9 * S).text.color, [28, 29, 37]);
        edit.frame = None;
        assert_eq!((new(&edit, &cuts, 9 * S).background, new(&edit, &cuts, 9 * S).text.color), (DARK, [255; 3]));

        for (t, size, length) in [(10 * S, 90.0, 2 * S), (40 * S, 30.0, 5 * S)] {
            cuts.add_title(t, Title { length, text: Note { size, words: "Part 1".into(), ..first.text.clone() }, ..first.clone() });
        }
        for (t, size, length) in [(0, 90.0, 2 * S), (24 * S, 90.0, 2 * S), (30 * S, 30.0, 5 * S), (60 * S, 30.0, 5 * S)] {
            let one = new(&edit, &cuts, t);
            assert_eq!((one.text.size, one.length, one.text.words.as_str()), (size, length, w().new_title), "{t}");
        }
    }
}
