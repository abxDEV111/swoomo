//! Both ways of drawing must give the same picture. Without a graphics card,
//! only the processor is tested.

use std::sync::Arc;
use swoomo_media::{Frame, Image, Yuv, bgrx_to_yuv};
use swoomo_render::{Area, CameraAt, Cpu, CursorAt, CursorImage, Format, Gpu, Lens, Light, NoteAt, NoteImage, Ring, Scene, Shadow};

const W: u32 = 640;
const H: u32 = 360;

/// Fine lines and hard edges, which are the hardest to scale the same way.
fn recording(w: u32, h: u32) -> Image {
    let data = (0..h)
        .flat_map(|y| {
            (0..w).flat_map(move |x| {
                let line = if (x / 3 + y / 5) % 2 == 0 { 230 } else { 20 };
                [line, (x * 255 / w) as u8, if x % 7 == 0 { 255 } else { (y * 255 / h) as u8 }, 0]
            })
        })
        .collect();
    Image { data, width: w, height: h }
}

fn cursors() -> Arc<Vec<CursorImage>> {
    let rgba = (0..24 * 24).flat_map(|i| { let (x, y) = (i % 24, i / 24); [255, 200, (x * 10) as u8, if x <= y { 255 } else if x == y + 1 { 120 } else { 0 }] }).collect();
    Arc::new(vec![CursorImage { width: 24, height: 24, hot: (2.0, 1.0), rgba }])
}

fn at_rest(x: f32, y: f32, scale: f32) -> CursorAt {
    CursorAt { image: 0, x, y, scale, alpha: 1.0, trail: (0.0, 0.0) }
}

fn scene() -> Scene {
    Scene {
        background: [[0.95, 0.45, 0.3], [0.3, 0.2, 0.7]],
        wall: None,
        card: Area::new(40.0, 22.5, 560.0, 315.0),
        corner: 14.0,
        inset: 0.0,
        inset_color: [0.1, 0.1, 0.12],
        shadow: Shadow { strength: 0.5, blur: 24.0, down: 8.0 },
        source: Area::new(0.0, 0.0, 800.0, 450.0),
        view: Area::new(0.0, 0.0, W as f32, H as f32),
        dim: 0.0,
        lights: vec![],
        lenses: vec![],
        rings: vec![],
        cursor: Some(at_rest(300.3, 170.8, 1.0)),
        notes: vec![],
        camera: None,
    }
}

/// A magnifying glass at the pointer.
fn lens() -> Lens {
    Lens { x: 300.3, y: 170.8, radius: 50.0, level: 2.0, line: 4.0, rim: 1.0, shadow: Shadow { strength: 0.5, blur: 14.0, down: 5.0 }, alpha: 1.0 }
}

fn zoomed(x: f32, y: f32, by: f32) -> Area {
    Area::new(x, y, W as f32 / by, H as f32 / by)
}

/// A round box near the lower right corner.
fn small() -> CameraAt {
    CameraAt {
        area: Area::new(500.4, 230.7, 110.0, 110.0),
        source: Area::new(0.21875, 0.0, 0.5625, 1.0),
        corner: 55.0,
        shadow: Shadow { strength: 0.6, blur: 18.0, down: 6.0 },
        mirror: false,
        alpha: 1.0,
    }
}

/// A picture with hard and soft edges, `wide` pixels wide and half as high.
fn note(wide: u32) -> NoteAt {
    let rgba = (0..wide * (wide / 2)).flat_map(|i| {
        let (x, y) = (i % wide, i / wide);
        let a = if (x / 5 + y / 7) % 3 == 0 { 0 } else if x % 11 == 0 { 120 } else { 255u32 };
        [a, x * a / wide, if y % 9 == 0 { a } else { 0 }, a].map(|v| v as u8)
    });
    let image = Arc::new(NoteImage { width: wide, height: wide / 2, rgba: rgba.collect() });
    NoteAt { image, area: Area::new(250.0, 140.0, wide as f32, (wide / 2) as f32), alpha: 1.0, above: false, clip: None }
}

fn film<'a>(s: &Scene, face: &'a Image) -> swoomo_render::FilmOf<'a> {
    s.camera.map(|_| (face, true))
}

fn cpu(s: &Scene, r: &Image) -> Image {
    let face = recording(320, 180);
    let mut out = Image { data: vec![], width: W, height: H };
    let mut c = Cpu::new(W, H, Format::Bgrx, cursors()).unwrap();
    c.draw(s, &Frame::Bgrx(r.clone()), true, film(s, &face)).unwrap();
    c.take(&mut out.data).unwrap();
    out
}

fn to_yuv(i: &Image) -> Yuv {
    let mut data = vec![0; Yuv::len(i.width, i.height)];
    let (light, color) = data.split_at_mut((i.width * i.height) as usize);
    bgrx_to_yuv(&i.as_picture(), light, color, &mut vec![]).unwrap();
    Yuv { data, width: i.width, height: i.height }
}

fn to_image(y: &Yuv) -> Image {
    let mut out = Image::default();
    y.to_image(&mut out).unwrap();
    out
}

/// How alike two pictures are. 45 dB and more cannot be told apart.
fn psnr(a: &Image, b: &Image) -> (f64, u8) {
    let (mut sum, mut worst, mut n) = (0f64, 0, 0f64);
    for (a, b) in a.data.as_chunks::<4>().0.iter().zip(b.data.as_chunks::<4>().0) {
        for i in 0..3 {
            let d = a[i].abs_diff(b[i]);
            worst = worst.max(d);
            sum += f64::from(d) * f64::from(d);
            n += 1.0;
        }
    }
    (if sum == 0.0 { 99.0 } else { 10.0 * (255.0 * 255.0 * n / sum).log10() }, worst)
}

fn at(i: &Image, x: u32, y: u32) -> [u8; 3] {
    let p = ((y * i.width + x) * 4) as usize;
    [i.data[p + 2], i.data[p + 1], i.data[p]]
}

#[test]
fn both_ways_of_drawing_match() {
    let r = recording(800, 450);
    let mut cases = vec![("framed", scene())];
    for (name, view) in [("zoomed", zoomed(200.0, 80.0, 2.0)), ("corner", zoomed(0.0, 0.0, 3.3)), ("between", zoomed(101.37, 55.21, 1.137))] {
        cases.push((name, Scene { view, ..scene() }));
    }
    cases.push(("inset", Scene { inset: 12.5, view: zoomed(10.0, 5.0, 1.5), ..scene() }));
    cases.push(("part", Scene { source: Area::new(100.0, 60.0, 320.0, 180.0), ..scene() }));
    cases.push(("big cursor", Scene { cursor: Some(at_rest(600.0, 340.0, 3.7)), ..scene() }));
    cases.push(("full", Scene { card: Area::new(0.0, 0.0, W as f32, H as f32), corner: 0.0, shadow: Shadow::default(), cursor: None, ..scene() }));
    let blurred = CursorAt { alpha: 0.6, trail: (60.0, -23.0), ..at_rest(320.0, 180.0, 1.4) };
    let wall = |w: u32, h: u32| {
        let rgba = (0..h).flat_map(|y| (0..w).flat_map(move |x| [(x * 255 / w) as u8, (y * 255 / h) as u8, if (x / 9 + y / 7) % 2 == 0 { 200 } else { 60 }, 255])).collect();
        Some(Arc::new(NoteImage { width: w, height: h, rgba }))
    };
    cases.push(("wall", Scene { wall: wall(W, H), ..scene() }));
    cases.push(("wall in a zoom", Scene { wall: wall(W, H), view: zoomed(3.0, 5.0, 1.3), ..scene() }));
    cases.push(("small wall", Scene { wall: wall(200, 90), ..scene() }));
    cases.push(("fast cursor", Scene { cursor: Some(blurred), view: zoomed(200.0, 80.0, 2.0), ..scene() }));
    let ring = |radius, width, alpha| Ring { x: 305.0, y: 171.5, radius, width, color: [1.0, 0.48, 0.27], alpha };
    cases.push(("clicks", Scene { rings: vec![ring(30.0, 60.0, 0.3), ring(24.0, 3.5, 0.9), ring(400.0, 9.0, 0.7)], view: zoomed(100.0, 50.0, 1.5), ..scene() }));
    // E10. A round box, one that is still coming in, and one past the edge.
    let light = |area, corner, soft| Light { area, corner, soft, part: 1.0, edge: (2.0, 0.9) };
    let one = light(Area::new(210.3, 90.8, 160.0, 70.5), 14.0, 4.0);
    let more = vec![one, Light { part: 0.4, edge: (0.0, 0.0), ..light(Area::new(300.0, 120.0, 90.0, 90.0), 45.0, 60.0) }, light(Area::new(560.0, 280.0, 120.0, 90.0), 0.0, 0.0)];
    cases.push(("highlight", Scene { dim: 0.6, lights: vec![one], ..scene() }));
    cases.push(("highlights in a zoom", Scene { dim: 0.85, lights: more, view: zoomed(180.0, 70.0, 1.9), ..scene() }));
    // Z5. Its middle on the edge of the recording shows what lies behind it, too.
    let bare = Lens { line: 0.0, rim: 0.0, shadow: Shadow::default(), ..lens() };
    let far = Lens { x: 80.0, y: 60.0, radius: 90.0, level: 5.0, alpha: 0.45, ..lens() };
    let edge = Lens { x: 598.0, y: 335.0, radius: 61.3, level: 1.4, ..lens() };
    cases.push(("glass", Scene { lenses: vec![lens()], ..scene() }));
    cases.push(("glass over a highlight in a zoom", Scene { dim: 0.6, lights: vec![one], lenses: vec![lens()], view: zoomed(180.0, 70.0, 1.9), ..scene() }));
    cases.push(("four glasses", Scene { wall: wall(W, H), lenses: vec![far, edge, bare, Lens { x: 340.0, level: 1.0, ..lens() }], ..scene() }));
    cases.push(("glass over a part", Scene { source: Area::new(100.0, 60.0, 320.0, 180.0), inset: 12.5, lenses: vec![Lens { x: 590.0, ..lens() }], ..scene() }));
    cases.push(("glass in a small picture", Scene { card: Area::new(200.0, 120.0, 80.0, 45.0), lenses: vec![Lens { x: 240.0, y: 140.0, level: 1.5, ..lens() }], ..scene() }));
    cases.push(("glasses that nobody sees", Scene { lenses: vec![Lens { x: -500.0, ..lens() }, Lens { y: 900.0, ..lens() }], ..scene() }));
    // L5, L6. The four views, and moments between them.
    let whole = CameraAt { area: Area::new(0.0, 0.0, W as f32, H as f32), source: Area::new(0.0, 0.0, 1.0, 1.0), corner: 0.0, shadow: Shadow::default(), ..small() };
    let face = recording(320, 180);
    for (name, c) in [
        ("small box", small()),
        ("mirrored", CameraAt { mirror: true, source: Area::new(0.1, 0.2, 0.5, 0.6), ..small() }),
        ("full camera", whole),
        ("split", CameraAt { area: Area::new(420.0, 40.5, 180.0, 279.0), source: Area::new(0.32, 0.0, 0.363, 1.0), corner: 14.0, ..small() }),
        ("growing", CameraAt { area: Area::new(215.3, 101.9, 401.7, 240.2), corner: 31.0, alpha: 0.63, ..small() }),
        ("past the edge", CameraAt { area: Area::new(-40.0, 300.0, 130.0, 130.0), ..small() }),
    ] {
        cases.push((name, Scene { camera: Some(c), view: zoomed(200.0, 80.0, 1.6), ..scene() }));
    }
    // E18, E19. In its own size, between pixels, larger, much smaller, fading,
    // cut off, past the edge, and above the camera.
    let at = |x, y, by: f32| NoteAt { area: Area::new(x, y, 120.0 * by, 60.0 * by), ..note(120) };
    let clip = Some((Area::new(270.5, 120.0, 50.0, 300.0), 12.0));
    for (name, notes) in [
        ("text", vec![note(120)]),
        ("text between pixels", vec![at(250.37, 140.81, 1.0)]),
        ("large and small texts", vec![at(20.2, 11.0, 2.7), at(300.3, 170.0, 0.55), at(100.0, 300.0, 0.13)]),
        ("texts one over the other", vec![note(120), NoteAt { alpha: 0.4, ..at(270.0, 150.5, 1.3) }, NoteAt { clip, ..at(260.0, 200.5, 0.9) }]),
        ("texts at the edges", vec![at(-60.0, -20.0, 1.0), NoteAt { above: true, ..at(560.0, 320.0, 1.5) }, at(700.0, 20.0, 1.0)]),
    ] {
        let rings = vec![ring(30.0, 60.0, 0.3), ring(24.0, 3.5, 0.9)];
        cases.push((name, Scene { notes, rings, camera: Some(small()), view: zoomed(20.0, 10.0, 1.2), ..scene() }));
    }
    let mut gpu = match Gpu::new(W, H, Format::Bgrx, cursors()) {
        Ok(g) => g,
        Err(e) => return println!("no graphics card here: {e:#}"),
    };
    println!("{}", gpu.name());
    for (name, s) in cases {
        let mut out = Image { data: vec![], width: W, height: H };
        gpu.draw(&s, &Frame::Bgrx(r.clone()), true, film(&s, &face)).unwrap();
        gpu.take(&mut out.data).unwrap();
        let (db, worst) = psnr(&out, &cpu(&s, &r));
        println!("{name}: {db:.1} dB, largest difference {worst} of 255");
        assert!(db >= 45.0 && worst <= 6, "{name}: {db:.1} dB, {worst}");
    }
}

#[test]
fn both_ways_match_in_the_format_of_videos() {
    let r = Frame::Yuv(to_yuv(&recording(800, 450)));
    let (s, close) = (scene(), Scene { view: zoomed(200.0, 80.0, 2.0), ..scene() });
    let draw = |draw: &mut dyn FnMut(&Scene, bool) -> Vec<u8>| [draw(&s, true), draw(&close, false)].map(|data| Yuv { data, width: W, height: H });
    let mut c = Cpu::new(W, H, Format::Yuv, cursors()).unwrap();
    let on_cpu = draw(&mut |s, changed| {
        let mut out = vec![];
        c.draw(s, &r, changed, None).unwrap();
        c.take(&mut out).unwrap();
        out
    });
    // The colours survive: the same scene drawn without the video's format.
    let plain = cpu(&s, &to_image(&to_yuv(&recording(800, 450))));
    assert_eq!(on_cpu[0].data, to_yuv(&plain).data);
    let mut g = match Gpu::new(W, H, Format::Yuv, cursors()) {
        Ok(g) => g,
        Err(e) => return println!("no graphics card here: {e:#}"),
    };
    let on_gpu = draw(&mut |s, changed| {
        let mut out = vec![];
        g.draw(s, &r, changed, None).unwrap();
        g.take(&mut out).unwrap();
        out
    });
    for (a, b) in on_gpu.iter().zip(&on_cpu) {
        let (db, worst) = psnr(&to_image(a), &to_image(b));
        let most = a.data.iter().zip(&b.data).map(|(a, b)| a.abs_diff(*b)).max();
        println!("{db:.1} dB, largest difference {worst} of 255, {most:?} in the file");
        assert!(db >= 45.0 && most <= Some(3), "{db:.1} dB, {most:?}");
    }
}

#[test]
fn a_recording_in_full_size_is_copied_exactly() {
    let r = recording(W, H);
    let whole = Area::new(0.0, 0.0, W as f32, H as f32);
    let s = Scene { card: whole, source: whole, corner: 0.0, shadow: Shadow::default(), cursor: None, ..scene() };
    assert_eq!(psnr(&cpu(&s, &r), &r).1, 0);
    // An area at its own size, from the middle of a larger screen.
    let r = recording(800, 450);
    let out = cpu(&Scene { source: Area::new(100.0, 50.0, W as f32, H as f32), ..s }, &r);
    assert_eq!((at(&out, 0, 0), at(&out, 639, 359)), (at(&r, 100, 50), at(&r, 739, 409)));
}

#[test]
fn nothing_outside_the_chosen_area_shows() {
    // Black, with white all around the chosen part.
    let mut r = Image { data: vec![255; 800 * 450 * 4], width: 800, height: 450 };
    for y in 60..240 {
        for x in 100..420 {
            r.data[(y * 800 + x) * 4..][..4].fill(0);
        }
    }
    let whole = Area::new(0.0, 0.0, W as f32, H as f32);
    let s = Scene { card: whole, source: Area::new(100.0, 60.0, 320.0, 180.0), corner: 0.0, shadow: Shadow::default(), cursor: None, ..scene() };
    assert!(cpu(&s, &r).data.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3]));
}

#[test]
fn z7_c4_c8_blur_fading_and_clicks_look_right() {
    let grey = Image { data: [100, 100, 100, 0].repeat(800 * 450), width: 800, height: 450 };
    let plain = Scene { cursor: None, ..scene() };
    let empty = cpu(&plain, &grey);
    let sum = |i: &Image| i.data.iter().zip(&empty.data).map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>() as f64;
    let with = |c: CursorAt| cpu(&Scene { cursor: Some(c), ..scene() }, &grey);
    let still = with(at_rest(300.0, 170.0, 1.0));
    // Blur spreads the pointer out but takes nothing away.
    let fast = with(CursorAt { trail: (40.0, 0.0), ..at_rest(300.0, 170.0, 1.0) });
    assert!((sum(&fast) / sum(&still) - 1.0).abs() < 0.08, "{} {}", sum(&fast), sum(&still));
    assert_ne!(at(&fast, 282, 175), at(&empty, 282, 175), "behind it");
    assert_eq!(at(&still, 282, 175), at(&empty, 282, 175));
    let half = with(CursorAt { alpha: 0.5, ..at_rest(300.0, 170.0, 1.0) });
    assert!((sum(&half) / sum(&still) - 0.5).abs() < 0.03);
    assert_eq!(with(CursorAt { alpha: 0.0, ..at_rest(300.0, 170.0, 1.0) }).data, empty.data);
    // A ring is empty inside, a dot is not.
    let ring = |width| cpu(&Scene { rings: vec![Ring { x: 300.0, y: 170.0, radius: 20.0, width, color: [1.0, 0.0, 0.0], alpha: 1.0 }], ..plain.clone() }, &grey);
    assert_eq!([at(&ring(4.0), 318, 170), at(&ring(4.0), 300, 170), at(&ring(40.0), 300, 170)], [[255, 0, 0], at(&empty, 300, 170), [255, 0, 0]]);
    assert_eq!(at(&ring(40.0), 322, 170), at(&empty, 322, 170));
}

#[test]
fn e10_the_light_leaves_its_part_as_it_is_and_only_darkens_the_recording() {
    let grey = Image { data: [100, 100, 100, 0].repeat(800 * 450), width: 800, height: 450 };
    let plain = Scene { cursor: None, ..scene() };
    let empty = cpu(&plain, &grey);
    let light = Light { area: Area::new(200.0, 100.0, 100.0, 80.0), corner: 10.0, soft: 4.0, part: 1.0, edge: (0.0, 0.0) };
    let with = |dim, lights: Vec<Light>| cpu(&Scene { dim, lights, ..plain.clone() }, &grey);
    let a = with(0.6, vec![light]);
    assert_eq!([at(&a, 250, 140), at(&a, 206, 140), at(&a, 100, 140)], [[100; 3], [100; 3], [40; 3]]);
    // The background stays as it is.
    assert_eq!([at(&a, 20, 100), at(&a, 630, 350)], [at(&empty, 20, 100), at(&empty, 630, 350)]);
    // Two lights: neither darkens the other.
    let b = with(0.6, vec![light, Light { area: Area::new(400.0, 100.0, 50.0, 50.0), ..light }]);
    assert_eq!([at(&b, 250, 140), at(&b, 425, 125), at(&b, 350, 140)], [[100; 3], [100; 3], [40; 3]]);
    let line = with(0.6, vec![Light { edge: (4.0, 1.0), ..light }]);
    assert_eq!([at(&line, 200, 140), at(&line, 250, 140), at(&line, 190, 140)], [[255; 3], [100; 3], [40; 3]]);
    assert_eq!(with(0.0, vec![light]).data, empty.data);
}

#[test]
fn z5_the_glass_makes_its_middle_larger_and_nothing_else() {
    // Red up to the middle of the glass, then blue, with a green line 10 to 14
    // pixels to the right of it.
    let whole = Area::new(0.0, 0.0, W as f32, H as f32);
    let color = |x: u32| if x < 300 { [0, 0, 255, 0] } else if (310..314).contains(&x) { [0, 255, 0, 0] } else { [255, 0, 0, 0] };
    let r = Image { data: (0..W * H).flat_map(|i| color(i % W)).collect(), width: W, height: H };
    let s = Scene { card: whole, source: whole, corner: 0.0, shadow: Shadow::default(), cursor: None, ..scene() };
    let glass = Lens { x: 300.0, y: 170.0, radius: 60.0, level: 3.0, line: 0.0, rim: 0.0, shadow: Shadow::default(), alpha: 1.0 };
    let with = |l: Lens| cpu(&Scene { lenses: vec![l], ..s.clone() }, &r);
    let (red, green, blue) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
    let a = with(glass);
    assert_eq!([at(&a, 296, 170), at(&a, 304, 170), at(&a, 336, 170), at(&a, 312, 170), at(&a, 355, 170)], [red, blue, green, blue, blue]);
    // Around it, everything is as it was.
    for (x, y) in [(238, 170), (312, 108), (312, 232), (362, 170), (344, 126)] {
        assert_eq!(at(&a, x, y), at(&r, x, y), "{x} {y}");
    }
    let half = with(Lens { alpha: 0.5, ..glass });
    assert_eq!([at(&half, 336, 170), at(&half, 312, 170)], [[0, 128, 128]; 2]);
    let line = with(Lens { line: 5.0, ..glass });
    assert_eq!([at(&line, 242, 170), at(&line, 248, 170), at(&line, 238, 170)], [[255; 3], red, red]);
    let shade = with(Lens { shadow: Shadow { strength: 0.5, blur: 10.0, down: 0.0 }, ..glass });
    assert!(at(&shade, 238, 170)[0] < 210 && at(&shade, 226, 170) == red && at(&shade, 296, 170) == red);
    // The highlight does not make the glass dark, and has no line in it.
    let light = Light { area: Area::new(400.0, 20.0, 50.0, 50.0), corner: 0.0, soft: 0.0, part: 1.0, edge: (4.0, 1.0) };
    let dark = cpu(&Scene { dim: 0.6, lights: vec![light], lenses: vec![glass], ..s.clone() }, &r);
    assert_eq!([at(&dark, 296, 170), at(&dark, 200, 170)], [red, [102, 0, 0]]);
    // At the edge of the recording, it shows the background larger as well.
    let small = Scene { cursor: None, background: [[0.0; 3]; 2], shadow: Shadow::default(), corner: 0.0, lenses: vec![Lens { x: 40.0, ..glass }], ..scene() };
    let out = cpu(&small, &r);
    assert_eq!([at(&out, 36, 170), at(&out, 44, 170)], [[0; 3], red]);
}

#[test]
fn e18_a_text_at_rest_is_copied_exactly_and_lies_in_the_right_layer() {
    let grey = Image { data: [100, 100, 100, 0].repeat(800 * 450), width: 800, height: 450 };
    let solid = |color: [u8; 4], x: f32, above| NoteAt { image: Arc::new(NoteImage { width: 40, height: 40, rgba: color.repeat(1600) }), area: Area::new(x, 150.0, 40.0, 40.0), alpha: 1.0, above, clip: None };
    let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
    // A click lies above the first one and below the second.
    let ring = Ring { x: 220.0, y: 170.0, radius: 10.0, width: 20.0, color: [1.0; 3], alpha: 1.0 };
    let s = Scene { cursor: None, rings: vec![ring, Ring { x: 320.0, ..ring }], notes: vec![solid(blue, 300.0, true), solid(red, 200.0, false)], ..scene() };
    let (plain, out) = (cpu(&Scene { notes: vec![], ..s.clone() }, &grey), cpu(&s, &grey));
    assert_eq!([at(&out, 200, 150), at(&out, 239, 189), at(&out, 220, 170)], [[255, 0, 0], [255, 0, 0], [255; 3]]);
    assert_eq!([at(&out, 300, 150), at(&out, 339, 189), at(&out, 320, 170)], [[0, 0, 255]; 3]);
    for (x, y) in [(199, 160), (240, 160), (220, 149), (220, 190)] {
        assert_eq!(at(&out, x, y), at(&plain, x, y));
    }
    // Scaled down, nothing is lost: half of it is half as bright.
    let half = NoteAt { image: Arc::new(NoteImage { width: 40, height: 40, rgba: (0..1600).flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0; 4] }).collect() }), area: Area::new(200.0, 150.0, 20.0, 20.0), ..solid(red, 0.0, false) };
    let out = cpu(&Scene { cursor: None, notes: vec![half], ..scene() }, &grey);
    assert_eq!(at(&out, 210, 160), [178; 3]);
}

#[test]
fn impossible_scenes_are_refused() {
    let r = Frame::Bgrx(recording(800, 450));
    let mut c = Cpu::new(W, H, Format::Bgrx, cursors()).unwrap();
    let bad = [
        Scene { view: Area::new(0.0, 0.0, 0.0, 10.0), ..scene() },
        Scene { card: Area::new(f32::NAN, 0.0, 10.0, 10.0), ..scene() },
        Scene { lights: vec![Light { area: Area::new(0.0, f32::NAN, 5.0, 5.0), corner: 0.0, soft: 0.0, part: 1.0, edge: (0.0, 0.0) }], ..scene() },
        Scene { lenses: vec![Lens { level: 0.5, ..lens() }], ..scene() },
        Scene { lenses: vec![Lens { radius: f32::NAN, ..lens() }], ..scene() },
        Scene { notes: vec![NoteAt { area: Area::new(0.0, 0.0, f32::NAN, 5.0), ..note(20) }], ..scene() },
        Scene { notes: vec![NoteAt { image: Arc::new(NoteImage { width: 9, height: 9, rgba: vec![0; 7] }), ..note(20) }], ..scene() },
        Scene { wall: Some(Arc::new(NoteImage { width: 9, height: 9, rgba: vec![0; 7] })), ..scene() },
        Scene { cursor: Some(CursorAt { image: 5, ..at_rest(0.0, 0.0, 1.0) }), ..scene() },
    ];
    for s in bad {
        assert!(c.draw(&s, &r, true, Some((&recording(64, 36), true))).is_err());
    }
    assert!(c.draw(&scene(), &Frame::Bgrx(Image { data: vec![], width: 800, height: 450 }), true, None).is_err());
    assert!(c.draw(&scene(), &Frame::Yuv(Yuv { data: vec![0; 10], width: 800, height: 450 }), true, None).is_err());
    assert!(Cpu::new(0, 10, Format::Bgrx, cursors()).is_err());
    assert!(Cpu::new(21, 10, Format::Yuv, cursors()).is_err());
}

/// The editor's window draws straight into a picture on its own card. That
/// must look like an exported frame.
#[test]
fn the_window_shows_what_is_exported() {
    let mut d = wgpu::InstanceDescriptor::new_without_display_handle();
    d.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let instance = wgpu::Instance::new(d);
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else { return println!("no graphics card") };
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return println!("no graphics card");
    }
    let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() })).unwrap();
    let mut g = Gpu::with(device.clone(), queue.clone(), "test".into(), W, H, Format::Bgrx, Arc::default()).unwrap();
    // As when another cursor style is chosen.
    g.set_cursors(cursors());
    let (frame, s, face) = (Frame::Yuv(to_yuv(&recording(800, 450))), Scene { camera: Some(small()), notes: vec![note(200), NoteAt { above: true, ..note(100) }], ..scene() }, recording(320, 180));
    let screen = g.screen();
    g.show(&s, &frame, true, Some((&face, true)), &screen.create_view(&Default::default())).unwrap();
    let mut exported = Image { data: vec![], width: W, height: H };
    g.draw(&s, &frame, false, Some((&face, false))).unwrap();
    g.take(&mut exported.data).unwrap();

    let row = (W * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let usage = wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ;
    let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * H), usage, mapped_at_creation: false });
    let mut work = device.create_command_encoder(&Default::default());
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None };
    work.copy_texture_to_buffer(screen.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, screen.size());
    queue.submit([work.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    // Red comes first on the screen, blue in the file.
    let shown = mapped.chunks_exact(row as usize).flat_map(|r| r[..W as usize * 4].as_chunks::<4>().0).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    let (db, worst) = psnr(&exported, &Image { data: shown, width: W, height: H });
    println!("the window and the export match at {db:.1} dB, at most {worst} apart");
    assert!(worst == 0, "{db}");
}

#[test]
fn l6_the_camera_box_shows_the_right_part_and_nothing_else() {
    let grey = Image { data: [100, 100, 100, 0].repeat(800 * 450), width: 800, height: 450 };
    // Red on the left half, blue on the right.
    let face = Image { data: (0..320 * 180).flat_map(|i| if i % 320 < 160 { [0, 0, 255, 0] } else { [255, 0, 0, 0] }).collect(), width: 320, height: 180 };
    let plain = Scene { cursor: None, ..scene() };
    let with = |c: CameraAt| {
        let mut out = Image { data: vec![], width: W, height: H };
        let mut p = Cpu::new(W, H, Format::Bgrx, cursors()).unwrap();
        p.draw(&Scene { camera: Some(c), ..plain.clone() }, &Frame::Bgrx(grey.clone()), true, Some((&face, true))).unwrap();
        p.take(&mut out.data).unwrap();
        out
    };
    let (red, blue, empty) = ([255, 0, 0], [0, 0, 255], cpu(&plain, &grey));
    let c = CameraAt { area: Area::new(400.0, 200.0, 100.0, 100.0), corner: 50.0, shadow: Shadow::default(), ..small() };
    let a = with(c);
    assert_eq!([at(&a, 420, 250), at(&a, 480, 250)], [red, blue]);
    // Outside the circle, but inside the square around it.
    assert_eq!(at(&a, 404, 204), at(&empty, 404, 204));
    let m = with(CameraAt { mirror: true, ..c });
    assert_eq!([at(&m, 420, 250), at(&m, 480, 250)], [blue, red]);
    // Only the left quarter of the camera's picture.
    let left = with(CameraAt { source: Area::new(0.0, 0.0, 0.25, 0.5), ..c });
    assert_eq!([at(&left, 420, 250), at(&left, 480, 250)], [red, red]);
    let half = at(&with(CameraAt { alpha: 0.5, ..c }), 420, 250);
    assert!(half[0].abs_diff(178) < 2 && half[1].abs_diff(50) < 2, "{half:?}");
    let shaded = with(CameraAt { shadow: Shadow { strength: 0.8, blur: 20.0, down: 5.0 }, ..c });
    // 1.5 pixels past the shadow's edge: 0.8 * s * s * (3 - 2 s) with s = 0.4625, so 0.355 darker.
    let (dark, before) = (at(&shaded, 450, 306)[0], at(&empty, 450, 306)[0]);
    assert!(dark.abs_diff((f32::from(before) * 0.645).round() as u8) < 2, "{dark} of {before}");
    assert_eq!(at(&shaded, 450, 340), at(&empty, 450, 340));
    // Without a picture there is no box.
    assert_eq!(c.rows(), 100);
}
