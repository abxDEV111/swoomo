use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_capture::{Fake, read_marker};
use swoomo_export::{FPS, export};
use swoomo_media::{Codec, H264Encoder, H264Settings, Image, MkvReader, MkvWriter, Packet};
use swoomo_project::{Backend, Event, Project, Recording, Rect, Section, Source, SourceKind, State, Track};
use swoomo_recorder::{DEFAULT_MIN_FREE, Options, Recorder, Sound};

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

fn source(crop: Option<Rect>) -> Source {
    Source { kind: SourceKind::Screen, name: "Fake".into(), crop }
}

fn record(dir: &Path, fake: Fake, crop: Option<Rect>, parts: &[u64]) -> Project {
    let r = Recorder::arm(Options {
        parent: dir.to_owned(),
        name: "Test".into(),
        capture: Box::new(fake),
        backend: Backend::Fake,
        source: source(crop),
        microphone: Some(Sound::Fake { fast_ppm: 0 }),
        system: None,
        min_free: DEFAULT_MIN_FREE,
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
    assert!(std::fs::read_dir(p.dir().join("cache")).unwrap().next().is_none(), "unfinished files were left behind");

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
    assert!(std::fs::read_dir(p.dir().join("cache")).unwrap().next().is_none());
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
        };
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
}
