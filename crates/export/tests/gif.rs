//! X2. GIFs, read with other programs' code: what is in them, and when.

use std::path::Path;
use swoomo_export::{GifQuality, GifSettings, Look, Movie, estimate_gif, export_gif};
use swoomo_media::{Codec, Image, JpegEncoder, MkvWriter, Packet};
use swoomo_project::{Backend, Edit, Item, Kind, Project, Recording, Section, Source, SourceKind, State};
use swoomo_render::{Format, Renderer};

const S: i64 = 1_000_000_000;

/// A grey picture with a blue square that moves to the right, and a magenta one
/// in a corner from second 1 to 2.
fn project(dir: &Path, seconds: i64) -> Project {
    let (w, h) = (640, 360);
    let p = Project::create(dir, "Gif").unwrap();
    let mut rec = Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None }, 0);
    rec.state = State::Finished;
    rec.sections.push(Section { start_ns: 0, end_ns: Some(seconds * S), width: w, height: h, screen: "a.mkv".into(), microphone: None, system: None, camera: None });
    p.save(&rec).unwrap();
    p.event_writer().unwrap().sync().unwrap();
    let mut jpeg = JpegEncoder::new(95).unwrap();
    let mut f = MkvWriter::create(&p.media("a.mkv").unwrap(), Codec::Jpeg, &[], w, h).unwrap();
    for n in 0..seconds * 30 {
        let mut img = Image { data: Vec::with_capacity((w * h * 4) as usize), width: w, height: h };
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let blue = (n * 3 % 560..n * 3 % 560 + 80).contains(&x) && (200..280).contains(&y);
                let secret = (30..60).contains(&n) && (40..140).contains(&x) && (40..100).contains(&y);
                img.data.extend(if blue { [220, 90, 40, 0] } else if secret { [255, 0, 255, 0] } else { [(100 + x / 8) as u8; 4] });
            }
        }
        f.write(&Packet { t: n * S / 30, key: true, data: jpeg.encode(&img.as_picture()).unwrap() }).unwrap();
    }
    f.finish(seconds * S).unwrap();
    p
}

struct Seen {
    size: (usize, usize),
    repeat: gif::Repeat,
    /// When each picture begins, in hundredths of a second, and its pixels.
    pictures: Vec<(u32, Vec<[u8; 4]>)>,
    long: u32,
}

fn read(path: &Path) -> Seen {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    let mut d = options.read_info(std::fs::File::open(path).unwrap()).unwrap();
    let mut screen = gif_dispose::Screen::new_decoder(&d);
    let (mut pictures, mut long) = (vec![], 0);
    while let Some(f) = d.read_next_frame().unwrap() {
        screen.blit_frame(f).unwrap();
        pictures.push((long, screen.pixels_rgba().pixels().map(|p| [p.b, p.g, p.r, p.a]).collect()));
        long += u32::from(f.delay);
    }
    Seen { size: (d.width().into(), d.height().into()), repeat: d.repeat(), pictures, long }
}

fn magenta(p: &[u8; 4]) -> i32 {
    i32::from(p[0].min(p[2])) - i32::from(p[1])
}

#[test]
fn x2_a_gif_shows_what_the_video_shows() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), 3);
    let out = dir.path().join("a.gif");
    let edit = Edit { auto_zoom: false, ..Edit::default() };
    let mut seen = vec![];
    let settings = GifSettings { lines: 180, fps: 20, quality: GifQuality::High, plays: None };
    export_gif(&p, &edit, &settings, &out, |v| { seen.push(v); true }).unwrap();
    assert!(seen.is_sorted() && seen.last() == Some(&1.0));
    let gif = read(&out);
    assert_eq!((gif.size, gif.long), ((320, 180), 300));
    assert!(matches!(gif.repeat, gif::Repeat::Infinite));
    // Every picture is that of its moment.
    let movie = Movie::open(&p).unwrap();
    let look = Look::new(&movie, &edit).unwrap();
    let mut renderer = Renderer::new(320, 180, Format::Bgrx, look.cursors((320, 180))).unwrap();
    let (mut player, mut wanted) = (movie.player(), vec![]);
    let mut worst = 0.0f64;
    for (at, pixels) in &gif.pictures {
        let t = i64::from(*at) * S / 100;
        let scene = look.scene(t, (320, 180));
        let shot = player.show(&look, t, &scene).unwrap();
        renderer.draw(&scene, shot.screen, true, shot.film).unwrap();
        renderer.take(&mut wanted).unwrap();
        assert!(pixels.iter().all(|p| p[3] == 255), "nothing may be see-through");
        let far: i64 = pixels.iter().zip(wanted.as_chunks::<4>().0).map(|(a, b)| (0..3).map(|c| (i64::from(a[c]) - i64::from(b[c])).abs()).sum::<i64>()).sum();
        worst = worst.max(far as f64 / (pixels.len() * 3) as f64);
    }
    println!("{} pictures, {} bytes, the worst is {worst:.2} away", gif.pictures.len(), std::fs::metadata(&out).unwrap().len());
    assert!(gif.pictures.len() >= 55 && worst < 3.0, "{worst}");

    // How often it plays, and with fewer pictures.
    let high = std::fs::metadata(&out).unwrap().len();
    for (plays, repeat) in [(Some(1), 0), (Some(3), 2)] {
        export_gif(&p, &edit, &GifSettings { fps: 10, plays, ..GifSettings { lines: 180, ..GifSettings::default() } }, &out, |_| true).unwrap();
        let gif = read(&out);
        assert!(gif.pictures.len() <= 30 && gif.long == 300);
        assert_eq!(match gif.repeat { gif::Repeat::Finite(n) => n, gif::Repeat::Infinite => 99 }, repeat);
        assert!(std::fs::metadata(&out).unwrap().len() < high);
    }
    assert!(export_gif(&p, &edit, &GifSettings { fps: 60, ..settings }, &out, |_| true).is_err());
    // Stopped in the middle, the file from before is still there, and nothing else.
    let was = std::fs::read(&out).unwrap();
    let e = export_gif(&p, &edit, &settings, &out, |v| v < 0.4).unwrap_err();
    assert_eq!((e.to_string(), std::fs::read(&out).unwrap() == was), ("cancelled".into(), true));
    assert_eq!(std::fs::read_dir(p.dir().join(".cache")).unwrap().count(), 0);
}

#[test]
fn x2_a_secret_under_a_mask_is_in_no_gif() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), 3);
    let out = dir.path().join("a.gif");
    let mask = Item { start: S, end: 2 * S, x: 40.0 / 640.0, y: 40.0 / 360.0, width: 100.0 / 640.0, height: 60.0 / 360.0, kind: Kind::Cover, ..Item::default() };
    let most = |items: Vec<Item>| {
        export_gif(&p, &Edit { items, ..Edit::plain() }, &GifSettings { lines: 360, fps: 30, ..GifSettings::default() }, &out, |_| true).unwrap();
        read(&out).pictures.iter().flat_map(|p| &p.1).map(magenta).max().unwrap()
    };
    assert!(most(vec![]) > 150);
    let hidden = most(vec![mask]);
    assert!(hidden < 12, "{hidden}");
}

#[test]
fn x2_the_guess_is_close_to_the_truth() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), 9);
    let movie = Movie::open(&p).unwrap();
    let (edit, settings) = (Edit::plain(), GifSettings { lines: 360, ..GifSettings::default() });
    let guess = estimate_gif(&movie, &edit, &settings, &|| true).unwrap().unwrap();
    let out = dir.path().join("a.gif");
    export_gif(&p, &edit, &settings, &out, |_| true).unwrap();
    let real = std::fs::metadata(&out).unwrap().len();
    println!("guessed {} bytes and {:.1} s, it is {real}", guess.bytes, guess.seconds);
    assert!((0.6..1.6).contains(&(guess.bytes as f64 / real as f64)), "{} for {real}", guess.bytes);
    assert_eq!(estimate_gif(&movie, &edit, &settings, &|| false).unwrap(), None);
}
