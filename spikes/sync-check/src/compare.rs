use anyhow::{Context, ensure};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

const FPS: f64 = 60.0;
const RATE: f64 = 48_000.0;
const W: usize = 64;
const H: usize = 36;

fn read(file: &Path, args: &[&str]) -> anyhow::Result<Vec<u8>> {
    let mut p = Command::new(".deps/sw/bin/ffmpeg")
        .args(["-nostdin", "-loglevel", "error", "-i"])
        .arg(file)
        .args(args)
        .arg("pipe:1")
        .stdout(Stdio::piped())
        .spawn()
        .context("run this from the project folder, after scripts/build-ffmpeg.sh")?;
    let mut out = vec![];
    p.stdout.take().context("no output")?.read_to_end(&mut out)?;
    ensure!(p.wait()?.success(), "FFmpeg failed");
    Ok(out)
}

/// Times at which `loud` begins after at least `quiet` samples without it.
fn starts(loud: impl Iterator<Item = bool>, quiet: usize, rate: f64) -> Vec<f64> {
    let (mut last, mut out) = (None, vec![]);
    for (i, _) in loud.enumerate().filter(|v| v.1) {
        if last.is_none_or(|l| i - l > quiet) {
            out.push(i as f64 / rate);
        }
        last = Some(i);
    }
    out
}

pub fn compare(file: &Path) -> anyhow::Result<()> {
    let (video, sound) = std::thread::scope(|s| {
        let scale = format!("scale={W}:{H}:flags=area,format=gray");
        let v = s.spawn(move || read(file, &["-map", "0:v", "-fps_mode", "passthrough", "-vf", &scale, "-f", "rawvideo"]));
        let a = read(file, &["-map", "0:a", "-ac", "1", "-map_metadata", "-1", "-fflags", "+bitexact", "-f", "wav"]);
        (v.join().expect("reader"), a)
    });
    let (video, sound) = (video?, sound?);
    // Compared with the picture before: a flash lights a large part at once.
    let frames = video.as_chunks::<{ W * H }>().0;
    let light = |f: &[u8; W * H]| f.iter().map(|v| i64::from(*v)).sum::<i64>();
    let steps: Vec<i64> = frames.windows(2).map(|p| light(&p[1]) - light(&p[0])).collect();
    let most = steps.iter().copied().max().context("no pictures")?;
    let flashes = starts([false].into_iter().chain(steps.iter().map(|v| *v > most * 6 / 10)), 30, FPS);
    let samples: Vec<i16> = sound.get(44..).context("no sound")?.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    let peak = samples.iter().map(|v| v.unsigned_abs()).max().context("no sound")?;
    let beeps = starts(samples.iter().map(|v| v.unsigned_abs() > peak / 3), RATE as usize / 2, RATE);

    let mut pairs = vec![];
    for b in &beeps {
        let near = flashes.iter().min_by(|x, y| (*x - b).abs().total_cmp(&(*y - b).abs()));
        if let Some(f) = near.filter(|f| (*f - b).abs() < 0.5) {
            pairs.push((*b, (f - b) * 1000.0));
        }
    }
    println!("{} beeps, {} flashes, {} pairs in {:.0} s", beeps.len(), flashes.len(), pairs.len(), frames.len() as f64 / FPS);
    ensure!(pairs.len() >= 3, "too few to compare");
    let median = |p: &[(f64, f64)]| {
        let mut v: Vec<f64> = p.iter().map(|p| p.1).collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let n = pairs.len().min(15);
    println!("flash after beep: {:.1} ms at the start, {:.1} ms at the end", median(&pairs[..n]), median(&pairs[pairs.len() - n..]));
    let (low, high) = pairs.iter().fold((f64::MAX, f64::MIN), |a, p| (a.0.min(p.1), a.1.max(p.1)));
    println!("each: {}", pairs.iter().map(|p| format!("{:.1} s {:+.0}", p.0, p.1)).collect::<Vec<_>>().join(", "));
    println!("all pairs: {low:.1} to {high:.1} ms (limit 40)");
    ensure!(low.abs().max(high.abs()) <= 40.0, "sound and picture are too far apart");
    Ok(())
}
