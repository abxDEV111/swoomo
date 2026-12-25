//! R17. Videos that another program made: MP4, MOV, MKV and WebM. In these ones,
//! each picture has its number as 16 bars, and a beep marks each second. So a
//! wrong picture shows, and also a sound that comes at the wrong time.
//!
//! Those in `videos/` have formats that our own FFmpeg reads but cannot write.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_export::{Glance, Imported, Look, Movie, Player, Settings, Small, import};
use swoomo_media::{Frame, Image};
use swoomo_project::{Backend, Clip, Crop, Edit, Recording, SourceKind, Track};

/// Pictures a second in all of them.
const FPS: i64 = 30;
const SIZE: (usize, usize) = (320, 180);
const S: i64 = 1_000_000_000;

/// Reading a video uses every core, and some tests measure the time.
static ALONE: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    ALONE.lock().unwrap_or_else(|e| e.into_inner())
}

fn ffmpeg() -> PathBuf {
    [env!("CARGO_MANIFEST_DIR"), "../../.deps/sw/bin/ffmpeg"].iter().collect()
}

fn run(args: &[&str]) {
    let o = Command::new(ffmpeg()).args(["-nostdin", "-loglevel", "error", "-y"]).args(args).output().unwrap();
    assert!(o.status.success() && o.stderr.is_empty(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// Where videos are made. Everything in it goes with it.
struct Place(tempfile::TempDir);

impl Place {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn at(&self, name: &str) -> String {
        self.0.path().join(name).to_str().unwrap().to_owned()
    }

    /// Makes a video of some seconds with our FFmpeg.
    fn video(&self, name: &str, seconds: usize, args: &[&str]) -> PathBuf {
        let (raw, wav) = (self.at("numbers.raw"), self.at("beeps.wav"));
        let (w, h) = SIZE;
        let row = |n: usize| (0..w).map(move |x| if n >> (x * 16 / w) & 1 == 1 { 235 } else { 16 });
        std::fs::write(&raw, (0..seconds * FPS as usize).flat_map(|n| (0..h).flat_map(move |_| row(n))).collect::<Vec<u8>>()).unwrap();
        let _ = std::fs::remove_file(&wav);
        let mut sound = WavWriter::create(Path::new(&wav), 1, RATE).unwrap();
        let beep = |i: usize| if i % RATE as usize >= 2400 { 0 } else { (16000.0 * (i as f64 * std::f64::consts::TAU / 48.0).sin()) as i16 };
        sound.write(&(0..seconds * RATE as usize).map(beep).collect::<Vec<_>>()).unwrap();
        sound.finish().unwrap();
        let out = self.at(name);
        let mut all = vec!["-f", "rawvideo", "-pix_fmt", "gray", "-s", "320x180", "-r", "30", "-i", &raw, "-i", &wav, "-pix_fmt", "yuv420p"];
        all.extend(args);
        all.push(&out);
        run(&all);
        out.into()
    }

    fn import(&self, video: &Path) -> anyhow::Result<Imported> {
        import(video, &self.0.path().join("projects"), &mut |_| true)
    }

    fn projects(&self) -> usize {
        std::fs::read_dir(self.0.path().join("projects")).map_or(0, |d| d.count())
    }
}

/// The number in 16 bars, beside each other or, in a turned picture, below each
/// other. None if a bar is neither dark nor light.
fn number(p: &Image, turned: bool) -> Option<i64> {
    let (w, h) = (p.width as usize, p.height as usize);
    (0..16).try_fold(0, |n, bit| {
        let at = |size: usize| (bit * 2 + 1) * size / 32;
        let (x, y) = if turned { (w / 2, at(h)) } else { (at(w), h / 2) };
        match p.data[(y * w + x) * 4 + 1] {
            0..=80 => Some(n),
            175.. => Some(n | 1 << bit),
            _ => None,
        }
    })
}

fn decoded(f: &Frame) -> Image {
    match f {
        Frame::Bgrx(p) => p.clone(),
        Frame::Yuv(p) => {
            let mut out = Image::default();
            p.to_image(&mut out).unwrap();
            out
        }
    }
}

fn shown(player: &mut Player, look: &Look, t: i64) -> Image {
    let scene = look.scene(t, (640, 360));
    decoded(player.show(look, t, &scene).unwrap_or_else(|e| panic!("at {t}: {e:#}")).screen)
}

/// When each beep begins, in milliseconds.
fn beeps(wav: &Path) -> Vec<i64> {
    let mut w = WavReader::open(wav).unwrap();
    let c = usize::from(w.channels);
    let mut all = vec![0; w.samples as usize * c];
    let n = w.read(&mut all).unwrap();
    let (mut found, mut quiet) = (vec![], RATE);
    for (i, s) in all[..n].chunks_exact(c).enumerate() {
        if s[0].unsigned_abs() > 3000 {
            if quiet > RATE / 10 {
                found.push((i as i64 * 1000 + 500) / i64::from(w.rate));
            }
            quiet = 0;
        } else {
            quiet += 1;
        }
    }
    found
}

fn random(mut seed: u64) -> impl FnMut(i64) -> i64 {
    move |n| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as i64 % n
    }
}

/// Opens it, and looks at many moments, in any order and one after the other.
/// `first` is the number of its first picture, and `beep` when the first one
/// begins, in milliseconds.
fn check(place: &Place, video: &Path, first: i64, beep: Option<i64>, turned: bool) -> Imported {
    let name = video.file_name().unwrap().to_str().unwrap();
    let i = place.import(video).unwrap_or_else(|e| panic!("{name}: {e:#}"));
    assert_eq!(i.note, None, "{name}");
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    // WebM files with Opus begin a few milliseconds late.
    let times = std::fs::read_to_string(i.project.media("video-0001.times").unwrap()).unwrap();
    let times: Vec<i64> = times.lines().map(|l| l.trim_end_matches(" k").parse().unwrap()).collect();
    let mut next = random(3);
    let mut player = movie.player();
    let jumps: Vec<_> = (0..8).map(|_| next(movie.length())).collect();
    let steps = (0..24).map(|n| movie.length() / 3 + n * S / 60);
    for t in jumps.into_iter().chain(steps).filter(|t| *t < movie.length()) {
        let shows = times[times.partition_point(|p| *p <= t + 8_000_000).max(1) - 1];
        let right = (shows + 8_000_000) * FPS / S + first;
        assert_eq!(number(&shown(&mut player, &look, t), turned), Some(right), "{name} at {} ms", t / 1_000_000);
    }
    let r = i.project.load().unwrap();
    match (&r.sections[0].microphone, beep) {
        (None, None) => {}
        (Some(s), Some(beep)) => {
            let heard = beeps(&i.project.media(s).unwrap());
            assert!(!heard.is_empty(), "{name} is silent");
            let late: Vec<_> = heard.iter().enumerate().map(|(n, at)| at - beep - n as i64 * 1000).collect();
            assert!(late.iter().all(|l| (-3..=3).contains(l)), "{name}: {late:?}");
        }
        (s, _) => panic!("{name}: {s:?}"),
    }
    i
}

#[test]
fn r17_videos_of_many_kinds_show_the_right_picture_and_sound() {
    let _alone = alone();
    let (place, here) = (Place::new(), Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/videos"));
    for name in ["vp8-vorbis.webm", "vp9-opus.webm", "av1-opus.webm", "hevc-aac.mp4", "mpeg4-mp3.mp4"] {
        check(&place, &here.join(name), 0, Some(0), false);
    }
    let x264 = ["-c:v", "libx264", "-bf", "3", "-g", "150"];
    let with = |more: &[&'static str]| [&x264[..], more].concat();
    let i = check(&place, &place.video("Holiday 2026.mp4", 6, &with(&["-c:a", "aac"])), 0, Some(0), false);
    // It is an ordinary project now, without zooms, and its sound stays as it is.
    assert!(i.project.dir().ends_with("projects/Holiday 2026.swoomo"));
    let (r, e) = (i.project.load().unwrap(), i.project.load_edit().unwrap());
    assert_eq!((r.backend, r.source.kind, r.source.name.as_str()), (Backend::File, SourceKind::File, "Holiday 2026.mp4"));
    assert!((6 * S..6 * S + 100_000_000).contains(&i.length), "{}", i.length);
    let movie = Movie::open(&i.project).unwrap();
    assert!(movie.is_import() && movie.has_sound(Track::Microphone) && !movie.has_clicks() && movie.pointers().is_empty());
    assert!(Look::new(&movie, &e).unwrap().zooms().is_empty());

    check(&place, &place.video("whole.mov", 2, &["-c:v", "mjpeg", "-q:v", "3", "-color_range", "pc", "-c:a", "pcm_s16le"]), 0, Some(0), false);
    check(&place, &place.video("silent.mkv", 2, &with(&["-an"])), 0, None, false);
    // One more pixel each way, and all colours.
    let odd = place.video("odd.mkv", 2, &["-vf", "scale=321:181:flags=neighbor", "-c:v", "ffv1", "-pix_fmt", "yuv444p", "-c:a", "flac"]);
    let r = check(&place, &odd, 0, Some(0), false).project.load().unwrap();
    assert_eq!((r.sections[0].width, r.sections[0].height), (320, 180));
}

/// People cut their videos, turn their phones, and join films. The file says so
/// beside the pictures, and players follow that.
#[test]
fn r17_cut_turned_and_shifted_videos_are_right() {
    let _alone = alone();
    let place = Place::new();
    let long = place.video("long.mp4", 6, &["-c:v", "libx264", "-bf", "3", "-g", "150", "-c:a", "aac"]);
    let long = long.to_str().unwrap();
    // Without a new encoding, so it needs pictures from before its start.
    let cut = place.at("cut.mp4");
    run(&["-ss", "1.5", "-i", long, "-t", "3", "-c", "copy", &cut]);
    check(&place, cut.as_ref(), 45, Some(500), false);
    let turned = place.at("turned.mp4");
    run(&["-display_rotation", "-90", "-i", long, "-t", "2", "-c", "copy", &turned]);
    let r = check(&place, turned.as_ref(), 0, Some(0), true).project.load().unwrap();
    assert_eq!((r.sections[0].width, r.sections[0].height), (180, 320));
    let later = place.at("later.mkv");
    run(&["-i", long, "-t", "2", "-c", "copy", "-output_ts_offset", "10", &later]);
    check(&place, later.as_ref(), 0, Some(0), false);
    // The sound starts 0.7 s after the picture.
    let sound = place.at("sound.mkv");
    run(&["-i", long, "-itsoffset", "0.7", "-i", long, "-map", "0:v", "-map", "1:a", "-t", "4", "-c", "copy", &sound]);
    check(&place, sound.as_ref(), 0, Some(700), false);
}

/// New phones write a sound that only their own programs understand beside the
/// usual one. The first one that can be read counts.
#[test]
fn r17_a_strange_sound_does_not_hide_the_next_one() {
    let _alone = alone();
    let place = Place::new();
    let film = place.video("film.mkv", 2, &["-c:v", "libx264", "-c:a", "flac"]);
    let (film, two) = (film.to_str().unwrap(), place.at("two.mkv"));
    run(&["-i", film, "-i", film, "-map", "0:v", "-map", "0:a", "-map", "1:a", "-c", "copy", &two]);
    let bytes = std::fs::read(&two).unwrap();
    let sounds: Vec<usize> = (0..bytes.len()).filter(|n| bytes[*n..].starts_with(b"A_FLAC")).collect();
    assert_eq!(sounds.len(), 2);
    let strange = |name: &str, which: &[usize]| {
        let mut b = bytes.clone();
        which.iter().for_each(|n| b[*n..*n + 6].copy_from_slice(b"A_WHAT"));
        std::fs::write(place.at(name), b).unwrap();
        PathBuf::from(place.at(name))
    };
    check(&place, &strange("one.mkv", &sounds[..1]), 0, Some(0), false);
    // If there is none, the pictures alone are still worth something.
    let i = place.import(&strange("none.mkv", &sounds)).unwrap();
    assert_eq!(i.note, Some("the sound of this video cannot be read"));
    assert_eq!(i.project.load().unwrap().sections[0].microphone, None);
    assert!(!i.project.dir().join("media/sound-0001.wav").exists());
}

#[test]
fn r17_an_import_can_be_cut_zoomed_and_exported() {
    let _alone = alone();
    let place = Place::new();
    let i = check(&place, &place.video("film.mp4", 4, &["-c:v", "libx264", "-bf", "3", "-g", "150", "-c:a", "aac"]), 0, Some(0), false);
    let out = place.at("out.mp4");
    // The second from 1.0 to 2.0 is cut out.
    let clips = vec![swoomo_project::Clip::new(0, S, 1.0), swoomo_project::Clip::new(2 * S, 4 * S, 1.0)];
    swoomo_export::export(&i.project, &Edit { clips, ..Edit::plain() }, &Settings::plain(), out.as_ref(), |_| true).unwrap();
    let raw = place.at("out.raw");
    run(&["-i", &out, "-map", "0:v", "-fps_mode", "passthrough", "-pix_fmt", "bgra", "-f", "rawvideo", &raw]);
    let all = std::fs::read(&raw).unwrap();
    let pictures = all.as_chunks::<{ SIZE.0 * SIZE.1 * 4 }>().0;
    assert_eq!(pictures.len(), 180);
    for (n, p) in pictures.iter().enumerate() {
        let t = n as i64 * S / 60 + if n < 60 { 0 } else { S };
        let right = ((t + 8_000_000) * FPS / S).min(if n < 60 { 29 } else { 119 });
        let p = Image { width: SIZE.0 as u32, height: SIZE.1 as u32, data: p.to_vec() };
        assert_eq!(number(&p, false), Some(right), "picture {n}");
    }
    let wav = place.at("out.wav");
    run(&["-i", &out, "-map", "0:a", "-map_metadata", "-1", "-fflags", "+bitexact", &wav]);
    let heard = beeps(wav.as_ref());
    assert!(heard.len() == 3 && heard.iter().zip([0, 1000, 2000]).all(|(a, b)| (a - b).abs() <= 5), "{heard:?}");
}

/// E21. A film can have ten seconds without a whole picture. With its small copy,
/// jumps show the right moment at once.
#[test]
fn r17_the_small_copy_makes_jumps_quick() {
    let _alone = alone();
    let (place, cache) = (Place::new(), tempfile::tempdir().unwrap());
    let i = place.import(&place.video("film.mp4", 8, &["-c:v", "libx264", "-bf", "3", "-g", "1000", "-c:a", "aac"])).unwrap();
    let movie = Arc::new(Movie::open(&i.project).unwrap());
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    copy.make(&movie, || 5 * S, || true);
    assert_eq!(copy.done(), 1.0);
    let mut player = movie.player();
    player.use_small(copy.clone());
    let mut next = random(5);
    let mut quick = 0;
    for _ in 0..12 {
        let t = next(movie.length());
        let right = ((t + 8_000_000) * FPS / S).min(239);
        let scene = look.scene(t, (640, 360));
        let first = player.approach(&look, t, &scene, Some(Instant::now())).unwrap();
        // Without it, one from before may show for a moment.
        if first.small || first.there {
            quick += 1;
            assert_eq!(number(&decoded(first.screen), false), Some(right), "at {t}");
        }
        // The film itself follows.
        assert_eq!(number(&shown(&mut player, &look, t), false), Some(right), "at {t}");
    }
    assert!(quick >= 10, "{quick} of 12 came from the copy");
    let mut glance = Glance::new(movie.clone(), copy);
    let half = Some(Crop { x: 0.0, y: 0.0, width: 0.5, height: 1.0 });
    let little = glance.at(4 * S, half, 90, true).unwrap();
    assert!(little.right && little.image.width == 80);
}

/// E1, E21. After a cut, FFmpeg starts anew. Until its first picture, the copy shows,
/// and not for a moment what was before the cut.
#[test]
fn r17_playing_over_a_cut_never_shows_what_was_before() {
    let _alone = alone();
    let (place, cache) = (Place::new(), tempfile::tempdir().unwrap());
    let i = place.import(&place.video("film.mp4", 8, &["-c:v", "libx264", "-bf", "3", "-g", "1000", "-an"])).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    copy.make(&movie, || 0, || true);
    let mut player = movie.player();
    player.use_small(copy);
    player.set_playing(true);
    // The second part is one from before, so FFmpeg cannot read on.
    for want in (200..220).chain(50..80) {
        let t = want * S / FPS + S / 100;
        // The editor asks again until the next one is due. It waits longer, but a
        // start also takes longer with usual sizes: 0.2 to 0.4 s.
        for _ in 0..2 {
            let p = player.approach(&look, t, &look.scene(t, (640, 360)), Some(Instant::now() + Duration::from_millis(1))).unwrap();
            let n = number(&decoded(p.screen), false).expect("a whole picture");
            assert!(want >= 200 || n < 200, "picture {n} instead of {want}");
        }
    }
}

/// E2, E21. At four times the speed, 120 pictures a second pass. FFmpeg would only
/// fall behind and heat the computer, so the copy plays alone there. At the usual
/// speed, the film itself comes back.
#[test]
fn r17_a_very_fast_part_plays_from_the_copy_alone() {
    let _alone = alone();
    let (place, cache) = (Place::new(), tempfile::tempdir().unwrap());
    let i = place.import(&place.video("film.mp4", 8, &["-c:v", "libx264", "-bf", "3", "-g", "60", "-an"])).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let clips = vec![Clip::new(0, S, 1.0), Clip::new(S, 5 * S, 4.0), Clip::new(5 * S, 8 * S, 1.0)];
    let look = Look::new(&movie, &Edit { clips, ..Edit::plain() }).unwrap();
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    copy.make(&movie, || 0, || true);
    let mut player = movie.player();
    player.use_small(copy);
    player.set_playing(true);
    let mut sharp = [0; 3];
    for n in 0..120 {
        let t = n * S / 30 + S / 100;
        let (part, want) = if t < S { (0, n) } else if t < 2 * S { (1, 30 + (t - S) * 4 * FPS / S) } else { (2, 150 + (t - 2 * S) * FPS / S) };
        // Like an editor that has this long for each picture.
        for _ in 0..8 {
            let p = player.approach(&look, t, &look.scene(t, (640, 360)), Some(Instant::now() + Duration::from_millis(2))).unwrap();
            assert!(part != 1 || p.small && p.enough, "picture {want} waits for FFmpeg");
            if p.small || p.there {
                assert_eq!(number(&decoded(p.screen), false), Some(want));
            }
            if p.enough {
                sharp[part] += usize::from(p.there);
                break;
            }
        }
    }
    assert!(sharp[0] >= 25 && sharp[1] == 0 && sharp[2] >= 25, "{sharp:?}");
}

/// E21. Without a graphics card, the processor draws the pictures too, and FFmpeg
/// would take it away from that. The film is only read where the copy is not ready
/// yet, and when it stands still.
#[test]
fn r17_without_a_graphics_card_the_copy_plays_alone() {
    let _alone = alone();
    let (place, cache) = (Place::new(), tempfile::tempdir().unwrap());
    let i = place.import(&place.video("film.mp4", 8, &["-c:v", "libx264", "-bf", "3", "-g", "60", "-an"])).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let copy = Arc::new(Small::open(&movie, Some(cache.path())).unwrap());
    let half = copy.clone();
    copy.make(&movie, || 0, || half.done() < 0.4);
    assert!((0.4..0.9).contains(&copy.done()), "{}", copy.done());
    let mut player = movie.player();
    player.use_small(copy);
    player.set_card(false);
    for (playing, first) in [(true, 30), (false, 30), (true, 70)] {
        player.set_playing(playing);
        for want in first..first + 30 {
            let t = want * S / FPS + S / 100;
            let p = player.approach(&look, t, &look.scene(t, (640, 360)), Some(Instant::now())).unwrap();
            if playing {
                assert!(p.small && p.enough, "picture {want} waits for FFmpeg");
                assert_eq!(number(&decoded(p.screen), false), Some(want));
            }
        }
        let still = (first + 29) * S / FPS + S / 100;
        let sharp = |p: &mut Player| p.approach(&look, still, &look.scene(still, (640, 360)), Some(Instant::now() + Duration::from_millis(5))).unwrap().there;
        assert_eq!((0..400).any(|_| sharp(&mut player)), !playing, "playing: {playing}");
    }
    // There is no copy of its end.
    for want in 200..210 {
        let t = want * S / FPS + S / 100;
        let there = (0..400).any(|_| player.approach(&look, t, &look.scene(t, (640, 360)), Some(Instant::now() + Duration::from_millis(5))).unwrap().there);
        assert!(there, "nothing shows picture {want}");
    }
}

/// Before that copy is ready, whoever pulls the white line sees pictures too. FFmpeg
/// has to start anew for them, and that must not end every start before.
#[test]
fn r17_pulling_the_line_shows_pictures_on_the_way() {
    let _alone = alone();
    let place = Place::new();
    let i = place.import(&place.video("film.mp4", 8, &["-c:v", "libx264", "-bf", "3", "-g", "1000", "-an"])).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let mut player = movie.player();
    let (begun, mut seen) = (Instant::now(), std::collections::HashSet::new());
    // Backwards, where reading on does not help.
    for step in 1.. {
        let t = movie.length() - step * S / 50 % movie.length();
        let p = player.approach(&look, t, &look.scene(t, (640, 360)), Some(Instant::now() + Duration::from_millis(5))).unwrap();
        seen.insert(number(&decoded(p.screen), false));
        if seen.len() == 12 {
            break;
        }
        assert!(begun.elapsed() < Duration::from_secs(6), "only {seen:?} until step {step}");
    }
}

/// What the file says about its colours counts. Where it says nothing, small ones
/// have those of old television, and large ones ours.
#[test]
fn r17_colours_stay_as_they_were() {
    let _alone = alone();
    let place = Place::new();
    let tags = |space: &'static str, range: &'static str| vec!["-colorspace", space, "-color_primaries", space, "-color_trc", space, "-color_range", range];
    let kinds = [
        ("hd", (320, 180), "bt709", "tv", tags("bt709", "tv")),
        ("television", (320, 180), "smpte170m", "tv", tags("smpte170m", "tv")),
        ("full", (320, 180), "bt709", "pc", tags("bt709", "pc")),
        ("small-says-nothing", (640, 480), "smpte170m", "tv", vec![]),
        ("large-says-nothing", (1280, 720), "bt709", "tv", vec![]),
        ("rgb", (320, 180), "", "", vec![]),
    ];
    for (name, (w, h), matrix, range, tags) in kinds {
        for color in [(200, 40, 30), (40, 170, 60), (30, 60, 210), (128, 128, 128), (250, 250, 250), (8, 8, 8)] {
            let (r, g, b) = color;
            let source = format!("color=c=0x{r:02x}{g:02x}{b:02x}:s={w}x{h}:r=30:d=0.2,format=gbrp");
            let out = place.at(&format!("{name}.mkv"));
            if matrix.is_empty() {
                run(&["-filter_complex", &source, "-c:v", "utvideo", "-pix_fmt", "gbrp", &out]);
            } else {
                let source = format!("{source},scale=out_color_matrix={matrix}:out_range={range},format=yuv444p");
                let mut all = vec!["-filter_complex", &source, "-c:v", "ffv1"];
                all.extend(&tags);
                all.push(&out);
                run(&all);
            }
            let i = place.import(out.as_ref()).unwrap();
            let movie = Movie::open(&i.project).unwrap();
            let p = shown(&mut movie.player(), &Look::new(&movie, &Edit::plain()).unwrap(), 0);
            let c = &p.data[(p.data.len() / 8 + p.width as usize / 2) * 4..];
            let far = [(c[2], r), (c[1], g), (c[0], b)].map(|(is, should): (u8, i32)| (i32::from(is) - should).abs());
            assert!(far.iter().all(|f| *f <= 4), "{name}: {:?} instead of {color:?}", (c[2], c[1], c[0]));
            std::fs::remove_dir_all(i.project.dir()).unwrap();
        }
    }
}

#[test]
fn r17_what_cannot_be_opened_says_why_and_leaves_nothing() {
    let place = Place::new();
    let film = place.video("film.mp4", 2, &["-c:v", "libx264", "-c:a", "aac"]);
    let bytes = std::fs::read(&film).unwrap();
    let put = |name: &str, b: &[u8]| {
        std::fs::write(place.at(name), b).unwrap();
        PathBuf::from(place.at(name))
    };
    let sound = PathBuf::from(place.at("sound.mp4"));
    run(&["-i", film.to_str().unwrap(), "-map", "0:a", "-c", "copy", sound.to_str().unwrap()]);
    let damaged = "this is not a video, or it is damaged";
    for (file, why) in [
        (put("text.mp4", b"This is no video.\n"), damaged),
        (put("empty.mp4", b""), damaged),
        // The list of all pictures is at its end.
        (put("half.mp4", &bytes[..bytes.len() / 2]), damaged),
        (place.0.path().to_owned(), damaged),
        (sound, "this file has no pictures"),
        (PathBuf::from("/nowhere/at all.mp4"), "cannot open /nowhere/at all.mp4: No such file or directory (os error 2)"),
    ] {
        let e = place.import(&file).err().unwrap_or_else(|| panic!("{} is a video", file.display()));
        assert_eq!(format!("{e:#}"), why, "{}", file.display());
        assert_eq!(place.projects(), 0, "{}", file.display());
    }
    // Whoever does not want it any more gets rid of it at every moment.
    for looks in 0..12 {
        let mut n = 0;
        let go_on = &mut |_| {
            n += 1;
            n <= looks
        };
        match import(&film, &place.0.path().join("projects"), go_on) {
            Ok(i) if looks > 0 => std::fs::remove_dir_all(i.project.dir()).unwrap(),
            r => assert_eq!(r.err().map(|e| e.to_string()).as_deref(), Some("cancelled"), "after {looks}"),
        }
        assert_eq!(place.projects(), 0, "after {looks}");
    }
}

/// A recording that ended in the middle, as after a power cut, and one with a
/// scratch. Whatever can be read shows.
#[test]
fn r17_damaged_videos_show_what_is_left() {
    let _alone = alone();
    let place = Place::new();
    let film = place.video("film.mkv", 4, &["-c:v", "libx264", "-g", "30", "-c:a", "flac"]);
    let whole = std::fs::read(&film).unwrap();
    let half = place.at("half.mkv");
    std::fs::write(&half, &whole[..whole.len() * 6 / 10]).unwrap();
    let i = place.import(half.as_ref()).unwrap();
    assert!((S..4 * S).contains(&i.length), "{}", i.length);
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let mut player = movie.player();
    for t in [0, i.length / 2, i.length - S / 5] {
        assert_eq!(number(&shown(&mut player, &look, t), false), Some((t + 8_000_000) * FPS / S), "at {t}");
    }
    // Zeros in the middle. Whatever comes of it, nothing hangs or fails for ever,
    // and far away from it everything is right.
    let mut scratched = whole.clone();
    let at = whole.len() / 2;
    scratched[at..at + 3000].fill(0);
    let path = place.at("scratched.mkv");
    std::fs::write(&path, scratched).unwrap();
    let i = place.import(path.as_ref()).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    let mut player = movie.player();
    for n in (0..movie.length() * FPS / S).chain([5, 100, 60]) {
        shown(&mut player, &look, n * S / FPS);
    }
    assert_eq!(number(&shown(&mut player, &look, S / 2), false), Some(15));
}

/// The project keeps its own video. On the same disk that costs no room.
#[test]
fn r17_the_video_stays_when_the_original_goes() {
    use std::os::unix::fs::MetadataExt;
    let place = Place::new();
    let film = place.video("film.mp4", 2, &["-c:v", "libx264", "-c:a", "aac"]);
    let i = place.import(&film).unwrap();
    let own = i.project.media(&i.project.load().unwrap().sections[0].screen).unwrap();
    assert_eq!(own.metadata().unwrap().ino(), film.metadata().unwrap().ino(), "it lies there only once");
    std::fs::remove_file(&film).unwrap();
    let movie = Movie::open(&i.project).unwrap();
    let look = Look::new(&movie, &Edit::plain()).unwrap();
    assert_eq!(number(&shown(&mut movie.player(), &look, S), false), Some(30));

    // From another disk, it is copied.
    let Ok(other) = tempfile::tempdir_in("/dev/shm") else { return };
    let away = other.path().join("film.mp4");
    std::fs::copy(&own, &away).unwrap();
    let mut told = vec![];
    let i = import(&away, &place.0.path().join("projects"), &mut |v| {
        told.push(v);
        true
    })
    .unwrap();
    assert!(told.is_sorted() && told.last() == Some(&1.0), "{told:?}");
    let own = i.project.media(&i.project.load().unwrap().sections[0].screen).unwrap();
    assert_eq!(std::fs::read(own).unwrap(), std::fs::read(&away).unwrap());
    assert!(i.project.dir().ends_with("film 2.swoomo"));
}

/// Nobody can get out of the project's folder with a name in it.
#[test]
fn r17_a_project_from_someone_else_stays_in_its_folder() {
    let place = Place::new();
    let i = place.import(&place.video("film.mp4", 1, &["-c:v", "libx264", "-an"])).unwrap();
    let r = i.project.load().unwrap();
    for bad in ["../../secret.mp4", "/etc/passwd", ".hidden"] {
        let mut other: Recording = r.clone();
        other.sections[0].screen = bad.into();
        i.project.save(&other).unwrap();
        let opened = Movie::open(&i.project).and_then(|m| {
            let look = Look::new(&m, &Edit::plain())?;
            let scene = look.scene(0, (64, 36));
            m.player().show(&look, 0, &scene).map(|_| ())
        });
        assert!(opened.is_err_and(|e| format!("{e:#}").contains("unsafe media file name")), "{bad}");
    }
}
