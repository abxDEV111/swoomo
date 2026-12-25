//! Sends a voice through every mode, writes each result beside it, and says how
//! loud it is and how long it took.
//!
//! cargo run --release -p swoomo-voice --example voice-modes -- voice.wav [FOLDER]

use std::path::{Path, PathBuf};
use std::time::Instant;
use swoomo_audio::{WavReader, WavWriter};
use swoomo_voice::{CLEAN, LOUD, Listener, PODCAST, RATE, STEP, Shaper, clean, curve, loudness, seconds};

fn main() -> anyhow::Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    anyhow::ensure!(!args.is_empty(), "voice-modes voice.wav [FOLDER]");
    let mut file = WavReader::open(&args[0])?;
    anyhow::ensure!(file.channels == 1 && file.rate == RATE, "it needs one channel of {RATE} samples a second");
    let mut sound = vec![0; (file.samples as usize).next_multiple_of(STEP)];
    file.read(&mut sound)?;
    let long = sound.len() as f64 / f64::from(RATE);
    let say = |name: &str, s: &[i16], took: f64| {
        let peak = s.iter().map(|v| f64::from(v.unsigned_abs())).fold(1.0, f64::max) / 32768.0;
        // How far the quiet and the loud passages are apart, in blocks of 0.4 s.
        let mut all: Vec<f64> = s.chunks(RATE as usize * 2 / 5).filter_map(loudness).collect();
        all.sort_by(f64::total_cmp);
        let part = |p: f64| all.get((all.len() as f64 * p) as usize).copied().unwrap_or(0.0);
        println!("{name:<9} {:>6.1} LUFS  peak {:>5.1} dB  quiet {:>6.1}, loud {:>6.1}  {:>5.0} times as fast", loudness(s).unwrap_or(-99.0), 20.0 * peak.log10(), part(0.3), part(0.95), long / took);
    };
    let write = |name: &str, s: &[i16]| -> anyhow::Result<()> {
        let Some(dir) = args.get(1) else { return Ok(()) };
        let path = Path::new(dir).join(format!("{name}.wav"));
        let _ = std::fs::remove_file(&path);
        let mut w = WavWriter::create(&path, 1, RATE)?;
        w.write(s)?;
        w.finish()?;
        Ok(())
    };
    say("original", &sound, f64::INFINITY);
    let start = Instant::now();
    let cleaned = clean(0..(sound.len() / STEP) as u64, &mut |from, out| {
        let from = (from as usize).min(sound.len());
        let n = out.len().min(sound.len() - from);
        out[..n].copy_from_slice(&sound[from..from + n]);
        out[n..].fill(0);
        Ok(())
    })?;
    say("no noise", &cleaned.samples, start.elapsed().as_secs_f64());
    write("no-noise", &cleaned.samples)?;
    println!("{:.1} of {long:.1} s are a voice", seconds(&cleaned.talk));
    for (name, mode) in [("clean", CLEAN), ("podcast", PODCAST), ("loud", LOUD)] {
        let start = Instant::now();
        let mut l = Listener::new(mode);
        l.section();
        l.listen(&cleaned.samples);
        let c = curve(&l.finish(), &cleaned.talk, &mode);
        let mut out = cleaned.samples.clone();
        Shaper::new(mode, c.into(), 0).run(&mut out);
        say(name, &out, start.elapsed().as_secs_f64());
        write(name, &out)?;
    }
    Ok(())
}
