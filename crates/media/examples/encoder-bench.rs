//! Measures our encoders on a raw 1920x1080 BGRx clip.
//!
//! Usage: encoder-bench <clip.bgr0> <seconds> <h264|jpeg> <threads> [out.mkv]
//! `scripts/encoder-bench.sh` makes the clips and runs every case.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;
use swoomo_media::*;

const FRAME: usize = 1920 * 1080 * 4;

fn cpu_seconds() -> f64 {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = s.rsplit(") ").next().unwrap_or_default().split(' ').collect();
    (11..13).filter_map(|i| fields.get(i)?.parse::<f64>().ok()).sum::<f64>() / 100.0
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let [_, clip, secs, codec, threads, ..] = &a[..] else { anyhow::bail!("see the top of this file for usage") };
    let (secs, threads): (f64, u16) = (secs.parse()?, threads.parse()?);
    let clip = std::fs::read(clip)?;
    let frames: Vec<Picture> =
        clip.as_chunks::<FRAME>().0.iter().map(|data| Picture { data, stride: 7680, width: 1920, height: 1080 }).collect();
    let (count, bytes) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let mut times: Vec<f64> = vec![];
    let (start, cpu) = (Instant::now(), cpu_seconds());
    if codec == "h264" {
        let settings = H264Settings { width: 1920, height: 1080, fps: 60.0, qp: 24, threads, careful: false };
        let mut e = H264Encoder::new(settings)?;
        let mut file = None;
        while start.elapsed().as_secs_f64() < secs {
            let n = count.fetch_add(1, Relaxed);
            let t = n as i64 * 1_000_000_000 / 60;
            let one = Instant::now();
            let (data, key) = e.encode(&frames[n % frames.len()], t)?;
            times.push(one.elapsed().as_secs_f64() * 1e3);
            bytes.fetch_add(data.len(), Relaxed);
            if let Some(path) = a.get(5) {
                let w = match &mut file {
                    Some(w) => w,
                    None => file.insert(MkvWriter::create(path.as_ref(), Codec::H264, e.private(), 1920, 1080)?),
                };
                w.write(&Packet { t, key, data })?;
            }
        }
        if let Some(f) = file {
            f.finish(count.load(Relaxed) as i64 * 1_000_000_000 / 60)?;
        }
    } else {
        let all = std::sync::Mutex::new(&mut times);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| -> anyhow::Result<()> {
                    let (mut e, mut mine) = (JpegEncoder::new(90)?, vec![]);
                    while start.elapsed().as_secs_f64() < secs {
                        let n = count.fetch_add(1, Relaxed);
                        let one = Instant::now();
                        bytes.fetch_add(e.encode(&frames[n % frames.len()])?.len(), Relaxed);
                        mine.push(one.elapsed().as_secs_f64() * 1e3);
                    }
                    all.lock().unwrap().extend(mine);
                    Ok(())
                });
            }
        });
    }
    let (n, el) = (count.load(Relaxed) as f64, start.elapsed().as_secs_f64());
    let fps = n / el;
    times.sort_by(f64::total_cmp);
    println!(
        "{codec} {threads} thread(s) {fps:6.0} fps  {:5.1} ms a frame, slowest 1% over {:5.1}  {:4.2} cores at 60 fps  {:6.1} Mbit/s",
        times.iter().sum::<f64>() / n,
        times[times.len() * 99 / 100],
        (cpu_seconds() - cpu) / el * 60.0 / fps,
        bytes.load(Relaxed) as f64 * 480.0 / n / 1e6,
    );
    Ok(())
}
