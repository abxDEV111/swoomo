use std::path::{Path, PathBuf};
use std::io::Read;
use std::ops::Range;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_capture::{Fake, read_marker};
use swoomo_cursors::{Shape, Style, draw};
use swoomo_export::{Glance, Look, Mixer, Movie, Quality, Settings, Small, Sounds, Wave, in_video};
use swoomo_motion::Smoothing;
use swoomo_media::{Codec, H264Encoder, H264Settings, Image, JpegEncoder, MkvReader, MkvWriter, Packet};
use swoomo_project::{Backend, BoxShape, CameraLook, CameraPart, ClickEffect, ClickSource, Clip, Comes, Crop, Cuts, Effect, Edit, Event, Form, Item, KeyLook, KeyPlace, KeyStyle, Kind, Motion, Note, NoteKind, Project, Recording, Rect, Row, Rows, Section, Source, SourceKind, State, TextStyle, Title, Track, View, ZoomPart};
use swoomo_render::{Cpu, Format, Renderer};
use swoomo_recorder::{DEFAULT_MAX_FILE, DEFAULT_MIN_FREE, Options, Recorder, Sound};

const FPS: i64 = 60;

/// The recording as it is.
fn export(p: &Project, out: &Path, progress: impl FnMut(f64) -> bool) -> anyhow::Result<()> {
    swoomo_export::export(p, &Edit::plain(), &Settings::plain(), out, progress)
}

/// An export uses every core, which would slow down a recording beside it.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Plays a video with FFmpeg, not with our own code: every picture, and the
/// sound as stereo.
fn play(mp4: &Path, dir: &Path) -> (Vec<u8>, Vec<i16>) {
    let ffmpeg: PathBuf = [env!("CARGO_MANIFEST_DIR"), "../../.deps/sw/bin/ffmpeg"].iter().collect();
    let (raw, wav) = (dir.join("v.raw"), dir.join("a.wav"));
    let run = |args: &[&str], out: &Path| {
        let o = Command::new(&ffmpeg).args(["-nostdin", "-loglevel", "error", "-y", "-i"]).arg(mp4).args(args).arg(out).output().unwrap();
        assert!(o.status.success() && o.stderr.is_empty(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    // `passthrough` neither drops nor repeats pictures to fix times.
    run(&["-map", "0:v", "-fps_mode", "passthrough", "-pix_fmt", "bgra", "-f", "rawvideo"], &raw);
    // Without FFmpeg's name in the header, our reader takes the file.
    run(&["-map", "0:a", "-map_metadata", "-1", "-fflags", "+bitexact"], &wav);
    let mut w = WavReader::open(&wav).unwrap();
    assert_eq!((w.channels, w.rate), (2, RATE));
    let mut sound = vec![0; w.samples as usize * 2];
    let n = w.read(&mut sound).unwrap();
    sound.truncate(n);
    (std::fs::read(raw).unwrap(), sound)
}

/// Plays a video and gives its pictures one by one, with their number.
/// Returns how many there were.
fn each_picture(mp4: &Path, size: (usize, usize), mut see: impl FnMut(usize, &[u8])) -> usize {
    let ffmpeg: PathBuf = [env!("CARGO_MANIFEST_DIR"), "../../.deps/sw/bin/ffmpeg"].iter().collect();
    let mut c = Command::new(ffmpeg)
        .args(["-nostdin", "-loglevel", "error", "-i"])
        .arg(mp4)
        .args(["-map", "0:v", "-fps_mode", "passthrough", "-pix_fmt", "bgra", "-f", "rawvideo", "pipe:1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = c.stdout.take().unwrap();
    let bytes = size.0 * size.1 * 4;
    let (mut frame, mut count) = (vec![], 0);
    let rest = loop {
        frame.clear();
        let got = (&mut out).take(bytes as u64).read_to_end(&mut frame).unwrap();
        if got < bytes {
            break got;
        }
        see(count, &frame);
        count += 1;
    };
    assert!(c.wait().unwrap().success());
    assert_eq!(rest, 0, "the video has another size");
    count
}

fn source(crop: Option<Rect>) -> Source {
    Source { kind: SourceKind::Screen, name: "Fake".into(), crop }
}

fn record(dir: &Path, fake: Fake, crop: Option<Rect>, parts: &[u64]) -> Project {
    record_with(dir, fake, crop, parts, None)
}

fn record_with(dir: &Path, fake: Fake, crop: Option<Rect>, parts: &[u64], camera: Option<swoomo_recorder::Camera>) -> Project {
    record_all(dir, fake, crop, parts, camera, None)
}

fn record_all(dir: &Path, fake: Fake, crop: Option<Rect>, parts: &[u64], camera: Option<swoomo_recorder::Camera>, keys: Option<swoomo_recorder::Keys>) -> Project {
    let r = Recorder::arm(Options {
        parent: dir.to_owned(),
        name: "Test".into(),
        capture: Box::new(fake),
        backend: Backend::Fake,
        source: source(crop),
        microphone: Some(Sound::Fake { fast_ppm: 0 }),
        system: None,
        camera,
        keys,
        min_free: DEFAULT_MIN_FREE,
        max_file: DEFAULT_MAX_FILE,
    })
    .unwrap();
    for (i, ms) in parts.iter().enumerate() {
        if i > 0 {
            r.pause();
            std::thread::sleep(Duration::from_millis(300));
        }
        r.begin();
        std::thread::sleep(Duration::from_millis(*ms));
    }
    let p = r.project().clone();
    r.stop().unwrap();
    p
}

/// Top left corner of the white pointer, below the number's blocks.
fn find_pointer(frame: &[u8], w: usize, h: usize) -> Option<(usize, usize)> {
    let mut at = (usize::MAX, usize::MAX);
    let mut count = 0;
    for y in 20..h {
        for x in 0..w {
            if frame[(y * w + x) * 4..][..3].iter().all(|v| *v > 180) {
                at = (at.0.min(x), at.1.min(y));
                count += 1;
            }
        }
    }
    (count > 150).then_some(at)
}

#[test]
fn pauses_are_joined_and_the_pointer_is_where_it_was() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record(dir.path(), Fake::default(), None, &[900, 700, 800]);
    let rec = p.load().unwrap();
    assert_eq!(rec.sections.len(), 3);
    let out = dir.path().join("out.mp4");
    let mut seen = vec![];
    export(&p, &out, |v| {
        seen.push(v);
        true
    })
    .unwrap();
    assert!(seen.is_sorted() && seen[0] == 0.0 && seen[seen.len() - 1] == 1.0);
    assert!(std::fs::read_dir(p.dir().join(".cache")).unwrap().next().is_none(), "unfinished files were left behind");

    let (video, sound) = play(&out, dir.path());
    let length: i64 = rec.sections.iter().map(|s| s.end_ns.unwrap() - s.start_ns).sum();
    let size = 640 * 360 * 4;
    assert_eq!(video.len() as i64 / size, length * FPS / 1_000_000_000);
    let want = length as f64 / 1e9 * f64::from(RATE);
    assert!((sound.len() as f64 / 2.0 - want).abs() < 1100.0, "{} samples, {want:.0} wanted", sound.len() / 2);

    // What each section should show at a time, from the project itself.
    let mut pointers: Vec<(i64, f32, f32)> = vec![];
    for e in p.events().unwrap() {
        if let Event::Cursor { t, x, y, .. } = e {
            pointers.push((t, x, y));
        }
    }
    let (mut worst, mut found) = (0f32, 0);
    let mut start = 0;
    let mut last = None;
    let mut repeats = 0;
    for s in &rec.sections {
        let mut m = MkvReader::open(&p.media(&s.screen).unwrap()).unwrap();
        let mut times = vec![];
        while let Some(k) = m.next_packet().unwrap() {
            times.push(k.t);
        }
        let end = start + s.end_ns.unwrap() - s.start_ns;
        // The number drawn in the section's first picture.
        let mut first = None;
        for n in (0..).skip_while(|n| n * 1_000_000_000 / FPS < start).take_while(|n| n * 1_000_000_000 / FPS < end) {
            let Some(frame) = video.get((n * size) as usize..((n + 1) * size) as usize) else { break };
            let inside = n * 1_000_000_000 / FPS - start;
            let t = s.start_ns + inside;
            let k = pointers.partition_point(|p| p.0 <= t);
            let (Some(a), Some(b)) = (pointers.get(k.wrapping_sub(1)), pointers.get(k)) else { continue };
            // While the pointer covers the number, it cannot be read.
            if a.2 < 25.0 || b.2 < 25.0 {
                continue;
            }
            let shown = read_marker(frame, 640 * 4);
            let i = times.partition_point(|t| *t <= inside + 8_000_000).max(1) as u32 - 1;
            let first = *first.get_or_insert(shown - i);
            assert_eq!(shown, first + i, "frame {n} shows the wrong picture");
            repeats += u32::from(last == Some(shown));
            last = Some(shown);

            // Skip the jump from one edge of the picture to the other.
            if b.0 - a.0 > 40_000_000 || (b.1 - a.1).abs() > 5.0 || b.1 > 620.0 || b.2 > 340.0 || b.2 < a.2 || a.1 < 3.0 {
                continue;
            }
            let part = (t - a.0) as f32 / (b.0 - a.0) as f32;
            let (x, y) = (a.1 + (b.1 - a.1) * part - 2.0, a.2 + (b.2 - a.2) * part - 2.0);
            let (fx, fy) = find_pointer(frame, 640, 360).unwrap_or_else(|| panic!("no pointer in frame {n} at {x} {y}"));
            worst = worst.max((fx as f32 - x).abs()).max((fy as f32 - y).abs());
            found += 1;
        }
        start = end;
    }
    println!("pointer checked in {found} frames, at most {worst:.2} pixels off; {repeats} pictures shown twice");
    assert!(found > 80 && worst < 2.0);
    assert!(repeats <= 4, "{repeats}");
}

#[test]
fn an_area_is_cut_and_a_new_size_is_fitted() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let area = Rect { x: 0, y: 0, width: 400, height: 200 };
    let p = record(dir.path(), Fake::default(), Some(area), &[500]);
    let out = dir.path().join("area.mp4");
    export(&p, &out, |_| true).unwrap();
    let (video, _) = play(&out, dir.path());
    let size = 400 * 200 * 4;
    assert_eq!(video.len() % size, 0);
    // The pointer covers the number at first.
    let numbers: Vec<u32> = video.chunks_exact(size).skip(22).map(|f| read_marker(f, 400 * 4)).collect();
    assert!(numbers.is_sorted() && numbers[numbers.len() - 1] > numbers[0] + 5, "{numbers:?}");

    // A window that grew to twice its size is shown in the first size.
    let fake = Fake { resize: Some((40, 1280, 720)), ..Fake::default() };
    let p = record(dir.path(), fake, None, &[1800]);
    assert_eq!(p.load().unwrap().sections.len(), 2);
    let out = dir.path().join("grown.mp4");
    export(&p, &out, |_| true).unwrap();
    let (video, _) = play(&out, dir.path());
    assert_eq!(video.len() % (640 * 360 * 4), 0);
    // Half as large, the number's blocks are half as large too.
    let last = &video[video.len() - 640 * 360 * 4..];
    let white = |x: usize| last[(4 * 640 + x * 8 + 4) * 4 + 1] > 127;
    let number = (0..24).fold(0u32, |n, bit| n | u32::from(white(bit)) << bit);
    assert!((60..140).contains(&number), "{number}");

    // Cancelling leaves nothing behind.
    let out = dir.path().join("no.mp4");
    let e = export(&p, &out, |v| v < 0.3).unwrap_err();
    assert!(e.to_string().contains("cancelled") && !out.exists());
    assert!(std::fs::read_dir(p.dir().join(".cache")).unwrap().next().is_none());
}

/// Writes camera pictures, 30 a second. `image` gets the time in milliseconds.
fn film(path: &Path, seconds: i64, size: (u32, u32), image: impl Fn(i64) -> Image) {
    let mut jpeg = JpegEncoder::new(90).unwrap();
    let mut f = MkvWriter::create(path, Codec::Jpeg, &[], size.0, size.1).unwrap();
    for n in 0..seconds * 30 {
        let data = jpeg.encode(&image(n * 1000 / 30).as_picture()).unwrap();
        f.write(&Packet { t: n * 1_000_000_000 / 30, key: true, data }).unwrap();
    }
    f.finish(seconds * 1_000_000_000).unwrap();
}

fn views(all: &[(i64, View)]) -> CameraLook {
    CameraLook { parts: all.iter().map(|v| CameraPart::new(v.0 * 1_000_000, v.1)).collect(), ..CameraLook::default() }
}

/// A small generator of our own keeps the tests the same every time.
fn random(mut seed: u64) -> impl FnMut(i64) -> i64 {
    move |most| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as i64 % most.max(1)
    }
}

/// E20. A dark card.
fn card(ms: i64, words: &str) -> Title {
    let usual = Title::default();
    Title { length: ms * 1_000_000, background: ([20, 24, 40], [60, 20, 30]), text: Note { words: words.into(), ..usual.text.clone() }, ..usual }
}

/// Flashes and beeps at the same moments, with a sound card that runs fast.
/// Uncorrected, the last beep would come 150 ms late.
#[test]
fn flash_and_beep_stay_together() {
    let _alone = alone();
    const PPM: f64 = 1000.0;
    const EVERY: i64 = 3_000_000_000;
    const FLASH: i64 = 200_000_000;
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "Sync").unwrap();
    let mut rec = Recording::new(Backend::Fake, source(None), 0);
    let mut events = p.event_writer().unwrap();
    let rate = f64::from(RATE) * (1.0 + PPM / 1e6);
    // Two sections: the second starts long after the first.
    for (i, (start_ns, seconds)) in [(5_000_000_000i64, 150i64), (900_000_000_000, 20)].into_iter().enumerate() {
        let s = Section {
            start_ns,
            end_ns: Some(start_ns + seconds * 1_000_000_000),
            width: 64,
            height: 64,
            screen: format!("screen-{i}.mkv"),
            microphone: None,
            system: Some(format!("system-{i}.wav")),
            camera: Some(format!("camera-{i}.mkv")),
        };
        film(&p.media(s.camera.as_ref().unwrap()).unwrap(), seconds, (64, 64), |ms| {
            Image { data: vec![if ms * 1_000_000 % EVERY < FLASH { 255 } else { 0 }; 64 * 64 * 4], width: 64, height: 64 }
        });
        // Pictures only when something changes, as the recorder writes them.
        let mut e = H264Encoder::new(H264Settings { width: 64, height: 64, fps: 60.0, qp: 24, threads: 1, careful: false }).unwrap();
        let mut file: Option<MkvWriter> = None;
        for k in (0..).take_while(|k| k * EVERY < seconds * 1_000_000_000) {
            for (t, v) in [(k * EVERY, 255), (k * EVERY + FLASH, 0)] {
                let img = Image { data: vec![v; 64 * 64 * 4], width: 64, height: 64 };
                let (data, key) = e.encode(&img.as_picture(), t).unwrap();
                let f = file.get_or_insert_with(|| {
                    MkvWriter::create(&p.media(&s.screen).unwrap(), Codec::H264, e.private(), 64, 64).unwrap()
                });
                f.write(&Packet { t, key, data }).unwrap();
            }
        }
        file.unwrap().finish(seconds * 1_000_000_000).unwrap();
        // The file starts 30 ms late, as real devices do.
        let late = 0.030;
        let mut w = WavWriter::create(&p.media(s.system.as_ref().unwrap()).unwrap(), 2, RATE).unwrap();
        let samples: Vec<i16> = (0..((seconds as f64 - late) * rate) as i64)
            .flat_map(|n| {
                let t = n as f64 / rate + late;
                let beep = t % (EVERY as f64 / 1e9) < FLASH as f64 / 1e9;
                let v = if beep { ((t * 1000.0 * std::f64::consts::TAU).sin() * 12_000.0) as i16 } else { 0 };
                [v, v]
            })
            .collect();
        w.write(&samples).unwrap();
        w.finish().unwrap();
        for t in 0..seconds {
            let sample = ((t as f64 - late) * rate) as i64;
            events.write(&Event::Clock { t: start_ns + t * 1_000_000_000, track: Track::System, section: i as u32, sample }).unwrap();
        }
        rec.sections.push(s);
    }
    events.sync().unwrap();
    rec.state = State::Finished;
    p.save(&rec).unwrap();

    let out = dir.path().join("sync.mp4");
    export(&p, &out, |_| true).unwrap();
    let (video, sound) = play(&out, dir.path());
    let bright: Vec<bool> = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().map(|f| f[1] > 127).collect();
    let flashes: Vec<f64> = (0..bright.len()).filter(|&i| bright[i] && (i == 0 || !bright[i - 1])).map(|i| i as f64 / FPS as f64).collect();
    let loud: Vec<usize> = (0..sound.len() / 2).filter(|i| sound[i * 2].abs() > 3000).collect();
    let mut beeps: Vec<f64> = vec![];
    for (k, i) in loud.iter().enumerate() {
        if k == 0 || i - loud[k - 1] > RATE as usize / 2 {
            beeps.push(*i as f64 / f64::from(RATE));
        }
    }
    assert_eq!((flashes.len(), beeps.len()), (50 + 7, 50 + 7), "{flashes:?} {beeps:?}");
    // The first beep of each section starts late, with the file.
    let off = |k: usize| (beeps[k] - flashes[k]) * 1000.0;
    let all: Vec<f64> = (0..flashes.len()).filter(|k| *k != 0 && *k != 50).map(off).collect();
    let worst = all.iter().fold(0f64, |a, v| a.max(v.abs()));
    println!("{all:.1?}");
    println!("beep against flash: at most {worst:.1} ms, at the end {:.1} ms", off(flashes.len() - 1));
    assert!(worst < 10.0, "{all:?}");

    // Trimmed, across the end of the first section: flashes at 147, 150 and
    // 153 s, and each beep still with its flash.
    let out = dir.path().join("cut.mp4");
    let edit = Edit { clips: vec![Clip::new(146_500_000_000, 154_000_000_000, 1.0)], ..Edit::plain() };
    swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
    let (video, sound) = play(&out, dir.path());
    let bright: Vec<bool> = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().map(|f| f[1] > 127).collect();
    let flashes: Vec<usize> = (1..bright.len()).filter(|&i| bright[i] && !bright[i - 1]).collect();
    assert_eq!((bright.len(), &flashes[..]), (450, &[30, 210, 390][..]));
    assert!((sound.len() as i64 / 2 - 360_000).abs() < 1100, "{}", sound.len() / 2);
    let beep = (0..sound.len() / 2).find(|i| sound[i * 2].abs() > 3000).unwrap() as f64 / f64::from(RATE);
    assert!((beep - 0.5).abs() < 0.010, "{beep}");

    // E1: nothing that was cut out shows, not even in the last picture before it.
    // Here, that one comes only 7 ms before the flash.
    for camera in [CameraLook::hidden(), views(&[(0, View::Full)])] {
        let edit = Edit { clips: vec![Clip::new(7_009_200_000, 9_000_000_000, 1.0), Clip::new(9_300_000_000, 11_900_000_000, 1.0)], camera, ..Edit::plain() };
        swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
        let (video, _) = play(&out, dir.path());
        let bright = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().filter(|f| f[1] > 60).count();
        assert_eq!((video.len() / (64 * 64 * 4), bright), (275, 0));
    }

    // E1, E2: twenty cuts at every speed. Each part holds one flash, one
    // second after its start, and leaves out what comes before the next.
    let speeds = [1.0, 0.5, 2.0, 4.0, 1.5];
    let clips: Vec<Clip> = (0..20).map(|i| {
        let flash = (i + 2) * EVERY;
        Clip::new(flash - 1_000_000_000, flash + 1_200_000_000, speeds[i as usize % speeds.len()])
    }).collect();
    let edit = Edit { clips: clips.clone(), ..Edit::plain() };
    let out = dir.path().join("many.mp4");
    swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
    let (video, sound) = play(&out, dir.path());
    let bright: Vec<bool> = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().map(|f| f[1] > 127).collect();
    let flashes: Vec<f64> = (1..bright.len()).filter(|&i| bright[i] && !bright[i - 1]).map(|i| i as f64 / FPS as f64).collect();
    let loud: Vec<usize> = (0..sound.len() / 2).filter(|i| sound[i * 2].abs() > 3000).collect();
    let beeps: Vec<f64> = loud.iter().enumerate().filter(|(k, i)| *k == 0 || *i - loud[k - 1] > RATE as usize / 10).map(|(_, i)| *i as f64 / f64::from(RATE)).collect();
    assert_eq!((flashes.len(), beeps.len()), (20, 20), "{flashes:?} {beeps:?}");
    let mut at = 0.0;
    let mut worst = (0f64, 0f64);
    for (i, c) in clips.iter().enumerate() {
        let ideal = at + 1.0 / f64::from(c.speed);
        worst = (worst.0.max((flashes[i] - ideal).abs()), worst.1.max((beeps[i] - flashes[i]).abs()));
        at += c.length() as f64 / 1e9;
    }
    // R5: the camera alone shows the same flashes, and its delay counts.
    for delay in [0, 100] {
        let out = dir.path().join("camera.mp4");
        let edit = Edit { camera: CameraLook { delay, ..views(&[(0, View::Full)]) }, ..edit.clone() };
        swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
        let (video, _) = play(&out, dir.path());
        let bright: Vec<bool> = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().map(|f| f[1] > 127).collect();
        let shown: Vec<f64> = (1..bright.len()).filter(|&i| bright[i] && !bright[i - 1]).map(|i| i as f64 / FPS as f64).collect();
        assert_eq!(shown.len(), 20, "{shown:?}");
        let off = shown.iter().zip(&beeps).zip(&clips).map(|((f, b), c)| (f - b - f64::from(delay) / 1e3 / f64::from(c.speed)).abs()).fold(0.0, f64::max);
        println!("camera, {delay} ms later: at most {:.1} ms from its beep", off * 1e3);
        assert!(off < 0.040, "{off}");
    }
    println!("20 cuts at 0.5x to 4x: pictures at most {:.1} ms off, beep against flash {:.1} ms", worst.0 * 1e3, worst.1 * 1e3);
    assert!(worst.0 < 0.0175 && worst.1 < 0.040, "{worst:?}");

    // E20: sixty title cards of any length, also at the start and at the end.
    // Sound and picture stay within one picture.
    let mut random = random(20);
    let mut cuts = Cuts::new(&[], 170_000_000_000);
    cuts.add_title(0, card(1700, "Start"));
    while cuts.clips().iter().filter(|c| c.is_card()).count() < 60 {
        let t = random(cuts.length());
        // Not in a flash, which would make two of it.
        if cuts.video(cuts.recording(t)) == Some(t) && cuts.recording(t) % EVERY > FLASH + 50_000_000 {
            cuts.add_title(t, card(500 + random(2500), "Now"));
        }
    }
    cuts.add_title(cuts.length(), card(900, "End"));
    let edit = Edit { clips: cuts.to_clips(), ..Edit::plain() };
    let out = dir.path().join("cards.mp4");
    swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
    let (video, sound) = play(&out, dir.path());
    assert_eq!(video.len() as i64 / (64 * 64 * 4), cuts.length() * FPS / 1_000_000_000);
    let bright: Vec<bool> = video.as_chunks::<{ 64 * 64 * 4 }>().0.iter().map(|f| f[1] > 127).collect();
    let flashes: Vec<f64> = (1..bright.len()).filter(|&i| bright[i] && !bright[i - 1]).map(|i| i as f64 / FPS as f64).collect();
    let loud: Vec<usize> = (0..sound.len() / 2).filter(|i| sound[i * 2].abs() > 3000).collect();
    let beeps: Vec<f64> = loud.iter().enumerate().filter(|(k, i)| *k == 0 || *i - loud[k - 1] > RATE as usize / 10).map(|(_, i)| *i as f64 / f64::from(RATE)).collect();
    let recorded: Vec<i64> = (0..50).map(|k| k * EVERY).chain((0..7).map(|k| 150_000_000_000 + k * EVERY)).collect();
    assert_eq!((flashes.len(), beeps.len()), (recorded.len(), recorded.len()), "{flashes:?} {beeps:?}");
    let ideal: Vec<f64> = recorded.iter().map(|t| cuts.video(*t).unwrap() as f64 / 1e9).collect();
    let far = |a: &[f64], b: &[f64]| (0..a.len()).filter(|k| *k != 0 && *k != 50).map(|k| (a[k] - b[k]).abs() * 1e3).fold(0.0, f64::max);
    let (picture, beep) = (far(&flashes, &ideal), far(&beeps, &flashes));
    println!("61 title cards: pictures at most {picture:.1} ms off, beep against flash {beep:.1} ms");
    assert!(picture < 17.5 && beep < 17.0, "{picture} {beep}");
}

/// E1: a cut in the middle of a loud tone makes no click, and nothing of what
/// was cut out can be heard.
#[test]
fn e1_joins_are_silent_and_secrets_stay_out() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "Tone").unwrap();
    let mut rec = Recording::new(Backend::Fake, source(None), 0);
    rec.state = State::Finished;
    rec.sections.push(Section { start_ns: 0, end_ns: Some(6_000_000_000), width: 64, height: 64, screen: "a.mkv".into(), microphone: Some("m.wav".into()), system: None, camera: None });
    p.save(&rec).unwrap();
    p.event_writer().unwrap().sync().unwrap();
    // A low tone, with a high one from 2 to 3 seconds: the secret.
    let mut w = WavWriter::create(&p.media("m.wav").unwrap(), 1, RATE).unwrap();
    let tone = |n: i32, hz: f64| ((f64::from(n) / f64::from(RATE) * hz * std::f64::consts::TAU).sin() * 9_000.0) as i16;
    let samples: Vec<i16> = (0..6 * RATE as i32).map(|n| tone(n, if (2 * RATE as i32..3 * RATE as i32).contains(&n) { 3000.0 } else { 200.0 })).collect();
    w.write(&samples).unwrap();
    w.finish().unwrap();
    let movie = Movie::open(&p).unwrap();
    let s = 1_000_000_000;
    let hear = |clips: Vec<Clip>| {
        let edit = Edit { clips, ..Edit::plain() };
        let cuts = movie.cuts(&edit);
        let mut all = vec![0; (cuts.length() * i64::from(RATE) / s) as usize * 2 + 4000];
        let n = Mixer::open(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0).unwrap().unwrap().read(&mut all).unwrap();
        assert!((n as i64 / 2 - cuts.length() * i64::from(RATE) / s).abs() <= 1);
        all[..n].iter().step_by(2).map(|v| i32::from(*v)).collect::<Vec<i32>>()
    };
    // 3000 Hz moves by up to 3500 from one sample to the next, 200 Hz by 236.
    let most = |v: &[i32]| v.windows(2).map(|w| (w[1] - w[0]).abs()).max().unwrap();
    assert!(most(&hear(vec![])) > 3000);
    for speed in [1.0, 0.5, 2.0, 4.0] {
        let out = hear(vec![Clip::new(0, 2 * s, speed), Clip::new(3 * s, 6 * s, 1.0)]);
        assert!(most(&out) < 420, "{speed}: {}", most(&out));
    }
    // A cut that removes nothing changes nothing.
    assert_eq!(hear(vec![Clip::new(0, s, 1.0), Clip::new(s, 6 * s, 1.0)]), hear(vec![]));
    // Too fast to be understood.
    assert!(hear(vec![Clip::new(0, 6 * s, 8.0)]).iter().all(|v| *v == 0));

    // E20: a title card is silent, without a click, and the sound goes on where
    // it stopped. So it does at another speed, and where the secret is cut out.
    let (rate, soft) = (RATE as usize, 200);
    let whole = hear(vec![Clip::new(0, 2 * s, 1.0)]);
    let out = hear(vec![Clip::new(0, s, 1.0), card(1500, "").into(), card(500, "").into(), Clip::new(s, 2 * s, 1.0), card(1000, "").into()]);
    assert!(most(&out) < 420, "{}", most(&out));
    assert!(out[rate..3 * rate].iter().chain(&out[4 * rate..]).all(|v| *v == 0) && out.len() == 5 * rate);
    assert_eq!((&out[..rate - soft], &out[3 * rate + soft..4 * rate - soft]), (&whole[..rate - soft], &whole[rate + soft..2 * rate - soft]));
    for speed in [0.5, 2.0] {
        let bare = hear(vec![Clip::new(0, 2 * s, speed), Clip::new(3 * s, 6 * s, 1.0)]);
        let out = hear(vec![Clip::new(0, 2 * s, speed), card(1000, "").into(), Clip::new(3 * s, 6 * s, 1.0)]);
        let at = (2.0 / speed) as usize * rate;
        assert!(most(&out) < 420 && out[at..at + rate].iter().all(|v| *v == 0), "{speed}");
        assert_eq!((&out[..at], &out[at + rate..]), (&bare[..at], &bare[at..]));
    }
}

/// E8: what is cropped away is nowhere in the video, also while it zooms.
#[test]
fn e8_nothing_outside_the_crop_can_be_seen() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "Crop").unwrap();
    let mut rec = Recording::new(Backend::Fake, source(None), 0);
    (rec.clicks, rec.state) = (ClickSource::X11, State::Finished);
    rec.sections.push(Section { start_ns: 0, end_ns: Some(6_000_000_000), width: 1280, height: 720, screen: "a.mkv".into(), microphone: None, system: None, camera: None });
    p.save(&rec).unwrap();
    // Grey, with a magenta frame of 128 by 72 pixels all around.
    let mut img = Image { data: [90, 90, 90, 0].repeat(1280 * 720), width: 1280, height: 720 };
    for (i, d) in img.data.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (i % 1280, i / 1280);
        if !(128..1152).contains(&x) || !(72..648).contains(&y) {
            *d = [255, 0, 255, 0];
        }
    }
    let mut e = H264Encoder::new(H264Settings { width: 1280, height: 720, fps: 60.0, qp: 12, threads: 4, careful: false }).unwrap();
    let (data, key) = e.encode(&img.as_picture(), 0).unwrap();
    let mut f = MkvWriter::create(&p.media("a.mkv").unwrap(), Codec::H264, e.private(), 1280, 720).unwrap();
    f.write(&Packet { t: 0, key, data }).unwrap();
    f.finish(6_000_000_000).unwrap();
    let mut events = p.event_writer().unwrap();
    // A click right in the corner of the crop, and one outside of it.
    events.write(&Event::CursorImage { image: 1, width: 8, height: 8, hot_x: 0, hot_y: 0 }).unwrap();
    let mut png = png::Encoder::new(std::fs::File::create(p.cursor_image(1)).unwrap(), 8, 8);
    png.set_color(png::ColorType::Rgba);
    png.write_header().unwrap().write_image_data(&[255; 8 * 8 * 4]).unwrap();
    for (ms, x, y) in [(0, 600.0, 300.0), (2000, 150.0, 90.0), (4000, 60.0, 700.0)] {
        events.write(&Event::Cursor { t: ms * 1_000_000, x, y, image: 1 }).unwrap();
        if ms > 0 {
            events.write(&Event::Click { t: (ms + 100) * 1_000_000, button: 1 }).unwrap();
        }
    }
    events.sync().unwrap();
    drop(events);
    let crop = Crop { x: 0.11, y: 0.11, width: 0.78, height: 0.78 };
    let edit = Edit { crop: Some(crop), frame: None, cursor_style: Style::Recorded, ..Edit::default() };
    let movie = Movie::open(&p).unwrap();
    let look = Look::new(&movie, &edit).unwrap();
    assert_eq!(look.zooms().len(), 1, "the click outside does not count");
    let size = movie.size(&edit, None);
    assert_eq!(size, (998, 562));
    assert!(look.scene(1_000_000_000, size).cursor.is_some());
    assert!(look.scene(5_900_000_000, size).cursor.is_none(), "the pointer is outside");
    let out = dir.path().join("crop.mp4");
    swoomo_export::export(&p, &edit, &Settings::plain(), &out, |_| true).unwrap();
    let mut worst = 0;
    each_picture(&out, (998, 562), |_, frame| {
        // Magenta has much blue and little green.
        worst = worst.max(frame.as_chunks::<4>().0.iter().map(|p| i32::from(p[0].min(p[2])) - i32::from(p[1])).max().unwrap());
    });
    println!("most magenta in the cropped video: {worst} of 255");
    assert!(worst < 12, "{worst}");
}

/// Z1, C1, C2, L2: a made-up recording in which a green square marks the true
/// place of every click. In the finished video, zoomed and smoothed, the
/// pointer's tip must be in the middle of that square.
#[test]
fn the_pointer_hits_every_click_in_the_finished_video() {
    const SQUARE: usize = 60;
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "Clicks").unwrap();
    let (w, h) = (1280usize, 720usize);
    let start_ns = 7_000_000_000i64;
    // Clicks near corners, close together, and far apart in a short time.
    let clicks: [(i64, f32, f32); 6] = [(1500, 100.0, 90.0), (1900, 260.0, 140.0), (3000, 1190.0, 640.0), (6000, 640.0, 360.0), (6400, 660.0, 380.0), (8000, 90.0, 620.0)];
    let mut rec = Recording::new(Backend::Fake, source(None), start_ns);
    rec.clicks = ClickSource::X11;
    rec.state = State::Finished;
    rec.sections.push(Section { start_ns, end_ns: Some(start_ns + 10_000_000_000), width: 1280, height: 720, screen: "a.mkv".into(), microphone: None, system: None, camera: None });
    p.save(&rec).unwrap();

    let mut e = H264Encoder::new(H264Settings { width: 1280, height: 720, fps: 60.0, qp: 20, threads: 4, careful: false }).unwrap();
    let mut file: Option<MkvWriter> = None;
    // Each square shows for a while around its click.
    for (i, &(_, x, y)) in clicks.iter().enumerate() {
        let from = if i == 0 { 0 } else { (clicks[i - 1].0 + clicks[i].0) / 2 };
        let mut img = Image { data: [60, 30, 30, 0].repeat(w * h), width: 1280, height: 720 };
        for row in 0..SQUARE {
            let at = ((y as usize - SQUARE / 2 + row) * w + x as usize - SQUARE / 2) * 4;
            img.data[at..at + SQUARE * 4].copy_from_slice(&[40, 200, 40, 0].repeat(SQUARE));
        }
        let (data, key) = e.encode(&img.as_picture(), from * 1_000_000).unwrap();
        let f = file.get_or_insert_with(|| MkvWriter::create(&p.media("a.mkv").unwrap(), Codec::H264, e.private(), 1280, 720).unwrap());
        f.write(&Packet { t: from * 1_000_000, key, data }).unwrap();
    }
    file.unwrap().finish(10_000_000_000).unwrap();

    // The pointer swings past each click on a shaky curve.
    let mut events = p.event_writer().unwrap();
    events.write(&Event::CursorImage { image: 1, width: 16, height: 16, hot_x: 0, hot_y: 0 }).unwrap();
    let mut png = png::Encoder::new(std::fs::File::create(p.cursor_image(1)).unwrap(), 16, 16);
    png.set_color(png::ColorType::Rgba);
    png.write_header().unwrap().write_image_data(&[255; 16 * 16 * 4]).unwrap();
    let place = |ms: f32| {
        let n = clicks.partition_point(|c| (c.0 as f32) <= ms);
        let (a, b) = (clicks[n.max(1) - 1], clicks[n.min(clicks.len() - 1)]);
        let part = if a.0 == b.0 { 0.0 } else { (ms - a.0 as f32) / (b.0 - a.0) as f32 };
        let swing = (part * std::f32::consts::PI).sin() * 60.0;
        (a.1 + (b.1 - a.1) * part + swing, a.2 + (b.2 - a.2) * part - swing)
    };
    for i in 0..1000 {
        let (x, y) = place(i as f32 * 10.0);
        events.write(&Event::Cursor { t: start_ns + i * 10_000_000, x, y, image: 1 }).unwrap();
        for c in clicks.iter().filter(|c| c.0 == i * 10) {
            events.write(&Event::Click { t: start_ns + c.0 * 1_000_000, button: 1 }).unwrap();
        }
    }
    events.sync().unwrap();

    // Jumping step by step ends at the same picture as going there at once.
    let movie = Movie::open(&p).unwrap();
    let (mut steps, mut direct) = (movie.player(), movie.player());
    let plain = Look::new(&movie, &Edit::plain()).unwrap();
    for ms in [9000, 200, 3500, 2900] {
        let (t, mut tries) = (ms * 1_000_000, 1);
        let scene = plain.scene(t, (1280, 720));
        while !steps.approach(&plain, t, &scene, Some(Instant::now())).unwrap().there {
            tries += 1;
        }
        assert!(tries <= clicks.len(), "it does not arrive");
        let (a, b) = (steps.show(&plain, t, &scene).unwrap(), direct.show(&plain, t, &scene).unwrap());
        assert!(!a.new && a.screen == b.screen, "{ms} ms");
    }

    // Left, top and width of everything in a colour.
    let find = |frame: &[u8], size: (usize, usize), color: &dyn Fn(&[u8]) -> bool| {
        let (mut left, mut top, mut right) = (usize::MAX, usize::MAX, 0);
        for (i, _) in frame.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| color(&p[..])) {
            (left, top, right) = (left.min(i % size.0), top.min(i / size.0), right.max(i % size.0));
        }
        (left as f32, top as f32, right as f32 + 1.0 - left as f32)
    };
    // Blur and effects would hide the exact place.
    let click = ClickEffect { kind: Effect::None, ..ClickEffect::default() };
    let edit = Edit { cursor: Smoothing::Smooth, cursor_style: Style::Recorded, cursor_blur: 0.0, click, ..Edit::default() };
    // The exact numbers, before any pixels are drawn.
    let look = Look::new(&movie, &edit).unwrap();
    for (t, x, y) in clicks {
        let s = look.scene(t * 1_000_000, (1920, 1080));
        let (c, k) = (s.cursor.unwrap(), s.card.width / 1280.0);
        let off = (c.x - s.card.x - x * k).hypot(c.y - s.card.y - y * k) * 1920.0 / s.view.width;
        assert!(off < 0.05, "{off} at {t} ms");
    }
    // L5: beside the camera, the zoom stays inside the screen's card, and the
    // pointer still hits its spot on the recording.
    film(&p.media("c.mkv").unwrap(), 10, (64, 36), |_| Image { data: vec![90; 64 * 36 * 4], width: 64, height: 36 });
    let mut with = rec.clone();
    with.sections[0].camera = Some("c.mkv".into());
    p.save(&with).unwrap();
    let filmed = Movie::open(&p).unwrap();
    for (view, zoomed) in [(View::Split, true), (View::Small, false)] {
        let look = Look::new(&filmed, &Edit { camera: views(&[(0, view)]), ..edit.clone() }).unwrap();
        for (t, x, y) in clicks {
            let s = look.scene(t * 1_000_000, (1920, 1080));
            let (c, k) = (s.cursor.unwrap(), s.card.width / s.source.width);
            let off = (c.x - s.card.x - (x - s.source.x) * k).hypot(c.y - s.card.y - (y - s.source.y) * k);
            assert!(off < 0.1, "{view:?}: {off} at {t} ms");
            assert_eq!((s.source.width < 1200.0, s.view.width == 1920.0), (zoomed, zoomed), "{view:?} at {t} ms");
            assert!(s.source.x >= -0.01 && s.source.y >= -0.01 && s.source.x + s.source.width < 1280.1 && s.source.y + s.source.height < 720.1);
        }
    }
    // Neither the pointer nor its clicks look out from behind the full camera.
    for (view, hidden) in [(View::Full, true), (View::Split, false)] {
        let look = Look::new(&filmed, &Edit { camera: views(&[(0, view)]), click: ClickEffect::default(), ..edit.clone() }).unwrap();
        for (t, ..) in clicks {
            let s = look.scene((t + 100) * 1_000_000, (1920, 1080));
            assert_eq!((s.cursor.is_none(), s.rings.is_empty()), (hidden, hidden), "{view:?} at {t} ms");
        }
    }
    p.save(&rec).unwrap();
    for (lines, fps) in [(1080, 60), (720, 30)] {
        let settings = Settings { lines: Some(lines), fps, quality: Quality::High };
        let out = dir.path().join(format!("{lines}.mp4"));
        swoomo_export::export(&p, &edit, &settings, &out, |_| true).unwrap();
        let size = (lines as usize * 16 / 9, lines as usize);
        let (mut worst, mut seen) = (0f32, 0);
        let frames = each_picture(&out, size, |n, frame| {
            let Some((t, ..)) = clicks.iter().find(|c| c.0 * i64::from(fps) == n as i64 * 1000) else { return };
            let square = find(frame, size, &|p| p[1] > 120 && p[0] < 110 && p[2] < 110);
            let tip = find(frame, size, &|p| p.iter().take(3).all(|v| *v > 200));
            // Shown larger than recorded: zoomed in.
            let scale = square.2 / SQUARE as f32;
            let plain = lines as f32 / 720.0;
            assert!(scale > plain * 1.2, "not zoomed in at {t} ms: {scale}");
            let middle = square.2 / 2.0;
            // The soft edge of the pointer alone looks like 1 pixel here.
            let off = (tip.0 - square.0 - middle).abs().max((tip.1 - square.1 - middle).abs());
            worst = worst.max(off);
            seen += 1;
        });
        assert_eq!((frames, seen), (10 * fps as usize, clicks.len()));
        println!("{lines} lines, {fps} fps: the pointer is at most {worst:.1} pixels off at a click");
        assert!(worst <= 2.0, "{worst}");
    }
}

/// C3 and C6: the illustration follows the shape of the real pointer, calmly.
#[test]
fn c3_the_illustration_follows_the_real_shape() {
    let dir = tempfile::tempdir().unwrap();
    let p = Project::create(dir.path(), "Shapes").unwrap();
    let mut rec = Recording::new(Backend::Fake, source(None), 0);
    (rec.clicks, rec.state) = (ClickSource::X11, State::Finished);
    rec.sections.push(Section { start_ns: 0, end_ns: Some(6_000_000_000), width: 1920, height: 1080, screen: "a.mkv".into(), microphone: None, system: None, camera: None });
    p.save(&rec).unwrap();
    let mut events = p.event_writer().unwrap();
    for image in 1..=5 {
        events.write(&Event::CursorImage { image, width: 24, height: 24, hot_x: 0, hot_y: 0 }).unwrap();
        let mut png = png::Encoder::new(std::fs::File::create(p.cursor_image(image)).unwrap(), 24, 24);
        png.set_color(png::ColorType::Rgba);
        png.write_header().unwrap().write_image_data(&[image as u8 * 40; 24 * 24 * 4]).unwrap();
    }
    // Number 4 is a pointer that only one app has, and 5 waits.
    p.save_shapes(&[(1, Shape::Arrow), (2, Shape::Text), (3, Shape::ResizeH), (5, Shape::Wait)].into()).unwrap();
    // Crossing an edge shows the resize arrows for 50 ms at 2 seconds.
    for (ms, image) in [(0, 1), (1000, 2), (2000, 3), (2050, 1), (3000, 3), (4000, 4), (5000, 5)] {
        events.write(&Event::Cursor { t: ms * 1_000_000, x: 900.0, y: 500.0, image }).unwrap();
    }
    events.write(&Event::Click { t: 1_500_000_000, button: 1 }).unwrap();
    events.sync().unwrap();
    drop(events);

    let movie = Movie::open(&p).unwrap();
    let size = (1920, 1080);
    for style in Style::ALL.into_iter().filter(|s| *s != Style::Recorded) {
        let look = Look::new(&movie, &Edit { cursor_style: style, auto_zoom: false, frame: None, cursor_size: 2.0, ..Edit::default() }).unwrap();
        let cursors = look.cursors(size);
        let at = |ms: i64| look.scene(ms * 1_000_000, size).cursor.unwrap();
        for (ms, shape) in [(500, Shape::Arrow), (1900, Shape::Text), (2020, Shape::Text), (2100, Shape::Arrow), (3500, Shape::ResizeH)] {
            let c = at(ms);
            assert_eq!(cursors[c.image].rgba, draw(shape, style, 2.0, 0).unwrap().rgba, "{style:?} at {ms} ms");
            assert!((c.scale - 1.0).abs() < 0.001, "drawn in its final size, so it is sharp");
        }
        assert_eq!(cursors[at(4500).image].rgba, [160; 24 * 24 * 4], "an unknown pointer stays as it was");
        assert_ne!(at(5100).image, at(5200).image, "it turns while waiting");
        assert!(at(1500).scale < 0.85, "it dips with a click");
    }
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    assert_eq!(look.cursors(size)[look.scene(1_500_000_000, size).cursor.unwrap().image].rgba, [80; 24 * 24 * 4]);
}

/// X1: every size, rate and shape can be saved.
#[test]
fn sizes_and_shapes() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    // A tall window with odd sizes.
    let p = record(dir.path(), Fake { width: 201, height: 333, ..Fake::default() }, None, &[400]);
    for (lines, fps, want) in [(Some(720), 24, (720, 1196)), (None, 60, (200, 332)), (Some(2160), 30, (2160, 3586))] {
        let out = dir.path().join("s.mp4");
        let _ = std::fs::remove_file(&out);
        swoomo_export::export(&p, &Edit::default(), &Settings { lines, fps, quality: Quality::Small }, &out, |_| true).unwrap();
        let frames = each_picture(&out, want, |_, _| {});
        assert!((1..=60).contains(&frames), "{frames}");
    }
}

/// L5, L6, Z5: the preview and the finished video show the same in every view and
/// on the way from one to the next, and each view shows what it should.
#[test]
fn l5_the_preview_matches_the_export_in_every_view() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[3500, 2000], Some(camera));
    let mut look = CameraLook { mirror: true, ..views(&[(0, View::Small), (1000, View::Full), (2000, View::Split), (3000, View::Screen), (4200, View::Small)]) };
    // Each part looks its own way, and one comes at once.
    look.parts[0] = CameraPart { shape: BoxShape::Circle, x: 0.0, ..look.parts[0].clone() };
    look.parts[2] = CameraPart { first: true, share: 0.45, soft: false, ..look.parts[2].clone() };
    look.parts[4] = CameraPart { shape: BoxShape::Wide, size: 0.4, y: 0.5, ..look.parts[4].clone() };
    // E18, E19. Texts and shapes too, some below the camera and some above.
    let text = |words: &str, x: f32, start: i64| Note { words: words.into(), x, y: 0.4, start: start * 1_000_000, end: (start + 2200) * 1_000_000, ..Note::default() };
    let notes = vec![
        text("Under everything", 0.4, 300),
        Note { moves: false, comes: Motion::Typed, style: TextStyle::Accent, color: Note::ACCENT, ..text("Нажмите", 0.8, 1300) },
        Note { comes: Motion::Slide, goes: Motion::Pop, ..Note { start: 400_000_000, end: 5_000_000_000, ..Note::new(NoteKind::Arrow, 16.0 / 9.0) } },
    ];
    // Z5. A glass at the mouse, one at a spot, and a mask that both show.
    let item = |start: i64, end: i64| Item { start: start * 1_000_000, end: end * 1_000_000, ..Item::default() };
    let glass = Item { kind: Kind::Magnify, comes: Comes::Grow, ..item(400, 2700) };
    let items = vec![Item { follow: true, ..glass }, Item { x: 0.7, y: 0.3, size: 0.5, level: 3.0, ..glass }, Item { kind: Kind::Pixels, ..item(0, 5000) }, Item { comes: Comes::Fade, x: 0.0, y: 0.9, ..Item { kind: Kind::Magnify, ..item(3000, 5200) } }];
    let edit = Edit { camera: look, notes, items, ..Edit::default() };
    let settings = Settings { lines: Some(360), fps: 60, quality: Quality::High };
    let out = dir.path().join("views.mp4");
    swoomo_export::export(&p, &edit, &settings, &out, |_| true).unwrap();

    let movie = Movie::open(&p).unwrap();
    let look = Look::new(&movie, &edit).unwrap();
    let (size, mut player) = (movie.size(&edit, Some(360)), movie.player());
    // The window draws on the graphics card or on the processor.
    let mut drawers = vec![Renderer::new(size.0, size.1, Format::Bgrx, look.cursors(size)).unwrap()];
    drawers.push(Renderer::Cpu(swoomo_render::Cpu::new(size.0, size.1, Format::Bgrx, look.cursors(size)).unwrap()));
    let (mut worst, mut seen) = (f64::MAX, 0);
    let frames = each_picture(&out, (size.0 as usize, size.1 as usize), |n, frame| {
        // Everything while it changes, and a few others.
        let ms = n as i64 * 1000 / 60;
        if ![500..1010, 1500..2010, 2500..3010, 3700..4210].iter().any(|r| r.contains(&ms)) && n % 20 != 0 {
            return;
        }
        let t = n as i64 * 1_000_000_000 / 60;
        let scene = look.scene(t, size);
        let shot = player.show(&look, t, &scene).unwrap();
        for d in &mut drawers {
            let mut mine = vec![];
            d.draw(&scene, shot.screen, true, shot.film.map(|f| (f.0, true))).unwrap();
            d.take(&mut mine).unwrap();
            let sum: f64 = mine.iter().zip(frame).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
            let db = 10.0 * (255.0f64.powi(2) * (size.0 * size.1 * 3) as f64 / sum.max(1.0)).log10();
            worst = worst.min(db);
            assert!(db > 30.0, "{db:.1} dB at {ms} ms");
        }
        seen += 1;
    });
    println!("{seen} of {frames} pictures compared, the worst {worst:.1} dB");
    assert!(frames > 300 && seen > 130);
    // The width of the camera at rest in each part: 600 is everything between
    // the margins. The boxes may be smaller during a zoom.
    let wide = [400, 1400, 2400, 3500, 4700].map(|ms| look.scene(ms * 1_000_000, size).camera.map(|c| c.area.width.round()));
    assert_eq!(wide[1..4], [Some(600.0), Some(270.0), None]);
    assert!(wide[0].is_some_and(|w| (67.0..=94.0).contains(&w)) && wide[4].is_some_and(|w| (184.0..=256.0).contains(&w)), "{wide:?}");
}

/// Z2, Z3, Z4: zooms by hand show what was chosen, from the first picture to
/// the last one that they cover on the timeline, also after cuts and speeds.
#[test]
fn z3_zooms_by_hand_show_what_was_chosen_when_it_was_chosen() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[3000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let whole = movie.length();
    let ms = |v: i64| v * 1_000_000;
    let zoom = |start: i64, end: i64, x: f32, y: f32| ZoomPart { start: ms(start), end: ms(end), x, y, stay: true, at_once: true, ..ZoomPart::default() };
    let zooms = vec![zoom(303, 811, 0.2, 0.3), ZoomPart { level: 3.3, ..zoom(1010, 2222, 0.9, 1.0) }, zoom(2400, 2900, 0.5, 0.5)];
    let clip = |start: i64, end: i64, speed| Clip::new(ms(start), ms(end), speed);
    let crop = Crop { x: 0.1, y: 0.2, width: 0.6, height: 0.7 };
    let mut checked = 0;
    for clips in [vec![], vec![clip(0, 700, 1.0), clip(1300, 2000, 2.0), clip(2100, 3000, 0.5)]] {
        for (crop, view) in [(None, View::Screen), (Some(crop), View::Small), (None, View::Split), (Some(crop), View::Split)] {
            let edit = Edit { clips: clips.clone(), crop, camera: views(&[(0, view)]), zooms: Some(zooms.clone()), ..Edit::default() };
            let look = Look::new(&movie, &edit).unwrap();
            let bare = Look::new(&movie, &Edit { zooms: Some(vec![]), ..edit.clone() }).unwrap();
            let shown = in_video(&zooms, &movie.cuts(&edit));
            assert_eq!(shown.len(), 3);
            let size = movie.size(&edit, None);
            let (w, h) = (size.0 as f32, size.1 as f32);
            for n in 0..movie.cuts(&edit).length() * 60 / 1_000_000_000 {
                let t = n * 1_000_000_000 / 60;
                let (now, before) = (look.scene(t, size), bare.scene(t, size));
                // What of the unzoomed video fills it now.
                let seen = if view == View::Split {
                    let (card, part) = (before.card.shrink(before.inset), &now.source);
                    let k = card.width / before.source.width;
                    swoomo_render::Area::new(card.x + (part.x - before.source.x) * k, card.y + (part.y - before.source.y) * k, part.width * k, part.height * k)
                } else {
                    now.view
                };
                let Some((i, _)) = shown.iter().find(|s| s.1.contains(&t)) else {
                    assert_eq!((now.view, now.source), (before.view, before.source), "{t}");
                    continue;
                };
                let want = bare.ground(t).unwrap().window(zooms[*i].level, (zooms[*i].x, zooms[*i].y));
                for (a, b) in [(seen.x, want.x * w), (seen.y, want.y * h), (seen.width, want.width * w), (seen.height, want.height * h)] {
                    assert!((a - b).abs() < 0.2, "{t} {view:?}: {seen:?} {want:?}");
                }
                checked += 1;
            }
        }
    }
    println!("{checked} zoomed pictures checked, {:.1} s recorded", whole as f64 / 1e9);
    assert!(checked > 500);
    // The automatic ones, once they are saved, still look the same.
    let auto = Edit::default();
    let (a, b) = (Look::new(&movie, &auto).unwrap(), Look::new(&movie, &Edit { zooms: Some(movie.zooms(&auto)), ..auto.clone() }).unwrap());
    let size = movie.size(&auto, None);
    for n in 0..whole * 60 / 1_000_000_000 {
        let (a, b) = (a.scene(n * 1_000_000_000 / 60, size).view, b.scene(n * 1_000_000_000 / 60, size).view);
        assert!((a.x - b.x).abs() < 0.02 && (a.y - b.y).abs() < 0.02 && (a.width - b.width).abs() < 0.02);
    }
}

/// L3: a video of any shape shows the recording undistorted, with the mouse in
/// the picture, and every zoom shows what the frame in the editor said.
#[test]
fn l3_every_shape_shows_where_the_mouse_is() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[2500, 1500], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let crop = Some(Crop { x: 0.1, y: 0.2, width: 0.6, height: 0.7 });
    let zoom = |start: i64, end: i64, level: f32, x: f32, y: f32| ZoomPart { start: ms(start), end: ms(end), level, x, y, stay: true, at_once: true, ..ZoomPart::default() };
    let zooms = vec![zoom(1000, 1500, 2.0, 0.3, 0.3), zoom(1500, 2000, 1.1, 0.6, 0.5), zoom(3000, 3500, 5.0, 0.9, 1.0)];
    let own = movie.shape(None);
    let (mut zoomed, mut near, mut worst) = (0, (0, 0), (0.0, String::new()));
    for shape in [(9, 16), (4, 5), (1, 1), (16, 9), (3, 1)] {
        for (view, crop, fill) in [(View::Screen, None, true), (View::Small, crop, true), (View::Split, None, true), (View::Split, crop, true), (View::Screen, crop, false), (View::Split, None, false)] {
            let edit = Edit { shape: Some(shape), fill, crop, camera: views(&[(0, view)]), zooms: Some(zooms.clone()), hide_idle: None, ..Edit::default() };
            let size = movie.size(&edit, Some(360));
            assert!((size.0 as f32 / size.1 as f32 / (shape.0 as f32 / shape.1 as f32) - 1.0).abs() < 0.01 && size.0.min(size.1) == 360, "{size:?}");
            let look = Look::new(&movie, &edit).unwrap();
            let bare = Look::new(&movie, &Edit { zooms: Some(vec![]), ..edit.clone() }).unwrap();
            let aim = Look::new(&movie, &Edit { zooms: Some(vec![]), shape: None, ..edit.clone() }).unwrap();
            let fills = movie.fills(&edit);
            assert_eq!(fills, fill && (shape != (16, 9) || crop.is_some()));
            let mut before: Option<swoomo_render::Scene> = None;
            for n in 0..movie.length() * 60 / 1_000_000_000 {
                let t = n * 1_000_000_000 / 60;
                let what = format!("{shape:?} {view:?} {} {fill} {t}", crop.is_some());
                let s = look.scene(t, size);
                let picture = s.card.shrink(s.inset);
                let (across, down) = (picture.width / s.source.width, picture.height / s.source.height);
                assert!((across / down - 1.0).abs() < 0.005, "{what}: {across} {down}");
                let all = movie.shape(None);
                let (left, top) = crop.map_or((0.0, 0.0), |c| (c.x * all.0, c.y * all.1));
                let shown = movie.shape(crop);
                assert!(s.source.x > left - 1.0 && s.source.y > top - 1.0 && s.source.x + s.source.width < left + shown.0 + 1.0 && s.source.y + s.source.height < top + shown.1 + 1.0, "{what}: {:?}", s.source);
                if !fills && view == View::Screen {
                    assert!((s.source.width - shown.0).abs() < 0.01 && (s.source.height - shown.1).abs() < 0.01, "{what}");
                }
                // The editor's handles lie on the picture.
                let held = look.held(t).unwrap();
                if let Some(c) = &s.cursor {
                    let m = held.mouse.unwrap();
                    let at = ((held.whole.x + m.0 * held.whole.width) * s.view.width + s.view.x, (held.whole.y + m.1 * held.whole.height) * s.view.height + s.view.y);
                    assert!((at.0 - c.x).abs() < 0.6 && (at.1 - c.y).abs() < 0.6, "{what}: {at:?} {c:?}");
                }
                // What shows now, in parts of the recorded picture.
                let part = |a: swoomo_render::Area, w: swoomo_render::Area| [(a.x - w.x) / w.width, (a.y - w.y) / w.height, a.width / w.width, a.height / w.height];
                let whole = swoomo_render::Area::new(0.0, 0.0, 1.0, 1.0);
                let seen = part(if view == View::Split { swoomo_render::Area::new((picture.x - s.view.x) / s.view.width, (picture.y - s.view.y) / s.view.height, picture.width / s.view.width, picture.height / s.view.height) } else { whole }, held.whole);
                if let Some(z) = zooms.iter().find(|z| (z.start..z.end).contains(&t)) {
                    let g = aim.ground(t).unwrap().through(bare.reach(t).unwrap());
                    let want = part(g.window(z.level, (z.x, z.y)), aim.held(t).unwrap().whole);
                    assert!(seen.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.002), "{what}: {seen:?} {want:?}");
                    let width = g.window(z.level, (z.x, z.y)).width;
                    assert!((g.level(width) - z.level).abs() < 0.01, "{what}");
                    zoomed += 1;
                } else if let Some(m) = held.mouse.filter(|m| crop.is_none_or(|c| (c.x..c.x + c.width).contains(&m.0) && (c.y..c.y + c.height).contains(&m.1))) {
                    // Without a zoom, it follows the mouse. That may be faster
                    // for a moment.
                    let far = (0..2).map(|i| { let v = [m.0, m.1][i]; (seen[i] - v).max(v - seen[i] - seen[i + 2]) * [own.0, own.1][i] }).fold(0.0, f32::max);
                    near.1 += 1;
                    near.0 += i32::from(far < 1.0);
                    if far > worst.0 {
                        worst = (far, what.clone());
                    }
                    if let Some(b) = before.filter(|b| b.view == s.view && t % ms(2500) > ms(100)) {
                        let far = (b.source.x - s.source.x).abs().max((b.source.y - s.source.y).abs());
                        assert!(far < own.0 * 0.05 || zooms.iter().any(|z| (z.end..z.end + ms(20)).contains(&t)), "{what}: {far}");
                    }
                }
                before = Some(s);
            }
        }
    }
    println!("{zoomed} zoomed pictures, and {} of {} others with the mouse. Farthest outside: {worst:?}", near.0, near.1);
    assert!(zoomed > 2000 && near.0 * 100 > near.1 * 99 && worst.0 < 60.0);
}

/// Z1: all automatic zooms go with one switch, and come back as they were.
/// Those that someone made or changed stay.
#[test]
fn z1_automatic_zooms_go_and_come_back() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record(dir.path(), Fake::default(), None, &[6000]);
    let movie = Movie::open(&p).unwrap();
    let first = Edit::default();
    let made = movie.zooms(&first);
    assert!(made.len() > 1 && made.iter().all(|z| z.auto), "{made:?}");
    // The last one is mine now, and there is a new one.
    let mut mixed = made.clone();
    mixed.last_mut().unwrap().auto = false;
    let mine: Vec<ZoomPart> = mixed.iter().copied().filter(|z| !z.auto).collect();
    let (size, scenes) = (movie.size(&first, None), movie.length() * 60 / 1_000_000_000);
    for (zooms, left) in [(None, vec![]), (Some(mixed), mine)] {
        let on = Edit { zooms, ..first.clone() };
        let off = Edit { auto_zoom: false, ..on.clone() };
        assert_eq!(movie.zooms(&on), movie.zooms(&off), "none is lost");
        let [on, off, only] = [on, off, Edit { zooms: Some(left), ..first.clone() }].map(|e| Look::new(&movie, &e).unwrap());
        let mut changed = 0;
        for n in 0..scenes {
            let t = n * 1_000_000_000 / 60;
            assert_eq!(off.scene(t, size), only.scene(t, size), "{t}");
            changed += usize::from(on.scene(t, size) != off.scene(t, size));
        }
        assert!(changed > 60, "{changed}");
    }
}

/// U1: what is hidden on the timeline is not in the video either.
#[test]
fn u1_hidden_rows_are_missing_in_the_video() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[4000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let hidden = Row { hidden: true, locked: false };
    let all = Edit { camera: views(&[(0, View::Small)]), ..Edit::default() };
    let same = |a: &Edit, b: &Edit| {
        let (a, b, size) = (Look::new(&movie, a).unwrap(), Look::new(&movie, b).unwrap(), movie.size(&all, None));
        (0..movie.length() * 60 / 1_000_000_000).all(|n| a.scene(n * 1_000_000_000 / 60, size) == b.scene(n * 1_000_000_000 / 60, size))
    };
    let with = |rows: Rows| Edit { rows, ..all.clone() };
    let locked = Row { hidden: false, locked: true };
    assert!(same(&all, &with(Rows { video: locked, zoom: locked, notes: locked, items: locked, keys: locked, camera: locked, microphone: hidden, system: hidden, music: hidden })), "a lock changes nothing");
    let (zoom, film) = (with(Rows { zoom: hidden, ..Rows::default() }), with(Rows { camera: hidden, ..Rows::default() }));
    assert!(same(&zoom, &Edit { zooms: Some(vec![]), ..all.clone() }) && !same(&zoom, &all));
    assert!(same(&film, &Edit { camera: CameraLook::hidden(), ..all.clone() }) && !same(&film, &all));

    // The recording has a microphone, and another tone is put beside it.
    let mut rec = p.load().unwrap();
    let mut w = WavWriter::create(&p.media("system.wav").unwrap(), 2, RATE).unwrap();
    w.write(&vec![5000; 4 * RATE as usize * 2]).unwrap();
    w.finish().unwrap();
    rec.sections[0].system = Some("system.wav".into());
    p.save(&rec).unwrap();
    let movie = Movie::open(&p).unwrap();
    assert!(movie.has_sound(Track::Microphone) && movie.has_sound(Track::System));
    let hear = |rows: Rows| {
        let (edit, cuts) = (Edit { rows, ..all.clone() }, movie.cuts(&all));
        Mixer::open(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0).unwrap().map(|mut m| { let mut v = vec![0; RATE as usize * 6]; m.read(&mut v).unwrap(); v })
    };
    let (both, one, other) = (hear(Rows::default()).unwrap(), hear(Rows { system: hidden, ..Rows::default() }).unwrap(), hear(Rows { microphone: hidden, ..Rows::default() }).unwrap());
    assert!(one != both && other[RATE as usize..].iter().all(|v| (*v - 5000).abs() < 3));
    // Together they are as loud as a file allows, but not louder.
    assert!(both.iter().zip(one.iter().zip(&other)).all(|(b, (x, y))| i32::from(*b).abs() <= (i32::from(*x) + i32::from(*y)).abs() + 2));
    let silent = Rows { microphone: hidden, system: hidden, ..Rows::default() };
    assert!(hear(silent).is_none());
    // A video without any sound has no empty sound track.
    let out = dir.path().join("silent.mp4");
    swoomo_export::export(&p, &with(silent), &Settings { lines: Some(180), fps: 30, quality: Quality::Small }, &out, |_| true).unwrap();
    let ffmpeg: PathBuf = [env!("CARGO_MANIFEST_DIR"), "../../.deps/sw/bin/ffmpeg"].iter().collect();
    let told = String::from_utf8(Command::new(ffmpeg).args(["-nostdin", "-hide_banner", "-i"]).arg(&out).output().unwrap().stderr).unwrap();
    assert!(told.contains("Video:") && !told.contains("Audio:"), "{told}");
}

/// The secret is a pattern of magenta and green, so its middle colour is grey.
/// Magenta has much blue and red, and little green.
fn magenta(bgrx: &[u8]) -> i32 {
    bgrx.as_chunks::<4>().0.iter().map(|p| i32::from(p[0].min(p[2])) - i32::from(p[1])).max().unwrap()
}

/// E9: what a mask hides is in no picture: not in the first or last one, not
/// while it zooms, not after a jump, and not in the finished file.
#[test]
fn e9_a_secret_under_a_mask_never_shows() {
    const S: i64 = 1_000_000_000;
    const SIZE: (u32, u32) = (640, 360);
    const FROM: i64 = 4 * S / 5;
    const TO: i64 = 8 * S / 5;
    let _alone = alone();
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = Project::create(dir.path(), "Secret").unwrap();
    let mut rec = Recording::new(Backend::Fake, source(None), 0);
    rec.state = State::Finished;
    let (w, h) = (1280, 720);
    rec.sections.push(Section { start_ns: 0, end_ns: Some(5 * S / 2), width: w, height: h, screen: "a.mkv".into(), microphone: None, system: None, camera: None });
    p.save(&rec).unwrap();
    p.event_writer().unwrap().sync().unwrap();
    // It is there from 0.8 to 1.6 seconds, and something else moves all the time.
    // The capture times wobble as real ones do.
    let secret = (301..701, 203..323);
    let mut e = H264Encoder::new(H264Settings { width: w, height: h, fps: 60.0, qp: 16, threads: 4, careful: false }).unwrap();
    let mut f: Option<MkvWriter> = None;
    for n in 0..150 {
        let t = n * S / 60 + (n * 7 % 11 - 5) * 700_000;
        let there = (FROM..TO).contains(&t);
        let mut img = Image { data: Vec::with_capacity((w * h * 4) as usize), width: w, height: h };
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let hidden = there && secret.0.contains(&x) && secret.1.contains(&y);
                img.data.extend(match (hidden, (x / 4 + y / 4) % 2 == 0) {
                    (true, true) => [255, 0, 255, 0],
                    (true, false) => [0, 255, 0, 0],
                    _ => [if (x + n as i32 * 8) % 200 < 20 { 200 } else { 90 }; 4],
                });
            }
        }
        let (data, key) = e.encode(&img.as_picture(), t.max(0)).unwrap();
        let f = f.get_or_insert_with(|| MkvWriter::create(&p.media("a.mkv").unwrap(), Codec::H264, e.private(), w, h).unwrap());
        f.write(&Packet { t: t.max(0), key, data }).unwrap();
    }
    f.unwrap().finish(5 * S / 2).unwrap();

    let movie = Movie::open(&p).unwrap();
    // The mask is exactly as large and as long as the secret.
    let mask = |kind| Item { start: FROM, end: TO, x: 301.0 / 1280.0, y: 203.0 / 720.0, width: 400.0 / 1280.0, height: 120.0 / 720.0, kind, ..Item::default() };
    let zoom = |start: i64, end: i64, x, y, level| ZoomPart { start: start * S / 10, end: end * S / 10, x, y, level, stay: true, ..ZoomPart::default() };
    let glass = |x, y, level| Item { start: 0, end: 3 * S, x, y, level, size: 0.4, kind: Kind::Magnify, ..Item::default() };
    // One zoom looks at a corner of it, one is still moving at its end.
    let zooms = Some(vec![zoom(3, 11, 0.24, 0.29, 4.0), zoom(12, 18, 0.54, 0.44, 2.3)]);
    let clip = |start: i64, end: i64, speed| Clip::new(start * S / 10, end * S / 10, speed);
    // The usual background has some magenta itself.
    let mut grey = Edit::default();
    grey.frame.as_mut().unwrap().background = ([60; 3], [110; 3]);
    let all = [
        ("plain", Edit::plain()),
        ("zoomed", Edit { zooms: zooms.clone(), ..grey.clone() }),
        ("cropped", Edit { zooms, crop: Some(Crop { x: 0.3, y: 0.1, width: 0.5, height: 0.4 }), ..grey.clone() }),
        ("cut and fast", Edit { clips: vec![clip(3, 10, 1.7), clip(11, 19, 0.5)], ..grey.clone() }),
        // Z5. One glass in the middle of the secret, and one over its corner.
        ("under glasses", Edit { items: vec![glass(0.39, 0.365, 4.0), glass(0.236, 0.283, 2.0)], ..grey.clone() }),
    ];
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    copy.make(&movie, || 0, || true);
    let kinds = [None, Some(Kind::Cover), Some(Kind::Pixels), Some(Kind::Blur)];
    let see = |plain: &Edit, kind: Option<Kind>| {
        let look = Look::new(&movie, &Edit { items: kind.map(mask).into_iter().chain(plain.items.clone()).collect(), ..plain.clone() }).unwrap();
        let (mut player, mut jumps) = (movie.player(), movie.player());
        jumps.use_small(copy.clone());
        let mut drawers = [Renderer::new(SIZE.0, SIZE.1, Format::Bgrx, look.cursors(SIZE)).unwrap(), Renderer::Cpu(Cpu::new(SIZE.0, SIZE.1, Format::Bgrx, look.cursors(SIZE)).unwrap())];
        // One of its own for the editor. A drawer keeps its picture until there is
        // a new one, so a less sharp one after a jump would count as the video's.
        let mut editor = Renderer::new(SIZE.0, SIZE.1, Format::Bgrx, look.cursors(SIZE)).unwrap();
        // In the video, and in the editor after a jump.
        let (mut most, mut out) = ([(0, String::new()), (0, String::new())], vec![]);
        let mut judge = |out: &[u8], what: &str, t: i64| {
            let m = magenta(out);
            let most = &mut most[usize::from(what == "jump")];
            if m > most.0 {
                let at = out.as_chunks::<4>().0.iter().position(|p| magenta(&p[..]) == m).unwrap() as u32;
                *most = (m, format!("{what} at {} ms, {} {}", t / 1_000_000, at % SIZE.0, at / SIZE.0));
            }
        };
        let frames = look.cuts().length() * 60 / S;
        for n in 0..frames {
            let t = n * S / 60;
            let scene = look.scene(t, SIZE);
            let shot = player.show(&look, t, &scene).unwrap();
            // Both get the same picture, so the processor draws only some.
            for (d, what) in drawers.iter_mut().zip(["card", "processor"]).take(1 + usize::from(n % 4 == 0)) {
                d.draw(&scene, shot.screen, shot.new || what == "processor", None).unwrap();
                d.take(&mut out).unwrap();
                judge(&out, what, t);
            }
            // As in the editor: anywhere, with whatever can be shown at once.
            if n % 3 != 0 {
                continue;
            }
            let t = (n * 97 % frames) * S / 60;
            let scene = look.scene(t, SIZE);
            let shot = jumps.approach(&look, t, &scene, Some(Instant::now())).unwrap();
            editor.draw(&swoomo_render::Scene { source: shot.source, ..scene }, shot.screen, true, None).unwrap();
            editor.take(&mut out).unwrap();
            judge(&out, "jump", t);
        }
        most
    };
    std::thread::scope(|scope| {
        let see = &see;
        let work: Vec<_> = all.iter().map(|(name, plain)| scope.spawn(move || (name, kinds.map(|k| see(plain, k))))).collect();
        for w in work {
            let (name, worst) = w.join().unwrap();
            println!("{name}: most magenta without a mask {:?}, with a cover {:?}, pixels {:?}, blur {:?}", worst[0], worst[1], worst[2], worst[3]);
            assert!(worst[0].iter().all(|w| w.0 > 150), "{name}");
            // The small copy is compressed twice, which leaves a faint stain beside
            // the mask, but not under it. It is never in a video.
            assert!(worst[1][0].0 < 12 && worst[1][1].0 < 25, "{name}");
            assert!(worst[2..].iter().flatten().all(|w| w.0 < 45), "{name}");
        }
    });
    let edit = Edit { items: vec![mask(Kind::Cover)], ..all[1].1.clone() };
    let mp4 = dir.path().join("secret.mp4");
    swoomo_export::export(&p, &edit, &Settings { lines: Some(360), fps: 60, quality: Quality::High }, &mp4, |_| true).unwrap();
    let mut most = 0;
    assert_eq!(each_picture(&mp4, (640, 360), |_, f| most = most.max(magenta(f))), 150);
    println!("in the finished file: {most}");
    assert!(most < 12, "{most}");
    // E20. What was cut out is not under a title card either, at any moment
    // while it comes or goes, or after a jump.
    let card = |ms: i64, words: &str| Clip::from(Title { background: ([60; 3], [110; 3]), ..card(ms, words) });
    let cards = vec![clip(3, 8, 1.0), card(700, "One"), card(600, "Two"), clip(17, 25, 1.0)];
    let worst = see(&Edit { clips: cards.clone(), ..grey.clone() }, None);
    println!("cut out beside two title cards: {worst:?}");
    assert!(worst[0].0 < 12 && worst[1].0 < 25);
    // And one between two halves of it is masked as they are.
    let cards = vec![clip(3, 12, 1.0), card(700, "One"), clip(12, 25, 1.0)];
    assert!(see(&Edit { clips: cards.clone(), ..grey.clone() }, None)[0].0 > 150);
    assert!(see(&Edit { clips: cards, ..grey.clone() }, Some(Kind::Cover))[0].0 < 12);
    // U1. The row can be hidden, and then the masks are gone. The export says so.
    let hidden = Edit { rows: Rows { items: Row { hidden: true, locked: false }, ..Rows::default() }, ..edit };
    let look = Look::new(&movie, &hidden).unwrap();
    let scene = look.scene(6 * S / 5, SIZE);
    let shot = movie.player().show(&look, 6 * S / 5, &scene).map(|s| s.screen.clone()).unwrap();
    let swoomo_media::Frame::Yuv(y) = shot else { panic!() };
    let mut i = Image::default();
    y.to_image(&mut i).unwrap();
    assert!(magenta(&i.data) > 150);
}

/// E10: the light is where it was put, also in zooms, in crops and beside the
/// camera, and it goes along with the pointer.
#[test]
fn e10_the_light_stands_where_it_was_put() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[3000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let light = Item { start: ms(500), end: ms(2500), x: 0.4, y: 0.3, width: 0.2, height: 0.25, form: Form::Box, comes: Comes::AtOnce, ..Item::default() };
    let zooms = Some(vec![ZoomPart { start: ms(1000), end: ms(2200), level: 2.0, x: 0.5, y: 0.4, stay: true, ..ZoomPart::default() }]);
    let crop = Some(Crop { x: 0.1, y: 0.2, width: 0.7, height: 0.7 });
    let mut checked = 0;
    let shapes = [None, Some((9, 16)), Some((3, 1))];
    for (crop, view, shape) in [(None, View::Screen), (crop, View::Small), (None, View::Split), (crop, View::Split)].iter().flat_map(|(c, v)| shapes.map(|s| (*c, *v, s))) {
        for follow in [false, true] {
            let edit = Edit { crop, shape, camera: views(&[(0, view)]), zooms: zooms.clone(), items: vec![Item { follow, ..light }], ..Edit::default() };
            let look = Look::new(&movie, &edit).unwrap();
            let size = movie.size(&edit, None);
            let shape = movie.shape(None);
            for n in 0..movie.length() * 60 / 1_000_000_000 {
                let t = n * 1_000_000_000 / 60;
                let s = look.scene(t, size);
                if !(ms(500)..ms(2500)).contains(&t) {
                    assert_eq!((s.dim, s.lights.len()), (0.0, 0));
                    continue;
                }
                // Back from the video to the recording.
                let (picture, l) = (s.card.shrink(s.inset), s.lights[0].area);
                let k = s.source.width / picture.width;
                let own = ((l.x - picture.x) * k + s.source.x, (l.y - picture.y) * k + s.source.y, l.width * k, l.height * k);
                let held = look.held(t).unwrap();
                let at = if follow { held.mouse.map(|m| (m.0 - 0.1, m.1 - 0.125)).unwrap() } else { (0.4, 0.3) };
                let want = (at.0 * shape.0, at.1 * shape.1, 0.2 * shape.0, 0.25 * shape.1);
                for (a, b) in [(own.0, want.0), (own.1, want.1), (own.2, want.2), (own.3, want.3)] {
                    assert!((a - b).abs() < 0.6, "{view:?} {:?} {follow} {t}: {own:?} {want:?}", edit.shape);
                }
                if let (true, Some(c)) = (follow, s.cursor) {
                    assert!((l.x + l.width / 2.0 - c.x).abs() < 1.0 && (l.y + l.height / 2.0 - c.y).abs() < 1.0);
                }
                // The handles in the editor lie on it.
                let x = (held.whole.x + at.0 * held.whole.width) * s.view.width + s.view.x;
                assert!((x - l.x).abs() < 0.6, "{view:?} {t}: {x} {l:?}");
                checked += 1;
            }
        }
    }
    println!("{checked} pictures checked");
    assert!(checked > 800);
}

/// Z5: the glass makes the right spot larger, in zooms, crops, shapes and beside
/// the camera. At the pointer, it always has the same size, and at a spot, it
/// always shows the same.
#[test]
fn z5_the_glass_stands_where_it_was_put() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[3000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    assert!(movie.has_pointer());
    let ms = |v: i64| v * 1_000_000;
    let glass = Item { start: ms(500), end: ms(2500), x: 0.5, y: 0.45, kind: Kind::Magnify, comes: Comes::AtOnce, ..Item::default() };
    let zooms = Some(vec![ZoomPart { start: ms(1000), end: ms(2200), level: 2.0, x: 0.5, y: 0.4, stay: true, ..ZoomPart::default() }]);
    let crop = Some(Crop { x: 0.1, y: 0.2, width: 0.7, height: 0.7 });
    let (mut checked, mut gone, whole) = (0, 0, movie.shape(None));
    let shapes = [None, Some((9, 16)), Some((3, 1))];
    for (crop, view, shape) in [(None, View::Screen), (crop, View::Small), (None, View::Split), (crop, View::Split)].iter().flat_map(|(c, v)| shapes.map(|s| (*c, *v, s))) {
        for follow in [false, true] {
            let edit = Edit { crop, shape, camera: views(&[(0, view)]), zooms: zooms.clone(), items: vec![Item { follow, ..glass }], ..Edit::default() };
            let look = Look::new(&movie, &edit).unwrap();
            let size = movie.size(&edit, None);
            let mut shown: Vec<f32> = vec![];
            for n in 0..movie.length() * 60 / 1_000_000_000 {
                let t = n * 1_000_000_000 / 60;
                let s = look.scene(t, size);
                if !(ms(500)..ms(2500)).contains(&t) {
                    assert_eq!(s.lenses.len(), 0);
                    continue;
                }
                let held = look.held(t).unwrap();
                let at = if follow { held.mouse.unwrap() } else { (0.5, 0.45) };
                // Its middle was cropped away, or lies behind the edge of its place.
                let Some(l) = s.lenses.first() else {
                    gone += 1;
                    continue;
                };
                let picture = s.card.shrink(s.inset);
                let k = s.source.width / picture.width;
                let own = ((l.x - picture.x) * k + s.source.x, (l.y - picture.y) * k + s.source.y);
                assert!((own.0 - at.0 * whole.0).abs() < 0.6 && (own.1 - at.1 * whole.1).abs() < 0.6, "{view:?} {shape:?} {follow} {t}: {own:?} {at:?}");
                if let (true, Some(c)) = (follow, s.cursor) {
                    assert!((l.x - c.x).abs() < 1.0 && (l.y - c.y).abs() < 1.0);
                }
                // From side to side in the video, and of the recording.
                let zoom = size.0 as f32 / s.view.width;
                shown.push(if follow { l.radius * zoom } else { l.radius * k });
                // The circle in the editor lies on it.
                let by = if follow { held.level / held.close } else { held.level };
                assert!((size.0.min(size.1) as f32 * 0.15 * by - l.radius * zoom).abs() < 0.6, "{view:?} {shape:?} {follow} {t}: {l:?} {held:?}");
                checked += 1;
            }
            let (least, most) = shown.iter().fold((f32::MAX, 0f32), |(a, b), v| (a.min(*v), b.max(*v)));
            assert!(shown.is_empty() || most - least < 0.02 * most, "{view:?} {shape:?} {follow}: {least} to {most}");
        }
    }
    println!("{checked} pictures checked, in {gone} its middle was not there");
    assert!(checked > 1500);
}

/// E18, E19: texts and shapes stay within one pixel of their place in every
/// zoom, view and crop, at every size of the video. Those that do not move with
/// the picture never leave their place, and the editor's handles lie on both.
#[test]
fn e18_e19_everything_stands_within_one_pixel_of_its_place() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[3000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let shape = movie.shape(None);
    // The same on all sides, so the middle of what is drawn is its place.
    let ring = Note { start: ms(200), end: ms(2800), x: 0.43, y: 0.37, comes: Motion::None, goes: Motion::None, ..Note::new(NoteKind::Circle, shape.0 / shape.1) };
    let boxed = Note { x: 0.6137, y: 0.5519, fill: 0.5, width: 0.05, height: 0.05, kind: NoteKind::Box, ..ring.clone() };
    let still = Note { moves: false, x: 0.2503, y: 0.71, ..boxed.clone() };
    let words = Note { words: "Publish".into(), kind: NoteKind::Text, width: 0.0, x: 0.5, y: 0.45, style: TextStyle::Label, color: [255; 3], ..ring.clone() };
    let notes = vec![ring, boxed, still, words];
    let zooms = Some(vec![ZoomPart { start: ms(700), end: ms(1500), level: 1.8, x: 0.5, y: 0.4, stay: true, ..ZoomPart::default() }, ZoomPart { start: ms(1700), end: ms(2600), level: 4.0, x: 0.6, y: 0.5, ..ZoomPart::default() }]);
    let crop = Some(Crop { x: 0.1, y: 0.2, width: 0.7, height: 0.7 });
    let (mut checked, mut worst, mut closest) = (0, 0f32, 0f32);
    for (crop, view, lines) in [(None, View::Screen, 1080), (crop, View::Small, 720), (None, View::Split, 1080), (crop, View::Split, 480), (None, View::Small, 2160)] {
        let edit = Edit { crop, camera: views(&[(0, view)]), zooms: zooms.clone(), notes: notes.clone(), ..Edit::default() };
        let look = Look::new(&movie, &edit).unwrap();
        let size = movie.size(&edit, Some(lines));
        for n in 0..movie.length() * 30 / 1_000_000_000 {
            let t = n * 1_000_000_000 / 30;
            let s = look.scene(t, size);
            if !(ms(200)..ms(2800)).contains(&t) {
                assert_eq!((s.notes.len(), look.notes(t).len()), (0, 0));
                continue;
            }
            assert_eq!(s.notes.len(), notes.len(), "{view:?} {t}");
            let held = look.notes(t);
            for (i, (n, at)) in notes.iter().zip(&s.notes).enumerate() {
                let (image, a) = (&at.image, at.area);
                let (mut l, mut t0, mut r, mut b) = (u32::MAX, u32::MAX, 0, 0);
                for (j, _) in image.rgba.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 127) {
                    let (x, y) = (j as u32 % image.width, j as u32 / image.width);
                    (l, t0, r, b) = (l.min(x), t0.min(y), r.max(x + 1), b.max(y + 1));
                }
                let k = (a.width / image.width as f32, a.height / image.height as f32);
                let is = (a.x + l as f32 * k.0, a.y + t0 as f32 * k.1, a.x + r as f32 * k.0, a.y + b as f32 * k.1);
                let want = if n.moves {
                    // From the recording to the video, without the code that puts it there.
                    let (picture, z) = (s.card.shrink(s.inset), size.0 as f32 / s.view.width);
                    let place = |part: f32, whole: f32, from: f32, k: f32, to: f32, view: f32| ((part * whole - from) * k + to - view) * z;
                    (place(n.x, shape.0, s.source.x, picture.width / s.source.width, picture.x, s.view.x), place(n.y, shape.1, s.source.y, picture.height / s.source.height, picture.y, s.view.y))
                } else {
                    (n.x * size.0 as f32, n.y * size.1 as f32)
                };
                let off = ((is.0 + is.2) / 2.0 - want.0).abs().max(((is.1 + is.3) / 2.0 - want.1).abs());
                worst = worst.max(off);
                closest = closest.max(k.0.max(k.1));
                assert!(off < 1.0, "{i} {view:?} {lines} {t}: {is:?} instead of {want:?}");
                // It is sharp in every zoom: never larger than it was drawn.
                assert!(k.0 <= 1.02 && k.1 <= 1.02, "{i} {view:?} {t}: {k:?}");
                let h = held.iter().find(|h| h.0 == i).unwrap().1;
                let (h, w) = ((h.x * size.0 as f32, h.y * size.1 as f32, (h.x + h.width) * size.0 as f32, (h.y + h.height) * size.1 as f32), 1.6 * lines as f32 / 1080.0);
                assert!((h.0 - is.0).abs() < w.max(1.6) && (h.1 - is.1).abs() < w.max(1.6) && (h.2 - is.2).abs() < w.max(1.6) && (h.3 - is.3).abs() < w.max(1.6), "{i} {view:?} {lines} {t}: {h:?} {is:?}");
                checked += 1;
            }
        }
    }
    println!("{checked} places checked, at most {worst:.2} pixels away");
    assert!(checked > 1000);
}

/// E18: only the row and the time decide whether something shows, and a missing
/// font or picture is found before the export.
#[test]
fn e18_e19_hidden_cut_and_missing_ones() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record(dir.path(), Fake::default(), None, &[2000]);
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let text = Note { start: ms(500), end: ms(1500), words: "Hello".into(), font: "No Such Font".into(), ..Note::default() };
    let gone = Note { file: "7.png".into(), ..Note::new(NoteKind::Picture, 1.0) };
    let edit = Edit { notes: vec![text.clone(), gone, Note { words: "a\u{10FFFE}".into(), font: String::new(), ..text }], ..Edit::default() };
    let missing = movie.notes().missing(&edit);
    assert_eq!(missing, [swoomo_export::Missing::Font("No Such Font".into()), swoomo_export::Missing::Picture("7.png".into()), swoomo_export::Missing::Letters("a\u{10FFFE}".into())]);
    let size = movie.size(&edit, None);
    let count = |edit: &Edit, t: i64| Look::new(&movie, edit).unwrap().scene(ms(t), size).notes.len();
    assert_eq!([count(&edit, 400), count(&edit, 1000), count(&edit, 1600)], [0, 2, 0]);
    let hidden = Edit { rows: Rows { notes: Row { hidden: true, locked: false }, ..Rows::default() }, ..edit.clone() };
    assert_eq!((count(&hidden, 1000), movie.notes().missing(&hidden).len()), (0, 0));
    // The first second is cut out: it shows earlier, and without its start.
    let cut = Edit { clips: vec![Clip::new(ms(1000), ms(2000), 1.0)], ..edit };
    assert_eq!([count(&cut, 250), count(&cut, 600)], [2, 0]);
}

/// C10. Shortcuts stand whole in the video, in every place, size and shape, and
/// zooms leave them alone.
#[test]
fn c10_pressed_keys_stand_whole_in_the_video() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record_all(dir.path(), Fake::default(), None, &[2600], None, Some(swoomo_recorder::Keys { alone: false, without: vec![] }));
    let movie = Movie::open(&p).unwrap();
    assert!(movie.has_keys() && movie.presses().len() >= 2, "{:?}", movie.presses());
    let first = movie.presses()[0].t;
    let zooms = Some(vec![ZoomPart { start: 0, end: first + 700_000_000, level: 3.0, x: 0.1, y: 0.1, stay: true, ..ZoomPart::default() }]);
    let mut checked = 0;
    for (place, i) in KeyPlace::ALL.into_iter().zip(0..) {
        for (style, size, shape) in [(KeyStyle::Drawn, 1.0, None), (KeyStyle::Label, 2.0, Some((9, 16))), (KeyStyle::Drawn, 2.0, Some((9, 16))), (KeyStyle::Label, 0.5, None)] {
            let edit = Edit { keys: KeyLook { style, size, place, dark: style.is_dark(), ..KeyLook::default() }, shape, zooms: zooms.clone(), ..Edit::default() };
            let look = Look::new(&movie, &edit).unwrap();
            let size = movie.size(&edit, Some(720));
            assert_eq!(look.scene(first - 50_000_000, size).notes.len(), 0);
            for t in [first + 60_000_000, first + 500_000_000] {
                let s = look.scene(t, size);
                let [n] = &s.notes[..] else { panic!("{} at once", s.notes.len()) };
                let (im, a) = (&n.image, n.area);
                let k = (a.width / im.width as f32, a.height / im.height as f32);
                let (mut l, mut t0, mut r, mut b) = (f32::MAX, f32::MAX, 0f32, 0f32);
                for (j, _) in im.rgba.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] > 200) {
                    let (x, y) = (a.x + (j as u32 % im.width) as f32 * k.0, a.y + (j as u32 / im.width) as f32 * k.1);
                    (l, t0, r, b) = (l.min(x), t0.min(y), r.max(x), b.max(y));
                }
                let (w, h) = (size.0 as f32, size.1 as f32);
                assert!(n.above && l > 0.02 * w && t0 > 0.02 * h && r < 0.98 * w && b < 0.98 * h, "{place:?} {style:?}: {l} {t0} {r} {b} in {size:?}");
                // It is where it was asked to be.
                let (x, y) = ((l + r) / 2.0 / w, (t0 + b) / 2.0 / h);
                assert!((y < 0.5) == (i < 3) && (i % 3 != 1 || (x - 0.5).abs() < 0.01) && (i % 3 != 0 || x <= 0.51) && (i % 3 != 2 || x >= 0.49), "{place:?}: {x} {y}");
                checked += 1;
            }
            let hidden = Edit { rows: Rows { keys: Row { hidden: true, locked: false }, ..Rows::default() }, ..edit.clone() };
            assert_eq!(Look::new(&movie, &hidden).unwrap().scene(first + 500_000_000, size).notes.len(), 0);
        }
    }
    assert_eq!(checked, 48);
}

/// E20: a thousand cards come, move and go, and everything else in the video is
/// as it was: zooms, clicks, the camera, texts and lights only wait. The editor's
/// bars and handles agree.
#[test]
fn e20_a_card_makes_everything_wait_and_changes_nothing_else() {
    const S: i64 = 1_000_000_000;
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[4000, 2000], Some(camera));
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let light = Item { start: ms(700), end: ms(2100), follow: true, ..Item::default() };
    let notes = vec![Note { start: ms(300), end: ms(5000), words: "Hello".into(), ..Note::default() }, Note { start: ms(2500), end: ms(3500), moves: false, ..Note::new(NoteKind::Arrow, 1.8) }];
    let zoom = |start: i64, end: i64| ZoomPart { start: ms(start), end: ms(end), ..ZoomPart::default() };
    let usual = Edit { camera: views(&[(0, View::Small), (1500, View::Split), (3000, View::Screen), (4500, View::Small)]), items: vec![light], notes, ..Edit::default() };
    let length = movie.length();
    // The automatic zooms, and three by hand. Some parts are cut out, one is fast.
    let clips = vec![Clip::new(0, ms(1800), 1.0), Clip::new(ms(2000), ms(3300), 2.0), Clip::new(ms(3300), length, 1.0)];
    let all = [usual.clone(), Edit { clips, zooms: Some(vec![zoom(400, 1100), zoom(1700, 2400), zoom(3200, 5200)]), ..usual }];
    let (mut compared, mut changes) = (0, 0);
    for edit in all {
        let (size, was) = (movie.size(&edit, Some(720)), Look::new(&movie, &edit).unwrap());
        let shown = in_video(&movie.zooms(&edit), was.cuts());
        assert!(shown.len() > 1);
        let mut random = random(11);
        let mut c = movie.cuts(&edit);
        for n in 1..=500 {
            let cards: Vec<usize> = (0..c.clips().len()).filter(|i| c.clips()[*i].is_card()).collect();
            let one = cards.get(random(cards.len() as i64) as usize);
            match (random(3), one) {
                (0, Some(i)) => assert!(c.remove(*i)),
                (1, Some(i)) => drop(c.move_title(*i, random(c.length() + S))),
                _ if cards.len() < 12 => drop(c.add_title(random(c.length() + S), card(500 + random(2000), "Part 2"))),
                _ => {}
            }
            changes += 1;
            if n % 25 != 0 {
                continue;
            }
            let look = Look::new(&movie, &Edit { clips: c.to_clips(), ..edit.clone() }).unwrap();
            let run = |r: Range<i64>| c.run(r.start)..c.run(r.end);
            let bars: Vec<_> = in_video(&movie.zooms(&edit), &c).into_iter().map(|(i, r)| (i, run(r))).collect();
            assert!(bars.len() == shown.len() && bars.iter().zip(&shown).all(|(a, b)| a.0 == b.0 && (a.1.start - b.1.start).abs() < 20 && (a.1.end - b.1.end).abs() < 20), "{bars:?} {shown:?}");
            for k in 0..80 {
                let t = if k % 2 == 0 { random(c.length()) } else { c.wait(random(was.cuts().length())) };
                let (now, before) = (look.scene(t, size), was.scene(c.run_under(t), size));
                if c.card_at(t).is_some() {
                    // What lies under it is a moment beside it, and nothing there
                    // can be chosen.
                    let own = now.notes.len() - before.notes.len();
                    assert!((0..=4).contains(&own) && close(&swoomo_render::Scene { notes: now.notes[..before.notes.len()].to_vec(), ..now }, &before), "{t}");
                    assert!(look.held(t).is_none() && look.ground(t).is_none() && look.small_box(t).is_none() && look.notes(t).is_empty() && look.title(t).is_some());
                    continue;
                }
                assert!(close(&now, &before), "{t}: {now:?} {before:?}");
                let (a, b) = (look.notes(t), was.notes(c.run(t)));
                assert!(a.len() == b.len() && look.small_box(t).is_some() == was.small_box(c.run(t)).is_some() && look.title(t).is_none());
                assert!((look.held(t).unwrap().level - was.held(c.run(t)).unwrap().level).abs() < 1e-3 && look.ground(t) == was.ground(c.run(t)));
                compared += 1;
            }
        }
        while let Some(i) = c.clips().iter().position(Clip::is_card) {
            assert!(c.remove(i));
        }
        assert_eq!(c, *was.cuts());
    }
    println!("{changes} changes, {compared} pictures compared");
    assert!(compared > 500);
}

/// Cuts can round a few nanoseconds away.
fn close(a: &swoomo_render::Scene, b: &swoomo_render::Scene) -> bool {
    let near = |a: swoomo_render::Area, b: swoomo_render::Area| [(a.x, b.x), (a.y, b.y), (a.width, b.width), (a.height, b.height)].iter().all(|(a, b)| (a - b).abs() < 0.01);
    let camera = match (&a.camera, &b.camera) {
        (Some(a), Some(b)) => near(a.area, b.area) && (a.alpha - b.alpha).abs() < 1e-3,
        (a, b) => a.is_some() == b.is_some(),
    };
    let cursor = match (a.cursor, b.cursor) {
        (Some(a), Some(b)) => (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01 && a.image == b.image && (a.scale - b.scale).abs() < 1e-3 && (a.alpha - b.alpha).abs() < 1e-3,
        (a, b) => a.is_some() == b.is_some(),
    };
    let notes = a.notes.len() == b.notes.len() && a.notes.iter().zip(&b.notes).all(|(a, b)| near(a.area, b.area) && (a.alpha - b.alpha).abs() < 1e-3 && a.above == b.above);
    let lights = a.lights.len() == b.lights.len() && (a.dim - b.dim).abs() < 1e-3 && a.lights.iter().zip(&b.lights).all(|(a, b)| near(a.area, b.area));
    let glass = |l: &swoomo_render::Lens| swoomo_render::Area::new(l.x, l.y, l.radius, l.alpha);
    let lenses = a.lenses.len() == b.lenses.len() && a.lenses.iter().zip(&b.lenses).all(|(a, b)| near(glass(a), glass(b)) && (a.level - b.level).abs() < 0.01);
    near(a.view, b.view) && near(a.card, b.card) && near(a.source, b.source) && a.rings.len() == b.rings.len() && camera && cursor && notes && lights && lenses
}

/// E20: the finished file and the editor show the same card, drawn by the
/// graphics card or the processor. It has the colours that were chosen, and
/// while it comes and goes, the right pictures are under it.
#[test]
fn e20_a_card_looks_the_same_everywhere() {
    const S: i64 = 1_000_000_000;
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record(dir.path(), Fake::default(), None, &[3000]);
    let movie = Movie::open(&p).unwrap();
    let ms = |v: i64| v * 1_000_000;
    let (one, two) = (Title { background: ([200, 40, 90], [20, 90, 220]), ..card(1000, "Part 2") }, Title { background: ([240; 3], [180; 3]), text: Note { color: [20; 3], comes: Motion::Slide, goes: Motion::Pop, ..Title::default().text }, ..card(800, "") });
    let two = Title { text: Note { words: "Часть 3".into(), ..two.text.clone() }, ..two };
    // One second is cut out, and there two cards follow each other.
    let clips = vec![card(600, "Hello").into(), Clip::new(0, ms(1000), 1.0), one.clone().into(), two.into(), Clip::new(ms(2000), ms(2900), 1.0)];
    let edit = Edit { clips, ..Edit::plain() };
    let look = Look::new(&movie, &edit).unwrap();
    let out = dir.path().join("card.mp4");
    let settings = Settings { lines: None, fps: 60, quality: Quality::High };
    swoomo_export::export(&p, &edit, &settings, &out, |_| true).unwrap();
    let (size, mut player) = (movie.size(&edit, None), movie.player());
    let mut drawers = [Renderer::new(size.0, size.1, Format::Bgrx, look.cursors(size)).unwrap(), Renderer::Cpu(Cpu::new(size.0, size.1, Format::Bgrx, look.cursors(size)).unwrap())];
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (mut file, mut pair, mut seen) = (f64::MAX, f64::MAX, 0);
    let db = |a: &[u8], b: &[u8]| {
        let sum: f64 = a.iter().zip(b).enumerate().filter(|(i, _)| i % 4 != 3).map(|(_, (a, b))| (f64::from(*a) - f64::from(*b)).powi(2)).sum();
        10.0 * (255.0f64.powi(2) * (w * h * 3) as f64 / sum.max(1.0)).log10()
    };
    let mut numbers = std::collections::BTreeSet::new();
    let mut middle = vec![];
    let frames = each_picture(&out, (w, h), |n, frame| {
        let t = n as i64 * S / 60;
        let scene = look.scene(t, size);
        let shot = player.show(&look, t, &scene).unwrap();
        if look.cuts().card_at(t).is_some_and(|i| i > 0) {
            numbers.insert(numbered(&shot, &scene));
        }
        if n % 3 != 0 {
            return;
        }
        let drawn = drawers.each_mut().map(|d| {
            let mut mine = vec![];
            d.draw(&scene, shot.screen, true, None).unwrap();
            d.take(&mut mine).unwrap();
            mine
        });
        file = file.min(db(&drawn[0], frame)).min(db(&drawn[1], frame));
        pair = pair.min(db(&drawn[0], &drawn[1]));
        if t == ms(2100) {
            middle = drawn[1].clone();
        }
        seen += 1;
    });
    println!("{seen} of {frames} pictures compared: with the file at least {file:.1} dB, card and processor {pair:.1} dB");
    assert!(frames as i64 == look.cuts().length() * 60 / S && file > 33.0 && pair > 48.0);
    // Only the last picture before what is missing, and the first one after it.
    let of = |look: &Look, t: i64| { let s = look.scene(t, size); numbered(&movie.player().show(look, t, &s).unwrap(), &s) };
    let bare = Look::new(&movie, &Edit { clips: edit.clips.iter().filter(|c| !c.is_card()).cloned().collect(), ..edit.clone() }).unwrap();
    assert_eq!(numbers.into_iter().collect::<Vec<_>>(), [of(&bare, ms(1000) - 1), of(&bare, ms(1000))]);
    // The colours are those of a video's own background, away from the words.
    let (a, b) = one.background;
    let mut words = 0;
    for (i, c) in middle.as_chunks::<4>().0.iter().enumerate() {
        let k = ((i % w) as f32 + 0.5) / w as f32 / 2.0 + ((i / w) as f32 + 0.5) / h as f32 / 2.0;
        let want: [f32; 3] = std::array::from_fn(|c| f32::from(a[c]) * (1.0 - k) + f32::from(b[c]) * k);
        let off = (0..3).map(|j| (f32::from(c[2 - j]) - want[j]).abs()).fold(0.0, f32::max);
        if (h * 2 / 5..h * 3 / 5).contains(&(i / w)) {
            words += usize::from(c[..3].iter().all(|v| *v > 240));
        } else {
            assert!(off <= 1.6, "{} {}: {c:?} instead of {want:?}", i % w, i / w);
        }
    }
    assert!(words > 500, "{words}");
    // An empty card has no words to be shown, but what is missing for them counts.
    let lost = Edit { clips: vec![Title { text: Note { font: "No Such Font".into(), ..card(900, "a").text }, ..card(900, "a") }.into()], rows: Rows { notes: Row { hidden: true, locked: false }, ..Rows::default() }, ..Edit::plain() };
    assert_eq!(movie.notes().missing(&lost), [swoomo_export::Missing::Font("No Such Font".into())]);
}

/// R5: a damaged camera file costs the camera and nothing else.
#[test]
fn r5_a_broken_camera_file_does_not_stop_the_export() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let camera = swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, ..Default::default() });
    let p = record_with(dir.path(), Fake::default(), None, &[1500], Some(camera));
    let name = p.load().unwrap().sections[0].camera.clone().unwrap();
    let file = p.media(&name).unwrap();
    assert!(Movie::open(&p).unwrap().has_camera());
    let edit = Edit { camera: views(&[(0, View::Full)]), ..Edit::default() };
    // Pictures full of nonsense, then a file full of nonsense, then no file.
    let whole = std::fs::read(&file).unwrap();
    let mut bad = whole.clone();
    bad[4000..].chunks_mut(3).for_each(|c| c[0] ^= 0x5a);
    for data in [Some(bad), Some(vec![7; 5000]), Some(whole[..whole.len() / 2].to_vec()), None] {
        match data {
            Some(d) => std::fs::write(&file, d).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        let out = dir.path().join("broken.mp4");
        swoomo_export::export(&p, &edit, &Settings { lines: Some(180), fps: 30, quality: Quality::Small }, &out, |_| true).unwrap();
        assert!(std::fs::metadata(&out).unwrap().len() > 1000);
    }
}

/// A picture of the recording, and the number that is drawn into it. A smaller
/// one is enlarged again, so both have the number in the same place.
fn numbered(shot: &swoomo_export::Shot, scene: &swoomo_render::Scene) -> u32 {
    let mut decoded = Image::default();
    let p = match shot.screen {
        swoomo_media::Frame::Yuv(p) => {
            p.to_image(&mut decoded).unwrap();
            &decoded
        }
        swoomo_media::Frame::Bgrx(p) => p,
    };
    let k = (scene.source.width / shot.source.width).round() as usize;
    let (w, h) = (p.width as usize, p.height as usize);
    let large: Vec<u8> = (0..20.min(h * k)).flat_map(|y| (0..w * k).flat_map(move |x| [y / k * w + x / k])).flat_map(|i| p.data[i * 4..][..4].to_vec()).collect();
    read_marker(&large, w * k * 4)
}

/// E21: after a jump, the copy shows the right moment at once, and the original
/// follows. The work can stop anywhere, and damage costs only time.
#[test]
fn e21_the_small_copy_shows_the_same_moments() {
    let _alone = alone();
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    // The second section has odd halves.
    let fake = Fake { width: 1600, height: 900, resize: Some((200, 1502, 702)), ..Fake::default() };
    let p = record_with(dir.path(), fake, None, &[6500], None);
    let movie = Movie::open(&p).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let length = movie.length();

    // It stops in the middle of a piece, as if the editor had been closed.
    let copy = Small::open(&movie, Some(cache.path())).unwrap();
    assert_eq!(copy.done(), 0.0);
    let left = std::cell::Cell::new(200);
    copy.make(&movie, || length / 2, || left.replace(left.get() - 1) > 0);
    let half = copy.done();
    assert!(half > 0.0 && half < 1.0, "{half}");
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    assert_eq!(copy.done(), half, "what was finished counts");
    let of = |name: &str| std::fs::read_dir(cache.path()).unwrap().flatten().next().unwrap().path().join(name);
    let files = || std::fs::read_dir(of("")).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert!(!files().iter().any(|f| f.ends_with(".part")), "{:?}", files());

    let (mut player, mut direct) = (movie.player(), movie.player());
    player.use_small(copy.clone());
    // Every jump, also while only a part of the copy is there. Returns how many
    // came from it.
    let mut jumps = |player: &mut swoomo_export::Player, all: &Small, whole: bool| {
        let (mut from_copy, mut seed) = (0, 7_u64);
        let mut last = -1;
        for _ in 0..14 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let t = (seed >> 33) as i64 % (length / 1000) * 1000;
            let scene = look.scene(t, (1280, 720));
            let right = direct.show(&look, t, &scene).unwrap();
            let number = numbered(&right, &scene);
            let first = player.approach(&look, t, &scene, Some(Instant::now())).unwrap();
            if whole && !first.small {
                assert!(first.there || t > last && t - last < 40_000_000, "nothing came from the copy at {t}, after {last}");
            }
            if first.small {
                from_copy += 1;
                assert!(first.new && !first.there);
                assert_eq!(numbered(&first, &scene), number, "at {t}, with {}", all.done());
            }
            last = t;
            let mut tries = 0;
            let there = loop {
                let shot = player.approach(&look, t, &scene, Some(Instant::now() + Duration::from_millis(5))).unwrap();
                if shot.there {
                    break shot;
                }
                tries += 1;
                assert!(tries < 2000, "it does not arrive");
            };
            assert!(!there.small && there.screen == direct.show(&look, t, &scene).unwrap().screen, "the original follows, at {t}");
        }
        from_copy
    };
    let some = jumps(&mut player, &copy, false);
    copy.make(&movie, || 0, || true);
    assert_eq!(copy.done(), 1.0);
    let all = jumps(&mut player, &copy, true);
    assert!(some < all, "{some} and {all} came from the copy");

    // Someone jumps on while the original is still read, also to the other
    // section. The right moment shows each time, and nothing waits for it.
    for n in [1, 9, 2, 8, 3, 7, 7, 4] {
        let t = length * n / 10;
        let scene = look.scene(t, (1280, 720));
        let right = numbered(&movie.player().show(&look, t, &scene).unwrap(), &scene);
        for _ in 0..3 {
            let shot = player.approach(&look, t, &scene, Some(Instant::now())).unwrap();
            assert!(shot.small || shot.there, "at {t}");
            assert_eq!(numbered(&shot, &scene), right, "at {t}");
        }
    }

    // Damaged and missing pieces: the original shows, and nothing fails.
    for f in files().iter().filter(|f| f.ends_with(".mkv")) {
        let whole = std::fs::read(of(f)).unwrap();
        std::fs::write(of(f), &whole[..whole.len() / 2]).unwrap();
    }
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    player.use_small(copy.clone());
    let before = files().len();
    assert_eq!(jumps(&mut player, &copy, false), 0);
    // Which ones is not certain: on a busy computer, the recording gets more sections.
    assert!(files().len() < before, "a damaged piece is thrown away");
    // The jumps may have missed some. Only the first look at a damaged one finds out.
    files().iter().filter(|f| f.ends_with(".mkv")).for_each(|f| std::fs::remove_file(of(f)).unwrap());

    // The little pictures, with and without the copy.
    let without = Arc::new(Small::open(&movie, None).unwrap());
    without.make(&movie, || 0, || true);
    assert_eq!(without.done(), 0.0);
    let movie = Arc::new(movie);
    let mut glance = Glance::new(movie.clone(), without);
    let little = glance.at(length / 2, None, 90, true).unwrap();
    assert_eq!((little.image.height, little.image.data.len()), (90, little.image.width as usize * 90 * 4));
    let made = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    made.make(&movie, || 0, || true);
    let mut glance = Glance::new(movie.clone(), made);
    let crop = Some(Crop { x: 0.5, y: 0.5, width: 0.25, height: 0.5 });
    let (whole, part) = (glance.at(length / 4, None, 90, true).unwrap(), glance.at(length / 4, crop, 90, false).unwrap());
    assert!(whole.right && part.right);
    assert_eq!((whole.image.width, part.image.width), (160, 80));

    // Nothing of a deleted recording stays.
    swoomo_export::forget(&p, cache.path());
    assert_eq!(std::fs::read_dir(cache.path()).unwrap().count(), 0);
}

/// E6: the wave of a sound is loud where the sound is.
#[test]
fn e6_the_wave_shows_when_it_is_loud() {
    let _alone = alone();
    let (dir, cache) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let p = record_with(dir.path(), Fake::default(), None, &[3000], None);
    // Loud from 1.0 to 1.5 s, half as loud from 2.0 to 2.1 s, in one ear.
    let mut rec = p.load().unwrap();
    let mut w = WavWriter::create(&p.media("system.wav").unwrap(), 2, RATE).unwrap();
    let loud = |i: usize| match i as f64 / f64::from(RATE) {
        t if (1.0..1.5).contains(&t) => 32000,
        t if (2.0..2.1).contains(&t) => -16000,
        _ => 0,
    };
    w.write(&(0..3 * RATE as usize).flat_map(|i| [0, loud(i)]).collect::<Vec<i16>>()).unwrap();
    w.finish().unwrap();
    rec.sections[0].system = Some("system.wav".into());
    p.save(&rec).unwrap();
    let movie = Movie::open(&p).unwrap();
    let small = Small::open(&movie, Some(cache.path())).unwrap();
    for _ in ["made", "read again"] {
        let wave = Wave::open(&movie, small.dir(), Track::System, || true).unwrap().unwrap();
        let at = |a: i64, b: i64| wave.loudest(a * 1_000_000, b * 1_000_000);
        assert!(at(0, 990) < 0.01 && at(1010, 1015) > 0.95 && at(1510, 1990) < 0.01, "{} {} {}", at(0, 990), at(1010, 1015), at(1510, 1990));
        assert!((at(2010, 2090) - 0.49).abs() < 0.02 && at(2110, 2900) < 0.01 && at(0, 2900) > 0.95);
    }
    assert!(Wave::open(&movie, small.dir(), Track::Microphone, || true).unwrap().is_some());
}

/// C1: a desktop that cannot say where the pointer is. The recording works, says so,
/// and has no zooms that would only be guesses.
#[test]
fn c1_a_pointer_in_the_picture_stays_there() {
    let _alone = alone();
    let dir = tempfile::tempdir().unwrap();
    let p = record_with(dir.path(), Fake { pointer: false, ..Fake::default() }, None, &[2000], None);
    let r = p.load().unwrap();
    assert_eq!((r.cursor, r.clicks), (swoomo_project::CursorSource::InPicture, swoomo_project::ClickSource::None));
    let movie = Movie::open(&p).unwrap();
    assert!(!movie.is_import() && !movie.knows_pointer() && !movie.has_pointer() && !movie.has_clicks());
    let edit = Edit::default();
    assert!(movie.zooms(&edit).is_empty());
    let look = Look::new(&movie, &edit).unwrap();
    let size = movie.size(&edit, None);
    assert!((0..60).all(|n| look.scene(n * 33_000_000, size).cursor.is_none()));
}
