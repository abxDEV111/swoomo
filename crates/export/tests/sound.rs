//! A1, A3, C9. How a video sounds: volumes, a real voice as it was recorded, music,
//! clicks, and voices that were recorded afterwards (A8). Where the voice comes from is
//! in `crates/audio/tests/README.md`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use swoomo_audio::{RATE, WavReader, WavWriter};
use swoomo_export::{Mixer, Movie, Quality, Quieter, Settings, Sounds, Talk, Talks, Wave, add_music, click_alone, save_take};
use swoomo_media::{Codec, Image, JpegEncoder, MkvWriter, Packet};
use swoomo_project::{Backend, ClickEffect, ClickSound, ClickSource, Clip, Cuts, Edit, Event, Music, Project, Recording, Row, Rows, Section, Sound, Source, SourceKind, State, Take, Title};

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
    let mut file = WavReader::open(concat!(env!("CARGO_MANIFEST_DIR"), "/../audio/tests/voice.wav").as_ref()).unwrap();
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
        hear(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0)
    };
    let plain = Sound::default();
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
    let mut edit = sounding(Sound::default());
    let mut cuts = movie.cuts(&edit);
    let sounds = Sounds::new(&movie, &edit, &cuts, None);
    let mut m = Mixer::open(&movie, &cuts, &sounds, 0).unwrap().unwrap();
    let mut out = vec![];
    let mut read = |m: &mut Mixer| {
        let mut v = vec![0; HZ];
        assert_eq!(m.read(&mut v).unwrap(), HZ);
        out.extend(v.iter().step_by(2));
    };
    read(&mut m);
    edit.sound.microphone = 0.25;
    assert!(sounds.follow(&Sounds::new(&movie, &edit, &cuts, None)));
    read(&mut m);
    cuts.set_volume(0, 0.0);
    assert!(sounds.follow(&Sounds::new(&movie, &edit, &cuts, None)));
    read(&mut m);
    // Half a second each, and what was already on its way still comes.
    assert_eq!([HZ / 2 - 1, HZ - 1, HZ * 3 / 2 - 1].map(|i| out[i]), [5000, 2000, 0]);
    assert!(step(&out) < 20, "{}", step(&out));
}

#[test]
fn a1_it_goes_over_to_other_sounds_while_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let mic: Vec<i16> = (0..6 * HZ).map(|n| ((n as f64 * 0.01).sin() * 6000.0) as i16).collect();
    let p = project(dir.path(), &[(Some(&mic), Some(&[1000, 1000].repeat(6 * HZ)))]);
    let movie = Movie::open(&p).unwrap();
    let mut edit = sounding(Sound::default());
    let cuts = movie.cuts(&edit);
    let mut sounds = Sounds::new(&movie, &edit, &cuts, None);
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
        let new = Sounds::new(&movie, &edit, &cuts, None);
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
    let edit = sounding(Sound::default());
    let cuts = movie.cuts(&edit);
    let v = hear(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0);
    let most = v.iter().map(|v| v.unsigned_abs()).max().unwrap();
    assert!((32_000..=32_767).contains(&most), "{most}");
    // Cut off at full scale, a tone stands still at its top.
    assert!(v.windows(4).all(|w| w[0].unsigned_abs() < 32_000 || w.iter().any(|x| *x != w[0])));
}

/// What a finished video sounds like, on the left.
fn finished(p: &Project, edit: &Edit, dir: &Path) -> Vec<i16> {
    let (out, wav) = (dir.join("a.mp4"), dir.join("a.wav"));
    swoomo_export::export(p, edit, &Settings { lines: None, fps: 5, quality: Quality::Small }, &out, |_| true).unwrap();
    let o = ffmpeg().arg("-y").arg("-i").arg(&out).args(["-map", "0:a", "-map_metadata", "-1", "-bitexact"]).arg(&wav).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let mut file = WavReader::open(&wav).unwrap();
    let mut both = vec![0; file.samples as usize * 2];
    file.read(&mut both).unwrap();
    both.into_iter().step_by(2).collect()
}

#[test]
fn a1_a_voice_sounds_as_it_was_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let raw = with_fan(&voice(), 120.0);
    // Two sections, and the second one was spoken more quietly.
    let quiet: Vec<i16> = raw.iter().map(|v| v / 3).collect();
    let p = project(dir.path(), &[(Some(&raw), None), (Some(&quiet), None)]);
    let as_it_was = [raw, quiet].concat();
    // Older versions had settings that took out the noise.
    for file in [r#"{"schema_version": 16}"#, r#"{"schema_version": 16, "sound": {"voice": "loud", "heard": false}}"#] {
        std::fs::write(p.dir().join("project.json"), file).unwrap();
        let (movie, edit) = (Movie::open(&p).unwrap(), Edit { frame: None, ..p.load_edit().unwrap() });
        let cuts = movie.cuts(&edit);
        let v = hear(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0);
        assert_eq!(apart(&v, &as_it_was), 0, "every single sample is the same");
        // Only its volume changes.
        let loud = Edit { sound: Sound { microphone: 0.5, ..Sound::default() }, ..edit };
        let half: Vec<i16> = as_it_was.iter().map(|v| v / 2).collect();
        assert!(apart(&hear(&movie, &cuts, &Sounds::new(&movie, &loud, &cuts, None), 0), &half) <= 1);
    }
    // The finished video says the same at the same moments, as well as AAC can.
    (0..2).for_each(|i| picture(&p, i, 8 * S));
    let video = finished(&p, &sounding(Sound::default()), dir.path());
    let n = video.len().min(as_it_was.len());
    assert!(n > as_it_was.len() - 2000);
    let differ: Vec<i16> = video[..n].iter().zip(&as_it_was).map(|(a, b)| a.saturating_sub(*b)).collect();
    assert!(db(&differ) < db(&as_it_was) - 15.0, "{:.1} and {:.1} dB", db(&differ), db(&as_it_was));
    // Nothing is left in the project.
    assert_eq!(std::fs::read_dir(p.dir().join(".cache")).unwrap().count(), 0);
}

#[test]
fn a3_it_is_known_when_a_real_voice_speaks() {
    let dir = tempfile::tempdir().unwrap();
    // Quiet or loud, with and without a fan, and with silence around it.
    for (part, fan) in [(1.0, 0.0), (1.0, 120.0), (0.2, 60.0), (0.05, 0.0), (0.05, 10.0)] {
        let said: Vec<i16> = voice().iter().map(|v| (f64::from(*v) * part) as i16).collect();
        let mic = with_fan(&[vec![0; 4 * HZ], said, vec![0; 4 * HZ]].concat(), fan);
        let p = project(&dir.path().join(format!("{part}-{fan}")), &[(Some(&mic), None)]);
        let talk = Talk::of_recording(&Movie::open(&p).unwrap(), || true).unwrap().unwrap();
        let much = |a: i64, b: i64| (a * 100..b * 100).filter(|t| talk.at(t * S / 100)).count() as f64 / ((b - a) * 100) as f64;
        println!("{part} of the voice, fan {fan}: {:.2} before, {:.2} while, {:.2} after", much(0, 4), much(4, 12), much(12, 16));
        assert!(much(0, 4) < 0.02 && much(4, 12) > 0.45 && much(12, 16) < 0.02, "{part} {fan}");
    }
    // Rain alone is nobody, and someone may stop it.
    let p = project(&dir.path().join("rain"), &[(Some(&with_fan(&vec![0; 20 * HZ], 900.0)), None)]);
    let movie = Movie::open(&p).unwrap();
    let talk = Talk::of_recording(&movie, || true).unwrap().unwrap();
    assert!((0..2000).filter(|t| talk.at(t * S / 100)).count() < 40);
    assert!(Talk::of_recording(&movie, || false).unwrap().is_none());
}

/// Puts these samples into the project as music, the same on both sides.
fn music(p: &Project, samples: &[i16]) -> Music {
    std::fs::create_dir_all(p.music()).unwrap();
    write(&p.music().join("1.wav"), 2, &samples.iter().flat_map(|s| [*s; 2]).collect::<Vec<_>>());
    Music { file: "1.wav".into(), name: "Song.mp3".into(), volume: 0.5, quieter: false, fades: false, ..Music::default() }
}

#[test]
fn a3_music_plays_under_the_whole_video() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![1000; 10 * HZ]), None), (Some(&vec![1000; 10 * HZ]), None)]);
    let song = music(&p, &vec![8000; 3 * HZ]);
    let movie = Movie::open(&p).unwrap();
    let title = Title { length: 2 * S, ..Title::default() };
    // A card, something usual, something silent, something fast, and a card.
    let clips = vec![title.clone().into(), Clip::new(0, 4 * S, 1.0), Clip { volume: 0.0, ..Clip::new(4 * S, 6 * S, 1.0) }, Clip::new(6 * S, 14 * S, 8.0), title.into()];
    let edit = |song: Music, rows: Rows| Edit { clips: clips.clone(), music: Some(song), rows, ..sounding(Sound::default()) };
    let said = |e: &Edit| {
        let cuts = movie.cuts(e);
        hear(&movie, &cuts, &Sounds::new(&movie, e, &cuts, None), 0)
    };
    let near = |v: &[i16], s: f64, want: i32| {
        let got = i32::from(v[(s * HZ as f64) as usize]);
        assert!((got - want).abs() <= 2, "{got} and not {want} at {s} s");
    };
    let all = said(&edit(song.clone(), Rows::default()));
    assert_eq!(all.len(), 11 * HZ);
    for (at, want) in [(0.5, 4000), (1.9, 4000), (2.5, 5000), (5.9, 5000), (6.5, 4000), (8.5, 4000), (10.9, 4000)] {
        near(&all, at, want);
    }
    // It begins again without a hole and without a crackle. Two equal ends are a
    // little louder together, because they are the same.
    assert!(all.iter().all(|v| *v >= 3990 || *v == 0) || all[..11 * HZ - HZ / 50].iter().all(|v| *v >= 3990));
    assert!(step(&all) < 60, "{}", step(&all));

    // Only one part of it, which fades out.
    let part = Music { start: Some(S), end: Some(4 * S), fades: true, volume: 1.0, ..song.clone() };
    let v = said(&edit(part, Rows::default()));
    for (at, want) in [(1.0, 0), (2.9, 1000), (3.1, 9000), (4.4, 9000), (5.25, 3000), (5.99, 1000), (6.5, 0)] {
        near(&v, at, want);
    }
    // Muted, and with a file that has gone.
    let muted = Rows { music: Row { hidden: true, locked: false }, ..Rows::default() };
    let without = said(&Edit { music: None, ..edit(song.clone(), Rows::default()) });
    assert_eq!(said(&edit(song.clone(), muted)), without);
    assert_eq!(said(&edit(Music { file: "7.wav".into(), ..song.clone() }, Rows::default())), without);

    // It is heard without any other sound too, from anywhere.
    let alone = Edit { rows: Rows { microphone: Row { hidden: true, locked: false }, ..Rows::default() }, ..edit(song, Rows::default()) };
    let cuts = movie.cuts(&alone);
    let v = hear(&movie, &cuts, &Sounds::new(&movie, &alone, &cuts, None), 7 * S);
    assert_eq!((v.len(), v[HZ]), (4 * HZ, 4000));
}

#[test]
fn a3_music_gets_quieter_under_speech_and_comes_back_softly() {
    let dir = tempfile::tempdir().unwrap();
    // Three seconds of nothing, eight of a voice, and five of nothing.
    let mic = [vec![0; 3 * HZ], voice(), vec![0; 5 * HZ]].concat();
    let p = project(dir.path(), &[(Some(&mic), None)]);
    let song = Music { quieter: true, volume: 1.0, ..music(&p, &vec![6000; 20 * HZ]) };
    let movie = Movie::open(&p).unwrap();
    let talks = Talks { recorded: Some(Arc::new(Talk::of_recording(&movie, || true).unwrap().unwrap())), ..Talks::default() };
    let mut edit = Edit { music: Some(song), ..sounding(Sound::default()) };
    // How loud the music alone is, at every moment.
    let alone = |edit: &Edit| {
        let cuts = movie.cuts(edit);
        let quieter = Quieter::is_wanted(edit).then(|| Arc::new(Quieter::new(&movie, edit, &cuts, &talks)));
        let with = hear(&movie, &cuts, &Sounds::new(&movie, edit, &cuts, quieter), 0);
        let without = hear(&movie, &cuts, &Sounds::new(&movie, &Edit { music: None, ..edit.clone() }, &cuts, None), 0);
        // Without its very end, which is soft.
        with[..with.len() - HZ / 50].iter().zip(without).map(|(a, b)| i32::from(*a) - i32::from(b)).collect::<Vec<_>>()
    };
    let at = |v: &[i32], s: f64| v[(s * HZ as f64) as usize];
    let v = alone(&edit);
    println!("{:?}", (0..32).map(|i| at(&v, f64::from(i) * 0.5)).collect::<Vec<_>>());
    assert!((at(&v, 1.0) - 6000).abs() <= 2 && (at(&v, 15.5) - 6000).abs() <= 2);
    // A quarter is 12 dB less.
    let low = v[4 * HZ..10 * HZ].iter().filter(|v| **v < 1600).count() as f64 / (6 * HZ) as f64;
    assert!(low > 0.8, "{low}");
    // It takes about a second to come back, and never jumps.
    let most = v.windows(480).enumerate().map(|(i, w)| ((w[479] - w[0]).abs(), i)).max().unwrap();
    assert!(most.0 < 520, "{most:?}");
    // A muted voice, or the switch: always equally loud.
    edit.rows.microphone.hidden = true;
    assert!(alone(&edit).iter().all(|v| (v - 6000).abs() <= 2));
    edit.rows.microphone.hidden = false;
    edit.music.as_mut().unwrap().quieter = false;
    assert!(alone(&edit).iter().all(|v| (v - 6000).abs() <= 2));
    // Nobody hears a voice where the video is silent.
    edit.music.as_mut().unwrap().quieter = true;
    edit.clips = vec![Clip::new(0, 6 * S, 1.0), Clip { volume: 0.0, ..Clip::new(6 * S, 16 * S, 1.0) }];
    let v = alone(&edit);
    assert!(at(&v, 5.5) < 1600 && at(&v, 9.0) > 5990);

    // The finished video sounds the same as the editor.
    picture(&p, 0, 16 * S);
    edit.clips.clear();
    let heard = finished(&p, &edit, dir.path());
    // Before, and long after the voice, there is only the music.
    let mean = |a: f64, b: f64| heard[(a * HZ as f64) as usize..(b * HZ as f64) as usize].iter().map(|v| f64::from(*v)).sum::<f64>() / ((b - a) * HZ as f64);
    println!("before {:.0}, under {:.0}, after {:.0}", mean(1.0, 2.0), mean(5.0, 8.0), mean(14.5, 15.5));
    assert!((mean(14.5, 15.5) - mean(1.0, 2.0)).abs() < 60.0);
    let less = mean(5.0, 8.0) / mean(1.0, 2.0);
    assert!((0.2..0.35).contains(&less), "{less}");
}

#[test]
fn a3_c9_music_and_clicks_change_while_it_plays() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![0; 12 * HZ]), None)]);
    let song = music(&p, &vec![8000; 5 * HZ]);
    let movie = Movie::open(&p).unwrap();
    let mut edit = Edit { music: Some(song), ..sounding(Sound::default()) };
    let cuts = movie.cuts(&edit);
    let of = |e: &Edit| Sounds::new(&movie, e, &cuts, None);
    let mut sounds = of(&edit);
    let mut m = Mixer::open(&movie, &cuts, &sounds, 0).unwrap().unwrap();
    let (switch, mut out) = (m.switch(), vec![]);
    type Change = (fn(&mut Edit), bool, i16);
    let changes: [Change; 5] = [
        (|_| {}, true, 4000),
        (|e| e.music.as_mut().unwrap().volume = 1.0, true, 8000),
        (|e| e.rows.music.hidden = true, false, 0),
        (|e| e.rows.music.hidden = false, false, 8000),
        (|e| e.music = None, false, 0),
    ];
    for (change, live, want) in changes {
        change(&mut edit);
        let new = of(&edit);
        assert_eq!(sounds.follow(&new), live);
        if !live {
            switch.to(&movie, &new).unwrap();
            sounds = new;
        }
        let mut v = vec![0; HZ * 2];
        assert_eq!(m.read(&mut v).unwrap(), HZ * 2);
        assert!((v[HZ * 2 - 1] - want).abs() <= 1, "{} and not {want}", v[HZ * 2 - 1]);
        out.extend(v.iter().step_by(2));
    }
    assert!(step(&out) < 20, "{}", step(&out));
}

#[test]
fn c9_every_click_is_heard_on_its_moment() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![0; 10 * HZ]), None)]);
    let mut rec = p.load().unwrap();
    rec.clicks = ClickSource::X11;
    p.save(&rec).unwrap();
    let mut events = p.event_writer().unwrap();
    // The last one lies in a part that has been cut out, and one in a part that is
    // too fast to be heard.
    for t in [1000, 1050, 4000, 6000, 9500] {
        events.write(&Event::Click { t: t * 1_000_000, button: 1 }).unwrap();
        events.write(&Event::Click { t: (t + 60) * 1_000_000, button: 0 }).unwrap();
    }
    events.sync().unwrap();
    let movie = Movie::open(&p).unwrap();
    let title = Title { length: S, ..Title::default() };
    let clips = vec![title.into(), Clip::new(0, 3 * S, 1.0), Clip::new(3 * S, 5 * S, 2.0), Clip::new(5 * S, 9 * S, 8.0)];
    for (what, volume) in [(ClickSound::Soft, 1.0), (ClickSound::Mouse, 0.5), (ClickSound::Drop, 0.25)] {
        let edit = Edit { clips: clips.clone(), click: ClickEffect { sound: what, volume, ..Edit::plain().click }, ..sounding(Sound::default()) };
        let cuts = movie.cuts(&edit);
        let v = hear(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 0);
        let one: Vec<i32> = click_alone(what, volume).iter().step_by(2).map(|v| i32::from(*v)).collect();
        let mut want = vec![0; v.len()];
        for at in [2.0, 2.05, 4.5] {
            for (w, o) in want[(at * HZ as f64).round() as usize..].iter_mut().zip(&one) {
                *w += o;
            }
        }
        let wrong = v.iter().zip(&want).map(|(a, b)| (i32::from(*a) - b).abs()).max().unwrap();
        assert!(wrong <= 2, "{what:?} {wrong}");
        // Also from the middle of a click.
        let from = hear(&movie, &cuts, &Sounds::new(&movie, &edit, &cuts, None), 2_010_000_000);
        assert!(apart(&from, &v[(2.01 * HZ as f64).round() as usize..]) <= 2);
    }
}

#[test]
fn a3_every_kind_of_music_file_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![0; 3 * HZ]), None)]);
    let tone: Vec<i16> = (0..3 * HZ).flat_map(|n| [((n as f64 * 440.0 * std::f64::consts::TAU / HZ as f64).sin() * 10_000.0) as i16; 2]).collect();
    let songs: PathBuf = [env!("CARGO_MANIFEST_DIR"), "tests/music"].iter().collect();
    write(&dir.path().join("a.wav"), 2, &tone);
    let mut files: Vec<PathBuf> = std::fs::read_dir(songs).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_none_or(|e| e != "sh")).collect();
    assert_eq!(files.len(), 8, "{files:?}");
    files.push(dir.path().join("a.wav"));
    for from in files {
        let new = add_music(&from, &p.music(), &mut || true).unwrap();
        let (wave, round) = Wave::of_music(&p.music().join(&new.file), || true).unwrap().unwrap();
        // Some of them add a little silence at both ends.
        assert!((2_800_000_000..3_200_000_000).contains(&round), "{from:?} {round}");
        let loud = wave.loudest(S, 2 * S);
        assert!((0.25..0.36).contains(&loud), "{from:?} {loud}");
    }
}

/// A8. A voice that was spoken over this part of the video.
fn spoken_there(p: &Project, name: &str, samples: &[i16], from: i64, cuts: &Cuts) -> Take {
    std::fs::create_dir_all(p.voice()).unwrap();
    write(&p.voice().join(name), 1, samples);
    Take::new(name.into(), &(from..from + samples.len() as i64 * S / i64::from(RATE)), cuts)
}

#[test]
fn a8_a_new_voice_takes_the_place_of_the_old_one() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(Some(&vec![4000; 8 * HZ]), Some(&[1000, 1000].repeat(8 * HZ)))]);
    let movie = Movie::open(&p).unwrap();
    let mut edit = sounding(Sound::default());
    let cuts = movie.cuts(&edit);
    edit.add_take(spoken_there(&p, "1.wav", &vec![-2000; 2 * HZ], 3 * S, &cuts), &cuts);
    let say = |edit: &Edit| {
        let cuts = movie.cuts(edit);
        hear(&movie, &cuts, &Sounds::new(&movie, edit, &cuts, None), 0)
    };
    let at = |v: &[i16], s: f64| (f64::from(v[(s * HZ as f64) as usize]) / 10.0).round() as i32 * 10;
    let v = say(&edit);
    assert_eq!([2.99, 3.02, 4.0, 4.98, 5.01].map(|s| at(&v, s)), [5000, -1000, -1000, -1000, 5000], "the computer's sound stays");
    // One goes over into the other within 10 ms.
    assert!(step(&v) < 60, "{}", step(&v));
    // Both voices follow the microphone's volume, and the new one also its own.
    let mut quiet = edit.clone();
    (quiet.sound.microphone, quiet.takes[0].volume) = (0.5, 0.5);
    assert_eq!([2.0, 4.0].map(|s| at(&say(&quiet), s)), [3000, 500]);
    // A silent segment does not make it silent.
    quiet.clips = vec![Clip { volume: 0.0, ..Clip::new(0, 8 * S, 1.0) }];
    assert_eq!([2.0, 4.0].map(|s| at(&say(&quiet), s)), [0, -500]);
    // Without the recorded voice, only the new one.
    let mut alone = edit.clone();
    alone.sound.recorded = false;
    assert_eq!([2.0, 4.0].map(|s| at(&say(&alone), s)), [1000, -1000]);
    // Muted are both.
    alone.rows.microphone.hidden = true;
    assert_eq!([2.0, 4.0].map(|s| at(&say(&alone), s)), [1000, 1000]);
    // A cut in the middle of it, a title card there, and the rest twice as fast.
    let card = Title { length: S, ..Title::default() };
    let mut cut = edit.clone();
    cut.clips = vec![Clip::new(0, 4 * S, 1.0), card.into(), Clip::new(4 * S + S / 2, 8 * S, 2.0)];
    let v = say(&cut);
    assert_eq!([2.9, 3.5, 3.99, 4.5, 5.1, 5.24, 5.3].map(|s| at(&v, s)), [5000, -1000, -1000, 0, -1000, -1000, 5000]);
    // Nothing of the old voice is left at the cut.
    assert!(v[4 * HZ - 1000..5 * HZ + 11_000].iter().all(|v| *v <= 0), "{:?}", v[4 * HZ - 1000..5 * HZ + 11_000].iter().max());
    // Its file is gone, so the old voice is back.
    std::fs::remove_file(p.voice().join("1.wav")).unwrap();
    assert_eq!(at(&say(&edit), 4.0), 5000);
}

#[test]
fn a8_a_voice_without_a_microphone_and_in_a_title_card() {
    let dir = tempfile::tempdir().unwrap();
    let p = project(dir.path(), &[(None, Some(&vec![0; 2 * 4 * HZ]))]);
    let movie = Movie::open(&p).unwrap();
    let card = Title { length: 2 * S, ..Title::default() };
    let mut edit = Edit { clips: vec![card.into(), Clip::new(0, 4 * S, 1.0)], ..sounding(Sound::default()) };
    let cuts = movie.cuts(&edit);
    // Every sample says its own number.
    let count: Vec<i16> = (0..2 * HZ).map(|n| (n / 4) as i16).collect();
    edit.add_take(spoken_there(&p, "1.wav", &count, S, &cuts), &cuts);
    let sounds = Sounds::new(&movie, &edit, &cuts, None);
    let v = hear(&movie, &cuts, &sounds, 0);
    assert_eq!((v[HZ - 1], v[3 * HZ]), (0, 0));
    for n in [2000, HZ - 1, HZ, HZ + 1, 2 * HZ - 2000] {
        assert!((i32::from(v[HZ + n]) - n as i32 / 4).abs() <= 1, "{n}: {}", v[HZ + n]);
    }
    // From the middle, it is the same.
    let late = hear(&movie, &cuts, &sounds, 2 * S + S / 2);
    assert!(apart(&late[5000..10_000], &v[2 * HZ + HZ / 2 + 5000..][..5000]) <= 1);
}

#[test]
fn a8_a_voice_fits_the_video_whatever_the_microphones_clock_does() {
    let dir = tempfile::tempdir().unwrap();
    // The clock of the microphone is 300 ppm too fast, and it ran 2.5 s before the video.
    let (rate, early, long) = (f64::from(RATE) * 1.0003, 2.5, 90);
    let mut raw = vec![0i16; ((f64::from(long) + early + 0.5) * rate) as usize];
    for s in 0..long {
        // A short beep in the middle of each second.
        let first = ((f64::from(s) + 0.5 + early) * rate) as usize;
        raw[first..first + 480].fill(9000);
    }
    let path = dir.path().join("raw.wav");
    write(&path, 1, &raw);
    // Readings are off by up to 3 ms.
    let readings: Vec<(f64, f64)> = (0..long * 5).map(|i| {
        let t = f64::from(i) * 0.2;
        (t, (t + early + f64::from(i * 7919 % 7 - 3) / 1000.0) * rate)
    }).collect();
    let folder = dir.path().join("voice");
    let file = save_take(&path, &readings, i64::from(long) * S, &folder).unwrap();
    let mut w = WavReader::open(&folder.join(&file)).unwrap();
    assert_eq!((w.samples, w.channels), (long as u64 * u64::from(RATE), 1));
    let mut v = vec![0; w.samples as usize];
    w.read(&mut v).unwrap();
    let mut worst = 0.0f64;
    for s in 0..long as usize {
        let first = s * HZ + v[s * HZ..(s + 1) * HZ].iter().position(|v| *v > 4500).unwrap();
        worst = worst.max((first as f64 / HZ as f64 - s as f64 - 0.5).abs() * 1000.0);
    }
    println!("at most {worst:.2} ms off");
    assert!(worst < 1.0, "{worst}");
    // Another one gets another name, and nothing is left of one that fails.
    assert_ne!(save_take(&path, &readings, S, &folder).unwrap(), file);
    assert!(save_take(&path, &[], S, &folder).is_err() && save_take(&dir.path().join("no.wav"), &readings, S, &folder).is_err());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
}

#[test]
fn a8_music_gets_quieter_under_both_voices() {
    let dir = tempfile::tempdir().unwrap();
    let said = voice();
    let long = said.len() as i64 * S / i64::from(RATE);
    // The new voice is much quieter, with a fan beside it.
    let quiet: Vec<i16> = with_fan(&said.iter().map(|v| v / 5).collect::<Vec<_>>(), 60.0);
    let mic = [with_fan(&said, 100.0), vec![0; said.len() + 6 * HZ]].concat();
    let p = project(dir.path(), &[(Some(&mic), None)]);
    let song = Music { quieter: true, volume: 1.0, fades: false, ..music(&p, &vec![3000; 40 * HZ]) };
    let mut edit = sounding(Sound::default());
    let movie = Movie::open(&p).unwrap();
    let cuts = movie.cuts(&edit);
    let from = long + 3 * S;
    edit.add_take(spoken_there(&p, "7.wav", &quiet, from, &cuts), &cuts);
    let make = |edit: &Edit| {
        let take = Talk::of_take(&movie, "7.wav", || true).unwrap().unwrap();
        let talks = Talks { recorded: Talk::of_recording(&movie, || true).unwrap().map(Arc::new), takes: [("7.wav".to_owned(), Arc::new(take))].into() };
        let quieter = Quieter::is_wanted(edit).then(|| Arc::new(Quieter::new(&movie, edit, &cuts, &talks)));
        hear(&movie, &cuts, &Sounds::new(&movie, edit, &cuts, quieter), 0)
    };
    let v = make(&edit);
    let part = |v: &[i16], from: i64| v[(from * i64::from(RATE) / S) as usize..][..said.len()].to_vec();
    // Both sound as they were recorded, without the soft ends of the new one.
    assert_eq!(apart(&part(&v, 0), &mic[..said.len()]), 0);
    assert!(apart(&part(&v, from)[500..said.len() - 500], &quiet[500..said.len() - 500]) <= 1);
    // The music alone: quiet under both, and loud between them.
    edit.music = Some(song);
    let with = make(&edit);
    let music = |a: i64, b: i64| {
        let (a, b) = ((a * i64::from(RATE) / S) as usize, (b * i64::from(RATE) / S) as usize);
        (a..b).map(|i| f64::from(with[i]) - f64::from(v[i])).sum::<f64>() / (b - a) as f64
    };
    let all = [music(S, long - S), music(long + 9 * S / 4, long + 5 * S / 2), music(from + S, from + long - S)];
    println!("music under the old voice, between, under the new one: {all:.0?}");
    assert!(all[0] < 1500.0 && all[1] > 2800.0 && all[2] < 1500.0);
    // The finished video sounds the same as the editor.
    picture(&p, 0, mic.len() as i64 * S / i64::from(RATE));
    let heard = finished(&p, &edit, dir.path());
    let (a, b) = (db(&part(&heard, from)), db(&part(&with, from)));
    println!("in the video {a:.1} dB, in the editor {b:.1} dB");
    assert!((a - b).abs() < 0.5);
}
