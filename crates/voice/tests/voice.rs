//! A real voice, with noise that is made up here. Where it comes from is in
//! `README.md`.

use std::ops::Range;
use swoomo_audio::WavReader;
use swoomo_voice::{CLEAN, Cleaned, LOUD, Listener, PODCAST, STEP, Shaper, Sound, clean, curve, loudness, seconds};

fn voice() -> Vec<i16> {
    let mut file = WavReader::open(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/voice.wav").as_ref()).unwrap();
    let mut sound = vec![0; file.samples as usize];
    assert_eq!(file.read(&mut sound).unwrap(), 8 * 48_000);
    sound
}

/// Always the same numbers between −1 and 1.
fn dice(mut seed: u64) -> impl FnMut() -> f64 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed as f64 / u64::MAX as f64 * 2.0 - 1.0
    }
}

/// A fan: mostly low, and always the same. `loud` is its usual sample.
fn fan(samples: usize, loud: f64) -> Vec<f64> {
    let (mut next, mut low) = (dice(7), 0.0);
    (0..samples)
        .map(|n| {
            low += (next() - low) * 0.06;
            loud * (low * 8.0 + 0.6 * (n as f64 * std::f64::consts::TAU * 120.0 / 48_000.0).sin())
        })
        .collect()
}

fn keys(samples: usize) -> Vec<f64> {
    let mut next = dice(5);
    (0..samples).map(|n| next() * 9000.0 * (-((n % 9100) as f64) / 160.0).exp()).collect()
}

fn mix(a: &[i16], times: f64, b: &[f64]) -> Vec<i16> {
    a.iter().zip(b).map(|(a, b)| (f64::from(*a) * times + b).round() as i16).collect()
}

fn run(sound: &[i16], steps: Range<u64>) -> Cleaned {
    clean(steps, &mut |from, out| {
        let from = (from as usize).min(sound.len());
        let n = out.len().min(sound.len() - from);
        out[..n].copy_from_slice(&sound[from..from + n]);
        out[n..].fill(0);
        Ok(())
    })
    .unwrap()
}

fn whole(sound: &[i16]) -> Cleaned {
    run(sound, 0..(sound.len() / STEP) as u64)
}

fn shaped(sound: &Cleaned, mode: Sound) -> Vec<i16> {
    let mut l = Listener::new(mode);
    l.section();
    l.listen(&sound.samples);
    let mut out = sound.samples.clone();
    Shaper::new(mode, curve(&l.finish(), &sound.talk, &mode).into(), 0).run(&mut out);
    out
}

fn db(samples: &[i16]) -> f64 {
    10.0 * (samples.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / samples.len() as f64 / 32768f64.powi(2)).max(1e-12).log10()
}

/// How much two sounds are the same, from 0.0 to 1.0, when the second is so many
/// samples later.
fn same(a: &[i16], b: &[i16], later: i64) -> f64 {
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for i in 2000..a.len() - 2000 {
        let (x, y) = (f64::from(a[i]), f64::from(b[(i as i64 + later) as usize]));
        (ab, aa, bb) = (ab + x * y, aa + x * x, bb + y * y);
    }
    ab / (aa * bb).sqrt()
}

/// Nobody speaks here: from 3.2 to 4.4 s.
const PAUSE: Range<usize> = 153_600..211_200;

#[test]
fn a2_noise_goes_and_the_voice_stays_in_its_place() {
    let voice = voice();
    let noisy = mix(&voice, 1.0, &fan(voice.len(), 160.0));
    assert!((14.0..20.0).contains(&(db(&voice) - db(&noisy[PAUSE]))), "the fan is {:.1} dB", db(&noisy[PAUSE]) - db(&voice));
    let out = whole(&noisy);
    assert_eq!(out.samples.len(), voice.len());
    assert_eq!(out.talk.len(), voice.len() / STEP);
    let (before, after) = (db(&noisy[PAUSE]), db(&out.samples[PAUSE]));
    assert!(after < before - 25.0, "{before:.1} dB of noise became {after:.1}");
    // Not a single sample too early or too late, and still the same voice.
    let now = same(&voice, &out.samples, 0);
    assert!(now > 0.95, "{now:.3}");
    assert!((-480..=480).step_by(12).all(|later| later == 0 || same(&voice, &out.samples, later) < now));
}

#[test]
fn a2_two_parts_of_a_sound_fit_together() {
    let voice = voice();
    let noisy = mix(&voice, 1.0, &fan(voice.len(), 160.0));
    let all = whole(&noisy);
    let second = run(&noisy, 400..800);
    let apart: Vec<i16> = second.samples.iter().zip(&all.samples[400 * STEP..]).map(|(a, b)| a - b).collect();
    assert!(db(&apart) < db(&voice) - 40.0, "they differ by {:.1} dB, and the voice has {:.1}", db(&apart), db(&voice));
}

#[test]
fn a2_every_mode_has_its_loudness_and_nothing_is_too_loud() {
    let voice = voice();
    // The second half was spoken far away from the microphone.
    let half = voice.len() / 2;
    let mut uneven = voice.clone();
    uneven[half..].iter_mut().for_each(|s| *s /= 4);
    let apart = |s: &[i16]| loudness(&s[..half]).unwrap() - loudness(&s[half..]).unwrap();
    for (name, mode, wanted, closer) in [("clean", CLEAN, -16.0, 5.0), ("podcast", PODCAST, -16.0, 8.0), ("loud", LOUD, -14.0, 8.0)] {
        for (what, sound) in [("even", &voice), ("uneven", &uneven)] {
            let cleaned = whole(sound);
            let out = shaped(&cleaned, mode);
            let now = loudness(&out).unwrap();
            assert!((now - wanted).abs() < 0.3, "{name}, {what}: {now:.2} LUFS");
            let most = out.iter().map(|s| s.unsigned_abs()).max().unwrap();
            assert!(most <= 26_800, "{name}, {what}: {most}");
            if what == "uneven" {
                let less = apart(&cleaned.samples) - apart(&out);
                assert!(less > closer, "{name}: the halves came only {less:.1} dB closer");
            }
        }
    }
}

#[test]
fn a2_a_voice_sounds_the_same_from_wherever_it_starts() {
    let sound = whole(&voice());
    for mode in [CLEAN, PODCAST, LOUD] {
        let mut l = Listener::new(mode);
        l.section();
        l.listen(&sound.samples);
        let curve = curve(&l.finish(), &sound.talk, &mode);
        let mut s = Shaper::new(mode, curve.into(), 0);
        let mut all = sound.samples.clone();
        s.run(&mut all);
        let from = 100_123;
        s.begin(from - Shaper::WARM);
        let mut part = sound.samples[(from - Shaper::WARM) as usize..][..30_000].to_vec();
        s.run(&mut part);
        let far = part.iter().zip(&all[(from - Shaper::WARM) as usize..]).skip(Shaper::WARM as usize).map(|(a, b)| (a - b).abs()).max();
        assert!(far.unwrap() <= 2, "{far:?}");
    }
}

#[test]
fn a1_it_knows_when_nobody_speaks() {
    let voice = voice();
    let silent = vec![0; voice.len()];
    let long = |s: &[i16]| seconds(&whole(s).talk);
    for (name, noise) in [("a fan", fan(voice.len(), 300.0)), ("keys", keys(voice.len())), ("nothing", vec![0.0; voice.len()])] {
        let found = long(&mix(&silent, 1.0, &noise));
        assert!(found < 0.3, "{name}: {found:.1} s of a voice");
    }
    let mut next = dice(3);
    let hiss: Vec<f64> = (0..voice.len()).map(|_| next() * 90.0).collect();
    assert!(long(&mix(&silent, 1.0, &hiss)) < 0.3);
    for (name, times, noise) in [("clear", 1.0, vec![0.0; voice.len()]), ("quiet", 0.03, vec![0.0; voice.len()]), ("with a fan", 1.0, fan(voice.len(), 300.0)), ("with keys", 1.0, keys(voice.len()))] {
        let found = long(&mix(&voice, times, &noise));
        assert!(found > 2.5, "{name}: only {found:.1} s of a voice");
    }
}

#[test]
fn a2_without_a_voice_nothing_changes() {
    let noise = Cleaned { samples: mix(&[0; 48_000], 1.0, &fan(48_000, 300.0)), talk: vec![10; 100] };
    let mut l = Listener::new(LOUD);
    l.section();
    l.listen(&noise.samples);
    let curve = curve(&l.finish(), &noise.talk, &LOUD);
    assert!(curve.len() == 1001 && curve.iter().all(|f| *f == 1.0));
    assert_eq!(seconds(&noise.talk), 0.0);
    // Not even from a recording without any sound.
    assert_eq!(swoomo_voice::curve(&Listener::new(LOUD).finish(), &[], &LOUD), [1.0]);
    assert_eq!(loudness(&[]), None);
}
