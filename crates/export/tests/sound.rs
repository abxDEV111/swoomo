//! A1, A2. How a video sounds: volumes, and a real voice without its noise. Where
//! the voice comes from is in `crates/voice/tests/README.md`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_export::{Mixer, Movie, Quality, Settings, Sounds, Spoken, Wave};
use swoomo_media::{Codec, Image, JpegEncoder, MkvWriter, Packet};
use swoomo_project::{Backend, Clip, Cuts, Edit, Project, Recording, Row, Rows, Section, Sound, Source, SourceKind, State, Track, Voice};
use swoomo_voice::loudness;

const S: i64 = 1_000_000_000;
const HZ: usize = RATE as usize;

fn write(path: &Path, channels: u8, samples: &[i16]) {
    let mut w = WavWriter::create(path, channels, RATE).unwrap();
    w.write(samples).unwrap();
    w.finish().unwrap();
}

/// What the microphone hears in a section, and the computer's sound.
type Both<'a> = (Option<&'a [i16]>, Option<&'a [i16]>);

/// A recording with these sounds.
fn project(dir: &Path, sections: &[Both]) -> Project {
    let p = Project::create(dir, "Sound").unwrap();
    let mut rec = Recording::new(Backend::Fake, Source { kind: SourceKind::Screen, name: "Fake".into(), crop: None }, 0);
    rec.state = State::Finished;
    let mut at = 0;
    for (i, (mic, system)) in sections.iter().enumerate() {
        let long = mic.map_or(0, <[i16]>::len).max(system.map_or(0, |s| s.len() / 2)) as i64 * S / i64::from(RATE);
        let put = |what: &str, channels, samples: Option<&[i16]>| {
            samples.map(|s| {
                let name = format!("{what}-{i}.wav");
                write(&p.media(&name).unwrap(), channels, s);
                name
            })
        };
        rec.sections.push(Section { start_ns: at, end_ns: Some(at + long), width: 64, height: 64, screen: format!("{i}.mkv"), microphone: put("mic", 1, *mic), system: put("system", 2, *system), camera: None });
        // A pause between two sections.
        at += long + S;
    }
    p.save(&rec).unwrap();
    p.event_writer().unwrap().sync().unwrap();
    p
}

/// One grey picture for the whole section.
fn picture(p: &Project, section: usize, long: i64) {
    let picture = Image { data: vec![90; 64 * 64 * 4], width: 64, height: 64 };
    let data = JpegEncoder::new(90).unwrap().encode(&picture.as_picture()).unwrap();
    let mut file = MkvWriter::create(&p.media(&format!("{section}.mkv")).unwrap(), Codec::Jpeg, &[], 64, 64).unwrap();
    file.write(&Packet { t: 0, key: true, data }).unwrap();
    file.finish(long).unwrap();
}

fn ffmpeg() -> Command {
    let ours: PathBuf = [env!("CARGO_MANIFEST_DIR"), "../../.deps/sw/bin/ffmpeg"].iter().collect();
    let mut c = Command::new(ours);
    c.args(["-nostdin", "-loglevel", "error"]);
    c
}

fn voice() -> Vec<i16> {
    let mut file = WavReader::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../voice/tests/voice.wav").as_ref()).unwrap();
    let mut v = vec![0; file.samples as usize];
    file.read(&mut v).unwrap();
    v
}

/// The noise of a fan on top: always the same numbers.
fn with_fan(sound: &[i16], loud: f64) -> Vec<i16> {
    let (mut seed, mut low) = (7u64, 0.0);
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        low += (seed as f64 / u64::MAX as f64 * 2.0 - 1.0 - low) * 0.06;
        low * 8.0 * loud
    };
    sound.iter().map(|s| (f64::from(*s) + next()).round() as i16).collect()
}

/// All of it from a moment on, only the left side.
fn hear(movie: &Movie, cuts: &Cuts, sounds: &Sounds, from: i64) -> Vec<i16> {
    let Some(mut m) = Mixer::open(movie, cuts, sounds, from).unwrap() else { return vec![] };
    let (mut all, mut block) = (vec![], vec![0; 3000]);
    loop {
        let n = m.read(&mut block).unwrap();
        if n == 0 {
            return all;
        }
        all.extend(block[..n].iter().step_by(2));
    }
}

fn db(samples: &[i16]) -> f64 {
    10.0 * (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64 / 32768f64.powi(2)).max(1e-12).log10()
}

/// The largest difference from one sample to the next.
fn step(v: &[i16]) -> i32 {
    v.windows(2).map(|w| (i32::from(w[1]) - i32::from(w[0])).abs()).max().unwrap()
}

fn apart(a: &[i16], b: &[i16]) -> i32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs()).max().unwrap()
}

fn sounding(sound: Sound) -> Edit {
    Edit { sound, ..Edit::plain() }
}

#[test]
fn a1_tracks_and_segments_have_their_own_loudness() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![4000; 6 * HZ]), Some(&[1000, 1000].repeat(6 * HZ)))]);
    let movie = Movie::open(&p).unwrap();
    let said = |sound: Sound, clips: &[(i64, i64, f32, f32)], rows: Rows| {
        let clips = clips.iter().map(|c| Clip { volume: c.3, ..Clip::new(c.0 * S, c.1 * S, c.2) }).collect();
        let edit = Edit { clips, rows, ..sounding(sound) };
        let cuts = movie.cuts(&edit);
        hear(&movie, &cuts, &Sounds::new(&edit, &cuts, None), 0)
    };
    let plain = Sound::plain();
    let at = |v: &[i16], s: f64| v[(s * HZ as f64) as usize];
    let whole = said(plain, &[], Rows::default());
    assert_eq!((whole.len(), at(&whole, 1.0), at(&whole, 5.0)), (6 * HZ, 5000, 5000));
    let half = said(Sound { microphone: 0.5, system: 2.0, ..plain }, &[], Rows::default());
    assert_eq!(at(&half, 3.0), 4000);
    let muted = Rows { microphone: Row { hidden: true, locked: false }, ..Rows::default() };
    assert_eq!(at(&said(Sound { system: 1.5, ..plain }, &[], muted), 3.0), 1500);

    // Where nothing was cut out, it goes slowly from one to the other. A silent
    // segment is silent from the start, but for 10 ms.
    let clips = [(0, 2, 1.0, 1.0), (2, 3, 1.0, 0.0), (3, 4, 1.0, 0.5), (4, 6, 2.0, 2.0)];
    let v = said(plain, &clips, Rows::default());
    assert_eq!([1.9, 2.01, 2.99, 3.01, 3.99, 4.03, 4.9].map(|s| at(&v, s)), [5000, 0, 0, 2500, 2500, 10_000, 10_000]);
    assert!(step(&v) < 60, "{}", step(&v));
    // After a cut, it begins with its own loudness, out of silence.
    let v = said(plain, &[(0, 2, 1.0, 1.0), (3, 6, 1.0, 0.2)], Rows::default());
    assert!(v[2 * HZ..].iter().all(|v| *v <= 1000) && at(&v, 2.01) == 1000);
}

#[test]
fn a1_volumes_change_while_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![4000; 4 * HZ]), Some(&[1000, 1000].repeat(4 * HZ)))]);
    let movie = Movie::open(&p).unwrap();
    let mut edit = sounding(Sound::plain());
    let mut cuts = movie.cuts(&edit);
    let sounds = Sounds::new(&edit, &cuts, None);
    let mut m = Mixer::open(&movie, &cuts, &sounds, 0).unwrap().unwrap();
    let mut out = vec![];
    let mut read = |m: &mut Mixer| {
        let mut v = vec![0; HZ];
        assert_eq!(m.read(&mut v).unwrap(), HZ);
        out.extend(v.iter().step_by(2));
    };
    read(&mut m);
    edit.sound.microphone = 0.25;
    assert!(sounds.follow(&Sounds::new(&edit, &cuts, None)));
    read(&mut m);
    cuts.set_volume(0, 0.0);
    assert!(sounds.follow(&Sounds::new(&edit, &cuts, None)));
    read(&mut m);
    // Half a second each, and what was already on its way still comes.
    assert_eq!([HZ / 2 - 1, HZ - 1, HZ * 3 / 2 - 1].map(|i| out[i]), [5000, 2000, 0]);
    assert!(step(&out) < 20, "{}", step(&out));
}

#[test]
fn a1_a2_it_goes_over_to_other_sounds_while_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let mic: Vec<i16> = (0..6 * HZ).map(|n| ((n as f64 * 0.01).sin() * 6000.0) as i16).collect();
    let p = project(dir.path(), &[(Some(&mic), Some(&[1000, 1000].repeat(6 * HZ)))]);
    let movie = Movie::open(&p).unwrap();
    let mut edit = sounding(Sound::plain());
    let cuts = movie.cuts(&edit);
    let mut sounds = Sounds::new(&edit, &cuts, None);
    let mut m = Mixer::open(&movie, &cuts, &sounds, 0).unwrap().unwrap();
    let (switch, mut out) = (m.switch(), vec![]);
    let mut read = |m: &mut Mixer| {
        let mut v = vec![0; HZ * 2];
        assert_eq!(m.read(&mut v).unwrap(), HZ * 2);
        out.extend(v.iter().step_by(2));
    };
    // A second of both, one without the microphone, one of nothing, and both again.
    for (mic, system) in [(false, false), (true, false), (true, true), (false, false)] {
        (edit.rows.microphone.hidden, edit.rows.system.hidden) = (mic, system);
        let new = Sounds::new(&edit, &cuts, None);
        if !sounds.follow(&new) {
            switch.to(&movie, &new).unwrap();
            sounds = new;
        }
        read(&mut m);
    }
    // What was on its way still comes, and then it goes over. No sample is lost.
    let tenth = HZ / 10;
    for (second, wanted) in [(0, None), (1, Some(1000)), (2, Some(0)), (3, None)] {
        for i in second * HZ + 3 * tenth..(second + 1) * HZ {
            assert_eq!(i32::from(out[i]), wanted.unwrap_or(1000 + i32::from(mic[i])), "{i}");
        }
    }
    assert!(step(&out) < 90, "{}", step(&out));
}

#[test]
fn a1_two_loud_sounds_together_do_not_crackle() {
    let dir = tempfile::tempdir().unwrap();
    let tone = |n: usize, loud: f64| ((n as f64 * 440.0 * std::f64::consts::TAU / HZ as f64).sin() * loud) as i16;
    let mic: Vec<i16> = (0..2 * HZ).map(|n| tone(n, 30_000.0)).collect();
    let system: Vec<i16> = (0..2 * HZ).flat_map(|n| [tone(n, 25_000.0); 2]).collect();
    let p = project(dir.path(), &[(Some(&mic), Some(&system))]);
    let movie = Movie::open(&p).unwrap();
    let edit = sounding(Sound::plain());
    let cuts = movie.cuts(&edit);
    let v = hear(&movie, &cuts, &Sounds::new(&edit, &cuts, None), 0);
    let most = v.iter().map(|v| v.unsigned_abs()).max().unwrap();
    assert!((32_000..=32_767).contains(&most), "{most}");
    // Cut off at full scale, a tone stands still at its top.
    assert!(v.windows(4).all(|w| w[0].unsigned_abs() < 32_000 || w.iter().any(|x| *x != w[0])));
}

#[test]
fn a2_the_voice_is_cleaned_in_the_editor_and_in_the_video() {
    let dir = tempfile::tempdir().unwrap();
    let raw = with_fan(&voice(), 120.0);
    // Two sections, and the second one was spoken more quietly.
    let quiet: Vec<i16> = raw.iter().map(|v| v / 3).collect();
    let p = project(dir.path(), &[(Some(&raw), None), (Some(&quiet), None)]);
    let movie = Movie::open(&p).unwrap();
    let cache = dir.path().join("cache");
    std::fs::create_dir(&cache).unwrap();
    let spoken = Arc::new(Spoken::make(&movie, &cache, 0, 4, &mut |_| true).unwrap().unwrap());
    assert!(spoken.speaks() && spoken.is_there());
    let as_it_was = [raw.clone(), quiet].concat();
    let said = |voice: Voice, from: i64| {
        let edit = sounding(Sound { voice, ..Sound::default() });
        let cuts = movie.cuts(&edit);
        assert!(spoken.listen(voice, &|| true).unwrap() && spoken.is_ready(voice));
        hear(&movie, &cuts, &Sounds::new(&edit, &cuts, Some(spoken.clone())), from)
    };
    assert_eq!(apart(&said(Voice::Off, 0), &as_it_was), 0);
    // Nobody speaks here.
    let pause = HZ * 32 / 10..HZ * 44 / 10;
    let noise = |v: &[i16]| db(&v[pause.clone()]) - loudness(&v[..8 * HZ]).unwrap();
    for (voice, wanted) in [(Voice::Clean, -16.0), (Voice::Podcast, -16.0), (Voice::Loud, -14.0)] {
        let v = said(voice, 0);
        assert_eq!(v.len(), as_it_was.len());
        let now = loudness(&v).unwrap();
        assert!((now - wanted).abs() < 0.3, "{voice:?}: {now:.2} LUFS");
        assert!(noise(&v) < noise(&as_it_was) - 20.0, "{voice:?}: {:.1} dB and {:.1}", noise(&v), noise(&as_it_was));
        // Both sections are about equally loud now.
        let (a, b) = (loudness(&v[..8 * HZ]).unwrap(), loudness(&v[8 * HZ..]).unwrap());
        assert!((a - b).abs() < 5.5, "{voice:?}: {a:.1} and {b:.1}");
        // From the middle of a word, one hears the same.
        let from = 9 * S + 123_456_789;
        let part = said(voice, from);
        let there = v.len() - part.len();
        assert!((there as i64 - from * i64::from(RATE) / S).abs() <= 1);
        assert!(apart(&part, &v[there..]) <= 2, "{voice:?}: {}", apart(&part, &v[there..]));
    }

    // Its picture is that of the cleaned voice.
    let wave = Wave::of_voice(&movie, &spoken, Voice::Clean, || true).unwrap().unwrap();
    let before = Wave::open(&movie, None, Track::Microphone, || true).unwrap().unwrap();
    let ms = |w: &Wave, a: i64, b: i64| w.loudest(a * 1_000_000, b * 1_000_000);
    assert!(ms(&wave, 3400, 4300) == 0.0 && ms(&before, 3400, 4300) > 0.005, "{} {}", ms(&wave, 3400, 4300), ms(&before, 3400, 4300));
    assert!(ms(&wave, 0, 3000) > 0.5 && ms(&wave, 0, 3000) <= 0.81);

    // The video says the same, at the same moments.
    (0..2).for_each(|i| picture(&p, i, 8 * S));
    let out = dir.path().join("a.mp4");
    let edit = sounding(Sound { voice: Voice::Podcast, ..Sound::default() });
    swoomo_export::export(&p, &edit, &Settings { lines: None, fps: 5, quality: Quality::Small }, &out, |_| true).unwrap();
    let wav = dir.path().join("a.wav");
    let o = ffmpeg().arg("-i").arg(&out).args(["-map", "0:a", "-map_metadata", "-1", "-fflags", "+bitexact"]).arg(&wav).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut file = WavReader::open(&wav).unwrap();
    let mut both = vec![0; file.samples as usize * 2];
    file.read(&mut both).unwrap();
    let (video, editor): (Vec<i16>, _) = (both.into_iter().step_by(2).collect(), said(Voice::Podcast, 0));
    let n = video.len().min(editor.len());
    assert!(n > editor.len() - 2000);
    let differ: Vec<i16> = video[..n].iter().zip(&editor).map(|(a, b)| a.saturating_sub(*b)).collect();
    assert!(db(&differ) < db(&editor) - 15.0, "{:.1} and {:.1} dB", db(&differ), db(&editor));
    // Nothing is left in the project.
    assert_eq!(std::fs::read_dir(p.dir().join(".cache")).unwrap().count(), 0);
}

#[test]
fn a2_it_is_made_once_and_can_be_stopped() {
    let dir = tempfile::tempdir().unwrap();
    // Long enough for three threads.
    let long = with_fan(&voice().repeat(9), 100.0);
    let p = project(dir.path(), &[(None, Some(&[0; 2 * 4800])), (Some(&long[..long.len() - 77]), None)]);
    let movie = Movie::open(&p).unwrap();
    let folder = |name: &str| {
        let d = dir.path().join(name);
        std::fs::create_dir(&d).unwrap();
        d
    };
    let files = |d: &Path| {
        let mut v: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        v.sort();
        v
    };
    let (one, many) = (folder("one"), folder("many"));
    assert!(Spoken::make(&movie, &many, 0, 3, &mut |_| false).unwrap().is_none());
    assert!(files(&many).is_empty(), "{:?}", files(&many));
    let mut seen = vec![];
    let first = Spoken::make(&movie, &many, 0, 3, &mut |v| { seen.push(v); true }).unwrap().unwrap();
    assert!(first.speaks() && seen.is_sorted() && seen.iter().all(|v| (0.0..=1.0).contains(v)));
    assert_eq!(files(&many), ["voice-1.talk", "voice-1.wav"]);
    assert!(Spoken::make(&movie, &one, 0, 1, &mut |_| true).unwrap().is_some());
    let read = |d: &Path| {
        let mut file = WavReader::open(&d.join("voice-1.wav")).unwrap();
        let mut v = vec![0; file.samples as usize];
        file.read(&mut v).unwrap();
        v
    };
    let (a, b) = (read(&one), read(&many));
    assert_eq!((a.len(), &a), (long.len(), &b), "the number of threads changes nothing");
    // Where two parts meet, nothing can be heard.
    let calm = |at: usize| step(&a[at - 960..at + 960]) <= step(&long[at - 960..at + 960]) * 2;
    assert!(calm(30 * HZ) && calm(60 * HZ));

    // The next time, everything is there already. What is damaged is made again.
    let time = |d: &Path| std::fs::metadata(d.join("voice-1.wav")).unwrap().modified().unwrap();
    let was = time(&many);
    let again = Spoken::make(&movie, &many, 0, 3, &mut |_| true).unwrap().unwrap();
    assert!(again.speaks() && time(&many) == was);
    std::fs::write(many.join("voice-1.talk"), "short").unwrap();
    assert!(Spoken::make(&movie, &many, 0, 3, &mut |_| true).unwrap().unwrap().speaks() && time(&many) != was);
    assert_eq!(read(&many), b);
    std::fs::remove_dir_all(&many).unwrap();
    assert!(!again.is_there());
    // It never fills the disk.
    let full = Spoken::make(&movie, &folder("full"), u64::MAX / 2, 3, &mut |_| true);
    assert_eq!(full.err().map(|e| e.to_string()).as_deref(), Some("there is not enough room on the disk"));
}

#[test]
fn a1_what_is_no_voice_stays_as_it_was_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let rain = with_fan(&[0; 5 * HZ], 900.0);
    let p = project(dir.path(), &[(Some(&rain), None)]);
    let movie = Movie::open(&p).unwrap();
    let spoken = Arc::new(Spoken::make(&movie, dir.path(), 0, 2, &mut |_| true).unwrap().unwrap());
    assert!(!spoken.speaks());
    let mut edit = sounding(Sound::default());
    let cuts = movie.cuts(&edit);
    spoken.listen(Voice::Clean, &|| true).unwrap();
    assert_eq!(edit.sound.voice, Voice::Clean);
    assert_eq!(apart(&hear(&movie, &cuts, &Sounds::new(&edit, &cuts, Some(spoken)), 0), &rain), 0);

    // But nobody wants to hear it in a new video, unless someone says so.
    picture(&p, 0, 5 * S);
    let small = Settings { lines: None, fps: 5, quality: Quality::Small };
    for heard in [false, true] {
        edit.sound.heard = heard;
        let out = dir.path().join(format!("{heard}.mp4"));
        swoomo_export::export(&p, &edit, &small, &out, |_| true).unwrap();
        let sound = ffmpeg().args(["-i"]).arg(&out).args(["-map", "0:a", "-f", "null", "-"]).output().unwrap();
        assert_eq!(sound.status.success(), heard, "{}", String::from_utf8_lossy(&sound.stderr));
    }
}
