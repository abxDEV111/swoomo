//! Needs a sound server: run in scripts/x11-box.sh, where it stays silent.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Input, RATE, Silent, now_ns};

/// Waits for the first sound to arrive. The silent speaker prepares 2 s in one
/// go when nobody listens, and only then becomes quick.
fn arrived<T>(from: &Mutex<Vec<T>>) {
    let start = Instant::now();
    while from.lock().unwrap().is_empty() {
        assert!(start.elapsed().as_secs() < 5, "nothing arrives");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The clock of the sound being played must agree with the clock of the same
/// sound being recorded.
#[test]
#[ignore = "plays a tone"]
fn the_clock_tells_what_is_heard() {
    let audio = Audio::connect().unwrap();
    let heard = Arc::new(Mutex::new(vec![]));
    let h = heard.clone();
    let recording = audio.record(&Input::System, move |b| h.lock().unwrap().extend_from_slice(b)).unwrap();
    arrived(&heard);
    // A second of silence, and then a tone.
    let mut n = 0usize;
    let playing = audio.play(move |out| {
        for v in out.chunks_mut(2) {
            v.fill(if n >= RATE as usize && (n / 24).is_multiple_of(2) { 9000 } else { 0 });
            n += 1;
        }
        out.len()
    }).unwrap();
    std::thread::sleep(Duration::from_millis(1700));
    let play = (0..50).find_map(|_| playing.clock().unwrap()).unwrap();
    let rec = (0..50).find_map(|_| recording.clock().unwrap()).unwrap();
    let begun = play.t - (play.sample as i64 - i64::from(RATE)) * 1_000_000_000 / i64::from(RATE);
    let at = heard.lock().unwrap().iter().position(|v| *v > 4000).unwrap() as i64 / 2;
    let came = rec.t - (rec.sample as i64 - at) * 1_000_000_000 / i64::from(RATE);
    let off = (came - begun) as f64 / 1e6;
    println!("the two clocks differ by {off:.1} ms, {} ms after the start", (now_ns() - begun) / 1_000_000);
    assert!(off.abs() < 15.0, "{off}");
    drop(playing);
    std::thread::sleep(Duration::from_millis(400));
    let h = heard.lock().unwrap();
    assert!(h[h.len() - 2000..].iter().all(|v| *v == 0), "it goes on after the drop");
}

/// R6 and R7: the bar's meters show how loud it is, and stop when dropped.
#[test]
#[ignore = "plays a tone"]
fn meters_follow_the_sound() {
    let audio = Audio::connect().unwrap();
    let peaks = Arc::new(Mutex::new(vec![]));
    let p = peaks.clone();
    let ear = audio.listen(&Input::System, move |v| p.lock().unwrap().push(v)).unwrap();
    arrived(&peaks);
    peaks.lock().unwrap().clear();
    let mut n = 0usize;
    let playing = audio.play(move |out| {
        for v in out.chunks_mut(2) {
            v.fill((16384.0 * (n as f64 * 0.05).sin()) as i16);
            n += 1;
        }
        out.len()
    }).unwrap();
    std::thread::sleep(Duration::from_millis(2000));
    let loud = std::mem::take(&mut *peaks.lock().unwrap());
    drop(playing);
    std::thread::sleep(Duration::from_millis(1500));
    let quiet = std::mem::take(&mut *peaks.lock().unwrap());
    drop(ear);
    std::thread::sleep(Duration::from_millis(300));
    peaks.lock().unwrap().clear();
    std::thread::sleep(Duration::from_millis(500));
    println!("{} peaks in 2 s, the last {:?}, then {:?}", loud.len(), loud.last(), quiet.last());
    assert!((15..=30).contains(&loud.len()), "{}", loud.len());
    assert!((loud.last().unwrap() - 0.5).abs() < 0.02 && *quiet.last().unwrap() == 0.0);
    assert!(peaks.lock().unwrap().is_empty(), "it goes on after the drop");
}

/// R7: when `silent` says so, nothing but zeros are recorded, and else they are not.
#[test]
#[ignore = "plays a tone and mutes the speakers"]
fn r7_muted_speakers_are_noticed() {
    let pactl = |args: &[&str]| assert!(std::process::Command::new("pactl").args(args).status().unwrap().success());
    let audio = Audio::connect().unwrap();
    let mut n = 0usize;
    let _playing = audio.play(move |out| {
        for v in out.chunks_mut(2) {
            v.fill((16384.0 * (n as f64 * 0.05).sin()) as i16);
            n += 1;
        }
        out.len()
    }).unwrap();
    let loudest = Arc::new(Mutex::new(vec![]));
    let l = loudest.clone();
    let _recording = audio.record(&Input::System, move |b| l.lock().unwrap().push(b.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0))).unwrap();
    arrived(&loudest);
    let muted = Some(Silent::Muted);
    for (what, to, expected) in [("volume", "100%", None), ("mute", "1", muted), ("mute", "0", None), ("volume", "0%", muted), ("volume", "20%", None)] {
        pactl(&[&format!("set-sink-{what}"), "silent", to]);
        std::thread::sleep(Duration::from_millis(700));
        loudest.lock().unwrap().clear();
        std::thread::sleep(Duration::from_millis(400));
        let peak = loudest.lock().unwrap().iter().copied().max().unwrap();
        println!("{what} {to}: {:?}, loudest {peak}", audio.silent().unwrap());
        assert_eq!(audio.silent().unwrap(), expected);
        assert_eq!(peak == 0, expected.is_some(), "{peak}");
    }
    pactl(&["load-module", "module-null-sink", "sink_name=auto_null"]);
    pactl(&["set-default-sink", "auto_null"]);
    assert_eq!(audio.silent().unwrap(), Some(Silent::NoSpeakers));
}
