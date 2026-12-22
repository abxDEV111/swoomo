//! Lists microphones, then measures a sound source. Saves no audio.
//!
//! Usage: sound-check [system|microphone] [seconds]

use std::time::{Duration, Instant};
use swoomo_audio::{Audio, Input};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let input = match args.next().as_deref() {
        Some("microphone") => Input::Microphone(None),
        _ => Input::System,
    };
    let secs: u64 = args.next().map_or(Ok(4), |s| s.parse())?;
    let audio = Audio::connect()?;
    for m in audio.microphones()? {
        println!("microphone: {}{}", m.name, if m.is_default { " (default)" } else { "" });
    }
    let stream = audio.record(&input, |_| {})?;
    let (mut readings, mut late, mut peak) = (vec![], 0, 0f32);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        std::thread::sleep(Duration::from_millis(100));
        peak = peak.max(stream.level());
        match stream.clock()? {
            Some(c) => readings.push(c),
            None => late += 1,
        }
    }
    let (Some(a), Some(b)) = (readings.first(), readings.last()) else {
        anyhow::bail!("no usable clock readings, {late} rejected");
    };
    let rate = (b.sample - a.sample) as f64 / (b.t - a.t) as f64;
    let off = |c: &swoomo_audio::ClockReading| (((c.sample - a.sample) as f64 / rate - (c.t - a.t) as f64) / 1e6).abs();
    let worst = readings.iter().map(off).fold(0.0, f64::max);
    println!("{input:?}: {} channel(s), {} samples received, {:.1} samples/s", stream.channels, stream.samples(), rate * 1e9);
    println!("{} clock readings within {worst:.1} ms of a steady line, {late} rejected; loudest {peak:.3}", readings.len());
    Ok(())
}
