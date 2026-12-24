use std::path::Path;
use std::sync::{LazyLock, Mutex, MutexGuard};
use swoomo_notes::{Drawn, Painter, Scale, add_picture, clear, keep};
use swoomo_project::{Note, NoteKind, TextStyle};

const UNIT: (f32, f32) = (1920.0, 1080.0);
const ONE: Scale = Scale { unit: UNIT, pixels: 1.0, part: (0.0, 0.0), level: 1.0, tight: false };

/// Looking for all fonts takes a while, so only once.
fn painter() -> MutexGuard<'static, Painter> {
    static ONCE: LazyLock<Mutex<Painter>> = LazyLock::new(|| Mutex::new(Painter::new(std::env::temp_dir())));
    ONCE.lock().unwrap_or_else(|e| e.into_inner())
}

fn text(words: &str) -> Note {
    Note { words: words.into(), style: TextStyle::Plain, ..Note::new(NoteKind::Text, 16.0 / 9.0) }
}

/// Where there is something to see: left, top, right, bottom, from the middle.
fn seen(d: &Drawn) -> [f32; 4] {
    let mut e = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (i, _) in d.rgba.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 127) {
        let (x, y) = ((i % d.width as usize) as f32 / d.level + d.left as f32, (i / d.width as usize) as f32 / d.level + d.top as f32);
        e = [e[0].min(x), e[1].min(y), e[2].max(x + 1.0 / d.level), e[3].max(y + 1.0 / d.level)];
    }
    e
}

#[test]
fn e18_latin_russian_chinese_and_arabic() {
    let mut p = painter();
    for words in ["Press Publish", "Нажмите кнопку", "点击发布按钮", "اضغط على نشر"] {
        let known = p.letters(&text(words), UNIT);
        assert!(!known.lost, "{words}: no font for it. It needs Noto Sans CJK and Noto Sans Arabic");
        // Some Arabic letters become one sign together.
        assert!((words.chars().count() - 2..=words.chars().count()).contains(&known.steps), "{words}: {}", known.steps);
        assert!(seen(&p.draw(&text(words), &ONE, None).unwrap())[2] > 100.0, "{words}");
    }
    // No font has this one.
    assert!(p.letters(&text("a\u{10FFFE}"), UNIT).lost);
}

#[test]
fn e18_arabic_is_joined_and_goes_from_right_to_left() {
    let mut p = painter();
    // The first of two joined letters has another form than one alone. Both
    // texts are as wide, so only the letters can differ.
    let ink = |p: &mut Painter, words: &str| p.draw(&text(words), &ONE, None).unwrap().rgba.chunks(4).map(|c| u32::from(c[3])).sum::<u32>();
    let (joined, single) = (ink(&mut p, "عع"), ink(&mut p, "ع\u{200C}ع"));
    assert!(joined.abs_diff(single) > single / 10, "{joined} {single}");
    // The first letters that are typed stand on the right, in Latin on the left.
    let half = |p: &mut Painter, words: &str| seen(&p.draw(&text(words), &ONE, Some(3)).unwrap());
    let arabic = half(&mut p, "اضغط على نشر");
    assert!(arabic[0] > 0.0, "{arabic:?}");
    let latin = half(&mut p, "Press Publish");
    assert!(latin[2] < 0.0, "{latin:?}");
}

#[test]
fn e18_a_missing_font_gets_a_replacement() {
    let mut p = painter();
    assert!(p.has("") && !p.has("No Such Font"));
    let names = p.names();
    assert!(names.iter().all(|n| p.has(n)));
    let other = Note { font: "No Such Font".into(), ..text("Hello") };
    assert_eq!(p.draw(&other, &ONE, None), p.draw(&text("Hello"), &ONE, None));
}

#[test]
fn e18_lines_break_at_the_width() {
    let mut p = painter();
    let long = text("One two three four five six seven eight nine ten");
    let one = p.extent(&long, UNIT);
    let several = p.extent(&Note { width: 0.2, ..long.clone() }, UNIT);
    assert!(((several.right - several.left) - 0.2 * 1920.0).abs() < 0.01);
    assert!(several.bottom > one.bottom * 2.5);
    // An empty text and a very small width still give something to click on.
    for n in [text(""), Note { width: 0.0001, ..text("word") }] {
        let e = p.extent(&n, UNIT);
        assert!(e.right > 5.0 && e.bottom > 5.0, "{e:?}");
        p.draw(&n, &ONE, None).unwrap();
    }
}

/// E20. On a title card, one must not see how long the lines may get.
#[test]
fn e20_the_field_behind_words_can_end_beside_them() {
    let mut p = painter();
    let wide = |p: &mut Painter, words: &str, tight| { let e = seen(&p.draw(&Note { width: 0.8, style: TextStyle::Accent, ..text(words) }, &Scale { tight, ..ONE }, None).unwrap()); e[2] - e[0] };
    let alone = p.extent(&Note { style: TextStyle::Accent, ..text("Part 2") }, UNIT);
    assert!((wide(&mut p, "Part 2", false) - 0.8 * 1920.0).abs() < 2.0);
    assert!((wide(&mut p, "Part 2", true) - (alone.right - alone.left)).abs() < 2.0);
    // Several lines never need more than there is.
    let long = "One two three four five six ".repeat(8);
    let width = wide(&mut p, &long, true);
    assert!(width > 0.6 * 1920.0 && width < 0.8 * 1920.0 + 1.0, "{width}");
}

/// The same shape at every size, so that nothing jumps when a zoom gets a
/// sharper picture, and never outside of what `extent` says.
#[test]
fn e18_e19_same_place_at_every_size() {
    let mut p = painter();
    let shape = |kind| Note::new(kind, 16.0 / 9.0);
    let stroke = vec![(0.1, 0.1), (0.5, 0.9), (0.9, 0.2)];
    let mut all = vec![
        text("Publish"),
        Note { style: TextStyle::Label, ..text("Publish") },
        Note { style: TextStyle::Title, ..text("点击 نشر") },
        shape(NoteKind::Arrow),
        Note { width: -0.1, height: 0.2, bend: -0.5, ..shape(NoteKind::Arrow) },
        shape(NoteKind::Line),
        shape(NoteKind::Box),
        Note { fill: 1.0, ..shape(NoteKind::Circle) },
        Note { number: 12, ..shape(NoteKind::Number) },
        Note { width: 0.2, height: 0.2, strokes: vec![stroke], ..shape(NoteKind::Drawing) },
    ];
    all.push(Note { bend: 0.5, ..all[3].clone() });
    for n in &all {
        let e = p.extent(n, UNIT);
        let first = seen(&p.draw(n, &Scale { level: 4.0, ..ONE }, None).unwrap());
        for (pixels, part, level) in [(1.0, (0.0, 0.0), 1.0), (1.0, (0.5, 0.25), 1.0), (2.0, (0.9, 0.0), 2.0), (0.5, (0.0, 0.0), 1.0)] {
            let d = p.draw(n, &Scale { pixels, part, level, ..ONE }, None).unwrap();
            let s = seen(&d);
            for i in 0..4 {
                let is = (s[i] - if i % 2 == 0 { part.0 } else { part.1 }) / pixels;
                assert!((is - first[i]).abs() < 1.05 / pixels.min(1.0), "{:?} {pixels} {part:?} {level}: {s:?} instead of {first:?}", n.kind);
            }
        }
        let inside = first[0] > e.left - 0.6 && first[1] > e.top - 0.6 && first[2] < e.right + 0.6 && first[3] < e.bottom + 0.6;
        // Letters may stand out a little, as in every program.
        assert!(inside, "{:?} {first:?} {e:?}", n.kind);
    }
}

#[test]
fn e18_e19_very_large_ones_stay_within_limits() {
    let mut p = painter();
    let n = Note { width: 4.0, height: 4.0, fill: 1.0, ..Note::new(NoteKind::Box, 16.0 / 9.0) };
    let d = p.draw(&n, &Scale { pixels: 2.0, level: 8.0, ..ONE }, None).unwrap();
    assert!(d.width <= 8192 && d.height <= 8192 && d.level < 1.0 && u64::from(d.width) * u64::from(d.height) < 21_000_000);
    assert_eq!(d.rgba.len(), (d.width * d.height * 4) as usize);
}

#[test]
fn e19_own_pictures_are_copied_and_stay_sharp() {
    let dir = std::env::temp_dir().join(format!("swoomo-notes-{}", std::process::id()));
    let folder = dir.join("pictures");
    std::fs::create_dir_all(&dir).unwrap();
    // Lines of one pixel: scaled down badly, they would be black or white.
    let lines = image::RgbaImage::from_fn(1600, 800, |x, _| image::Rgba(if x % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] }));
    let from = dir.join("logo.png");
    lines.save(&from).unwrap();
    let a = add_picture(&from, &folder).unwrap();
    assert_eq!((a.file.as_str(), a.shape), ("1.png", 2.0));
    // L1. The same one again is no second file.
    assert_eq!(add_picture(&from, &folder).unwrap().file, "1.png");
    std::fs::remove_file(&from).unwrap();

    let mut p = Painter::new(folder.clone());
    let n = Note { file: a.file, width: 200.0 / 1920.0, height: 100.0 / 1080.0, corners: 0.0, ..Note::new(NoteKind::Picture, 1.0) };
    let d = p.draw(&n, &ONE, None).unwrap();
    let middle = &d.rgba[(d.height / 2 * d.width + d.width / 2) as usize * 4..][..4];
    assert!((120..=135).contains(&middle[0]) && middle[3] == 255, "{middle:?}");
    assert_eq!(seen(&d).map(f32::round), [-100.0, -50.0, 100.0, 50.0]);

    // Something else, and a picture that is gone.
    std::fs::write(&from, "no picture").unwrap();
    assert!(add_picture(&from, &folder).is_err());
    assert!(add_picture(Path::new("/nowhere.png"), &folder).is_err());
    assert_eq!(p.draw(&Note { file: "9.png".into(), ..n }, &ONE, None), None);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn l1_the_name_of_a_picture_never_comes_back_for_another_one() {
    let folder = std::env::temp_dir().join(format!("swoomo-names-{}", std::process::id()));
    let used = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect();
    let there = |n: &str| folder.join(n).exists();
    // At the same moment, each still gets its own one.
    let mut all: Vec<String> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..8u8).map(|i| s.spawn({ let f = &folder; move || keep(&[i], f).unwrap() })).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    all.sort();
    assert_eq!(all, ["1.png", "2.png", "3.png", "4.png", "5.png", "6.png", "7.png", "8.png"]);
    let first = std::fs::read(folder.join("1.png")).unwrap();
    assert_eq!(keep(&first, &folder).unwrap(), "1.png");
    // Someone may be about to use the new ones.
    clear(&folder, &used(&[]));
    assert!(all.iter().all(|n| there(n)));
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(100);
    for n in &all {
        std::fs::File::options().write(true).open(folder.join(n)).unwrap().set_modified(old).unwrap();
    }
    std::fs::write(folder.join("mine.txt"), "").unwrap();
    clear(&folder, &used(&["2.png"]));
    let left: Vec<&str> = all.iter().map(String::as_str).filter(|n| there(n)).collect();
    assert_eq!((left, there("mine.txt")), (vec!["2.png", "8.png"], true));
    assert_eq!(keep(&first, &folder).unwrap(), "9.png");
    std::fs::remove_dir_all(&folder).unwrap();
}
