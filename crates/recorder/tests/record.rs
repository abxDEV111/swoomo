use std::path::Path;
use std::time::Duration;
use swoomo_audio::WavReader;
use swoomo_capture::{Fake, now_ns, read_marker};
use swoomo_media::{Decoder, Image, MkvReader};
use swoomo_project::{Backend, Event, Project, Recording, Source, SourceKind, State, Track};
use swoomo_recorder::{DEFAULT_MAX_FILE, DEFAULT_MIN_FREE, Ended, Options, Recorder, Sound, Warning, recover};

fn options(parent: &Path, fake: Fake) -> Options {
    Options {
        parent: parent.to_owned(),
        name: "Test".into(),
        capture: Box::new(fake),
        backend: Backend::Fake,
        source: Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None },
        microphone: Some(Sound::Fake { fast_ppm: 0 }),
        system: Some(Sound::Fake { fast_ppm: 200 }),
        camera: None,
        keys: None,
        min_free: DEFAULT_MIN_FREE,
        max_file: DEFAULT_MAX_FILE,
    }
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// The number drawn in each picture, and its time on the recording clock.
fn pictures(p: &Project, r: &Recording) -> Vec<Vec<(u32, i64)>> {
    r.sections
        .iter()
        .map(|s| {
            let mut m = MkvReader::open(&p.media(&s.screen).unwrap()).unwrap();
            assert_eq!((m.width, m.height), (s.width, s.height));
            let mut d = Decoder::new(m.codec, &m.private).unwrap();
            let (mut img, mut out) = (Image::default(), vec![]);
            while let Some(k) = m.next_packet().unwrap() {
                d.decode(&k.data, &mut img).unwrap();
                out.push((read_marker(&img.data, img.width as usize * 4), s.start_ns + k.t));
            }
            out
        })
        .collect()
}

/// Checks a finished project: sound fills every section, without gaps.
fn check_sound(p: &Project, r: &Recording) {
    let events: Vec<Event> = p.events().unwrap().collect();
    for (i, s) in r.sections.iter().enumerate() {
        for (track, name) in [(Track::Microphone, &s.microphone), (Track::System, &s.system)] {
            let mut w = WavReader::open(&p.media(name.as_ref().unwrap()).unwrap()).unwrap();
            let mut samples = vec![0; w.samples as usize];
            assert_eq!(w.read(&mut samples).unwrap(), samples.len());
            // Fake samples count up, so any gap or repeat shows.
            assert!(samples.windows(2).all(|v| (i32::from(v[0]) + 1) % 30_000 == i32::from(v[1])), "sound has a gap");
            let want = (s.end_ns.unwrap() - s.start_ns) as f64 / 1e9 * 48_000.0;
            assert!((samples.len() as f64 - want).abs() < 48.0 * 5.0, "section {i}: {} samples, {want:.0} wanted", samples.len());
            let clocks = events.iter().filter(|e| matches!(e, Event::Clock { track: t, section, .. } if *t == track && *section == i as u32));
            assert!(clocks.count() >= 1, "section {i} has no clock reading");
        }
    }
}

#[test]
fn records_picture_cursor_clicks_and_sound() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(options(dir.path(), Fake::default())).unwrap();
    sleep(300);
    r.begin();
    sleep(2500);
    let live = r.status();
    assert_eq!(live.state, swoomo_recorder::State::Recording);
    assert!(live.microphone.is_some() && live.recorded_ns > 2_000_000_000, "{live:?}");
    let p = r.project().clone();
    let done = r.stop().unwrap();
    assert_eq!((done.ended, done.dropped, done.warnings), (Some(Ended::Stopped), 0, vec![]));

    let rec = p.load().unwrap();
    assert_eq!((rec.state, rec.sections.len()), (State::Finished, 1));
    let pics = &pictures(&p, &rec)[0];
    assert!((145..=156).contains(&pics.len()), "{} pictures in 2.5 s", pics.len());
    let wrong = pics.windows(2).find(|w| w[1].0 != w[0].0 + 1 || w[1].1 <= w[0].1);
    assert_eq!(wrong, None, "pictures out of order");
    check_sound(&p, &rec);

    let events: Vec<Event> = p.events().unwrap().collect();
    let (start, end) = (rec.sections[0].start_ns, rec.sections[0].end_ns.unwrap());
    let times = events.iter().filter_map(|e| match e {
        Event::Cursor { t, .. } | Event::Click { t, .. } => Some(*t),
        _ => None,
    });
    assert!(times.clone().all(|t| t >= start && t <= end + 20_000_000));
    assert!(times.count() > 140);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::CursorImage { .. })).count(), 1);
    assert!((2..=3).contains(&events.iter().filter(|e| matches!(e, Event::Click { .. })).count()));
    assert!(p.cursor_image(1).exists());
}

#[test]
fn r10_three_pauses_leave_no_gap() {
    let dir = tempfile::tempdir().unwrap();
    // Still pictures: after a pause nothing new arrives, yet a picture is needed.
    let r = Recorder::arm(options(dir.path(), Fake { still: 110, ..Fake::default() })).unwrap();
    sleep(400);
    for _ in 0..3 {
        r.begin();
        sleep(500);
        r.pause();
        sleep(300);
    }
    r.begin();
    sleep(500);
    let p = r.project().clone();
    let done = r.stop().unwrap();
    let rec = p.load().unwrap();
    assert_eq!(rec.sections.len(), 4);
    let length: i64 = rec.sections.iter().map(|s| s.end_ns.unwrap() - s.start_ns).sum();
    assert_eq!(length, done.recorded_ns);
    assert!((1_950_000_000..2_150_000_000).contains(&length), "{length}");
    for (s, pics) in rec.sections.iter().zip(pictures(&p, &rec)) {
        assert!(pics[0].1 - s.start_ns < 20_000_000, "a section must start with a picture");
    }
    check_sound(&p, &rec);
    // Nothing from the pauses is kept, and each section starts with the pointer.
    let events: Vec<Event> = p.events().unwrap().collect();
    for e in &events {
        if let Event::Cursor { t, .. } | Event::Click { t, .. } = e {
            assert!(rec.sections.iter().any(|s| *t >= s.start_ns && *t <= s.end_ns.unwrap() + 20_000_000), "event in a pause");
        }
    }
    for s in &rec.sections {
        assert!(events.iter().any(|e| matches!(e, Event::Cursor { t, .. } if *t == s.start_ns)));
    }
}

#[test]
fn r2_a_new_size_starts_a_new_section() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(options(dir.path(), Fake { resize: Some((60, 500, 301)), ..Fake::default() })).unwrap();
    r.begin();
    sleep(2000);
    let p = r.project().clone();
    r.stop().unwrap();
    let rec = p.load().unwrap();
    let sizes: Vec<_> = rec.sections.iter().map(|s| (s.width, s.height)).collect();
    assert_eq!(sizes, [(640, 360), (500, 301)]);
    assert_eq!(rec.sections[0].end_ns.unwrap(), rec.sections[1].start_ns);
    let all: Vec<_> = pictures(&p, &rec).concat();
    assert!(all.windows(2).all(|w| w[1].0 == w[0].0 + 1), "a picture was lost at the change");
    check_sound(&p, &rec);
}

#[test]
fn low_disk_warns_then_saves_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let free = rustix::fs::statvfs(dir.path()).map(|s| s.f_bavail * s.f_frsize).unwrap();
    let start = |min_free| {
        let r = Recorder::arm(Options { min_free, ..options(dir.path(), Fake::default()) }).unwrap();
        r.begin();
        sleep(2500);
        r
    };
    let r = start(free / 3);
    let s = r.status();
    assert!(matches!(s.warnings[..], [Warning::LowDisk { .. }]) && s.ended.is_none(), "{s:?}");
    drop(r);

    assert!(Recorder::arm(Options { min_free: u64::MAX / 8, ..options(dir.path(), Fake::default()) }).is_err());
    let projects = || std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(projects(), 1, "a refused recording must not leave a folder");

    // Something else fills the disk while recording.
    let r = start(free - 600_000_000);
    assert!(r.status().ended.is_none());
    let big = std::fs::File::create(dir.path().join("big")).unwrap();
    rustix::fs::fallocate(&big, rustix::fs::FallocateFlags::empty(), 0, 1_200_000_000).unwrap();
    sleep(3500);
    assert_eq!(r.status().ended, Some(Ended::DiskFull));
    let rec = r.project().load().unwrap();
    assert_eq!(rec.state, State::Finished);
    assert!(pictures(r.project(), &rec)[0].len() > 100);
}

#[test]
fn missing_sound_does_not_stop_the_recording() {
    let dir = tempfile::tempdir().unwrap();
    let missing = Sound::Input(swoomo_audio::Input::Microphone(Some("no-such-microphone".into())));
    let r = Recorder::arm(Options { microphone: Some(missing), ..options(dir.path(), Fake::default()) }).unwrap();
    r.begin();
    sleep(500);
    let s = r.status();
    assert!(matches!(&s.warnings[..], [Warning::NoSound(Track::Microphone, _)]), "{s:?}");
    let p = r.project().clone();
    r.stop().unwrap();
    let rec = p.load().unwrap();
    assert!(rec.sections[0].microphone.is_none() && rec.sections[0].system.is_some());
}

#[test]
fn r11_an_unfinished_project_is_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(Options { camera: filmed(None), ..options(dir.path(), Fake::default()) }).unwrap();
    r.begin();
    sleep(1000);
    r.pause();
    r.begin();
    sleep(1500);
    // Copy the folder as it is now: what a crash at this moment leaves.
    let copy = dir.path().join("Copy.swoomo");
    let ok = std::process::Command::new("cp").arg("-r").arg(r.project().dir()).arg(&copy).status().unwrap();
    let at = now_ns();
    assert!(ok.success());
    r.stop().unwrap();
    let found = swoomo_project::unfinished(dir.path());
    assert_eq!(found.len(), 1);
    let length = recover(&found[0]).unwrap();
    let rec = found[0].load().unwrap();
    assert_eq!((rec.state, rec.sections.len()), (State::Recovered, 2));
    let lost = at - rec.sections[1].end_ns.unwrap();
    println!("recovered {:.2} s, lost {:.0} ms", length as f64 / 1e9, lost as f64 / 1e6);
    assert!(lost < 2_000_000_000);
    assert!(pictures(&found[0], &rec)[1].len() > 30);
    assert!(shots(&found[0], &rec, 1).len() > 15);
    assert!(recover(&found[0]).is_err(), "recovering twice must not change anything");
}

/// Small, because test programs draw slowly.
fn filmed(unplug: Option<u32>) -> Option<swoomo_recorder::Camera> {
    Some(swoomo_recorder::Camera::Fake(swoomo_camera::Fake { width: 256, height: 144, unplug, ..Default::default() }))
}

/// The number in each camera picture, and its time on the recording clock.
fn shots(p: &Project, r: &Recording, section: usize) -> Vec<(u32, i64)> {
    let s = &r.sections[section];
    let mut m = MkvReader::open(&p.media(s.camera.as_ref().unwrap()).unwrap()).unwrap();
    let mut d = Decoder::new(m.codec, &m.private).unwrap();
    let (mut img, mut out) = (Image::default(), vec![]);
    while let Some(k) = m.next_packet().unwrap() {
        d.decode(&k.data, &mut img).unwrap();
        assert_eq!((img.width, img.height), (m.width, m.height));
        out.push((swoomo_camera::read_marker(&img), s.start_ns + k.t));
    }
    out
}

#[test]
fn r5_the_camera_is_recorded_with_its_own_times() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(Options { camera: filmed(None), ..options(dir.path(), Fake::default()) }).unwrap();
    sleep(300);
    r.begin();
    sleep(1500);
    r.pause();
    sleep(400);
    r.begin();
    sleep(1200);
    assert_eq!(r.status().camera, Some(true));
    let p = r.project().clone();
    let done = r.stop().unwrap();
    assert_eq!((done.ended, done.dropped, done.warnings), (Some(Ended::Stopped), 0, vec![]));
    let rec = p.load().unwrap();
    assert_eq!(rec.sections.len(), 2);
    for (i, s) in rec.sections.iter().enumerate() {
        let shots = shots(&p, &rec, i);
        // One taken just before the start may arrive just after it. Then two
        // begin at the start, and the second one shows.
        assert!(shots.windows(2).all(|w| w[1].0 == w[0].0 + 1 && (w[1].1 > w[0].1 || w[1].1 == s.start_ns)), "a camera picture is missing: {shots:?}");
        // It shows from the first moment to the last.
        assert!(shots[0].1 == s.start_ns && s.end_ns.unwrap() - shots.last().unwrap().1 < 70_000_000, "{shots:?}");
        // Picture and camera run on one clock: 30 pictures are a second.
        let (a, b) = (shots[2], shots[shots.len() - 1]);
        let off = b.1 - a.1 - i64::from(b.0 - a.0) * 1_000_000_000 / 30;
        assert!(off.abs() < 40_000_000, "{off} ns off");
    }
    check_sound(&p, &rec);
    assert!(pictures(&p, &rec).concat().len() > 150);
}

#[test]
fn r5_an_unplugged_camera_does_not_stop_the_recording() {
    let dir = tempfile::tempdir().unwrap();
    let r = Recorder::arm(Options { camera: filmed(Some(30)), ..options(dir.path(), Fake::default()) }).unwrap();
    r.begin();
    sleep(1700);
    let s = r.status();
    assert!(matches!(&s.warnings[..], [Warning::CameraStopped(why)] if why.contains("unplugged")) && s.ended.is_none(), "{s:?}");
    assert_eq!(s.camera, Some(false));
    r.pause();
    r.begin();
    sleep(500);
    let p = r.project().clone();
    let done = r.stop().unwrap();
    assert_eq!((done.ended, done.warnings.len()), (Some(Ended::Stopped), 1), "one message is enough");
    let rec = p.load().unwrap();
    let shots = shots(&p, &rec, 0);
    assert!((25..=30).contains(&shots.len()), "{}", shots.len());
    assert!(rec.sections[1].camera.is_none() && rec.sections[1].microphone.is_some());
    check_sound(&p, &rec);
}

#[test]
fn r5_a_missing_camera_does_not_stop_the_recording() {
    let dir = tempfile::tempdir().unwrap();
    let camera = Some(swoomo_recorder::Camera::Name("no such camera".into()));
    let r = Recorder::arm(Options { camera, ..options(dir.path(), Fake::default()) }).unwrap();
    r.begin();
    sleep(300);
    let s = r.status();
    assert!(matches!(&s.warnings[..], [Warning::NoCamera(why)] if why.contains("not plugged in")) && s.camera == Some(false), "{s:?}");
    let p = r.project().clone();
    r.stop().unwrap();
    assert!(p.load().unwrap().sections[0].camera.is_none());
}

/// Records with a camera while no file may get larger than 60 kB. Of every
/// 120 pictures of the screen, only `moving` differ.
fn with_small_files(moving: u32) {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake { still: 120 - moving, ..Fake::default() };
    let r = Recorder::arm(Options { camera: filmed(None), max_file: 60_000, ..options(dir.path(), fake) }).unwrap();
    r.begin();
    sleep(4000);
    let p = r.project().clone();
    let done = r.stop().unwrap();
    assert_eq!((done.ended, done.dropped, done.warnings), (Some(Ended::Stopped), 0, vec![]));
    let rec = p.load().unwrap();
    assert!(rec.sections.len() > 3, "{} sections", rec.sections.len());
    assert!(rec.sections.windows(2).all(|w| w[0].end_ns == Some(w[1].start_ns)), "a gap between two files");
    for name in rec.sections.iter().flat_map(|s| [Some(&s.screen), s.camera.as_ref()]).map(Option::unwrap) {
        let size = std::fs::metadata(p.media(name).unwrap()).unwrap().len();
        assert!(size < 90_000, "{name} has {size} bytes");
    }
    let screen = pictures(&p, &rec);
    for w in screen.concat().windows(2) {
        let next = if w[0].0 % 120 == moving - 1 { w[0].0 + 121 - moving } else { w[0].0 + 1 };
        // A new file may repeat the picture that still shows.
        assert!(w[1].0 == next || w[1].0 == w[0].0, "picture {} after {}", w[1].0, w[0].0);
    }
    let camera: Vec<_> = (0..rec.sections.len()).map(|i| shots(&p, &rec, i)).collect();
    for (i, w) in camera.windows(2).enumerate() {
        let ((last, _), (first, t)) = (w[0][w[0].len() - 1], w[1][0]);
        assert!(t == rec.sections[i + 1].start_ns && first <= last && last - first <= 1, "camera picture {first} after {last}");
    }
    check_sound(&p, &rec);
}

#[test]
fn a_new_section_starts_before_a_file_gets_too_large() {
    with_small_files(120);
}

#[test]
fn a_new_section_also_starts_while_only_the_camera_goes_on() {
    with_small_files(6);
}

#[test]
fn r11_the_camera_counts_when_nothing_else_went_on() {
    let dir = tempfile::tempdir().unwrap();
    let (camera, fake) = (filmed(None), Fake { still: 119, ..Fake::default() });
    let r = Recorder::arm(Options { camera, microphone: None, system: None, ..options(dir.path(), fake) }).unwrap();
    r.begin();
    sleep(1900);
    let copy = dir.path().join("Copy.swoomo");
    let ok = std::process::Command::new("cp").arg("-r").arg(r.project().dir()).arg(&copy).status().unwrap();
    assert!(ok.success());
    r.stop().unwrap();
    let length = recover(&swoomo_project::unfinished(dir.path())[0]).unwrap();
    assert!((1_000_000_000..2_000_000_000).contains(&length), "{length}");
}
