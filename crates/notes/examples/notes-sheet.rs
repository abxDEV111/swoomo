//! Draws every kind of text and shape on one picture, to look at:
//! `cargo run --release -p swoomo-notes --example notes-sheet -- out.png`

use swoomo_notes::{Painter, Scale};
use swoomo_project::{Note, NoteKind, TextStyle};
use tiny_skia::{Color, Pixmap, PixmapPaint, PixmapRef, Transform};

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or("notes.png".into());
    let start = std::time::Instant::now();
    let mut painter = Painter::new(".".into());
    println!("fonts: {} families in {:?}", painter.names().len(), start.elapsed());
    let mut page = Pixmap::new(1920, 1080).unwrap();
    page.fill(Color::from_rgba8(150, 175, 190, 255));
    let mut put = |n: Note, x: f32, y: f32, letters: Option<usize>| {
        let scale = Scale { unit: (1920.0, 1080.0), pixels: 1.0, part: (x.fract(), y.fract()), level: 1.0, tight: false };
        let start = std::time::Instant::now();
        let known = painter.letters(&n, scale.unit);
        let Some(d) = painter.draw(&n, &scale, letters) else { return println!("nothing for {:?}", n.kind) };
        println!("{:?} {:?} {}×{} {known:?} {:?}", n.kind, n.words, d.width, d.height, start.elapsed());
        let p = PixmapRef::from_bytes(&d.rgba, d.width, d.height).unwrap();
        page.draw_pixmap(x.floor() as i32 + d.left, y.floor() as i32 + d.top, p, &PixmapPaint::default(), Transform::identity(), None);
    };
    let text = |words: &str, style: TextStyle| Note { words: words.into(), style, color: style.color(), ..Note::new(NoteKind::Text, 16.0 / 9.0) };
    for (i, words) in ["Press Publish", "Нажмите «Готово»", "点击发布按钮", "اضغط على نشر 123", "Done! 🎉 👍🏽", "Zażółć ăâșț Ωμέγα"].iter().enumerate() {
        for (j, style) in [TextStyle::Label, TextStyle::Plain, TextStyle::Accent, TextStyle::Title].into_iter().enumerate() {
            put(text(words, style), 240.0 + 470.0 * j as f32, 60.0 + 95.0 * i as f32, None);
        }
    }
    put(Note { width: 0.2, ..text("A long text breaks where its box ends, and every line has its middle in the middle.", TextStyle::Label) }, 240.0, 720.0, None);
    put(Note { color: [28, 29, 37], ..text("Dark letters", TextStyle::Label) }, 640.0, 650.0, None);
    put(Note { color: [255, 201, 63], ..text("Bright field", TextStyle::Accent) }, 640.0, 740.0, None);
    put(Note { font: "DejaVu Serif".into(), ..text("Another font", TextStyle::Label) }, 640.0, 830.0, None);
    put(text("اضغط على نشر", TextStyle::Label), 640.0, 920.0, Some(6));
    put(text("Typed letters", TextStyle::Label), 640.0, 1010.0, Some(6));
    let shape = |kind| Note::new(kind, 16.0 / 9.0);
    put(shape(NoteKind::Arrow), 1050.0, 720.0, None);
    put(Note { bend: 0.0, width: -0.1, ..shape(NoteKind::Arrow) }, 1050.0, 920.0, None);
    put(Note { width: 0.1, ..shape(NoteKind::Line) }, 1050.0, 1040.0, None);
    put(Note { width: 0.12, height: 0.12, fill: 0.25, ..shape(NoteKind::Box) }, 1330.0, 700.0, None);
    put(Note { width: 0.12, height: 0.12, ..shape(NoteKind::Circle) }, 1330.0, 860.0, None);
    for (i, number) in [1, 2, 12, 345].into_iter().enumerate() {
        put(Note { number, color: if i == 1 { [255, 201, 63] } else { Note::ACCENT }, ..shape(NoteKind::Number) }, 1240.0 + 110.0 * i as f32, 1010.0, None);
    }
    let wave = (0..40).map(|i| (i as f32 / 39.0, 0.5 + 0.45 * (i as f32 / 4.0).sin())).collect();
    put(Note { width: 0.15, height: 0.15, strokes: vec![wave, vec![(0.5, 0.95)]], ..shape(NoteKind::Drawing) }, 1680.0, 780.0, None);
    image::RgbaImage::from_raw(1920, 1080, page.take()).unwrap().save(&out)?;
    Ok(())
}
