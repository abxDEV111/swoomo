//! E21, E6. Measures the small copy: how long it takes to make, how large it
//! is, and how long a jump takes with and without it.
//!
//! Usage: fast-editing new PROJECT 1080|2160 SECONDS CLIP...    makes a test recording
//!        fast-editing measure PROJECT CACHE

use anyhow::Context;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use swoomo_audio::WavWriter;
use swoomo_export::{Glance, Look, Movie, Player, Small, Wave, copies_size};
use swoomo_media::{Codec, H264Encoder, H264Settings, MkvWriter, Packet, Picture};
use swoomo_project::{Project, Track};
use swoomo_render::{Format, Gpu, Scene};

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Numbers that look random and are the same every time.
fn random(seed: &mut u64) -> u64 {
    *seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    *seed >> 33
}

/// The clips of `scripts/bench-clips.sh`, one after another. On a 4K screen,
/// everything is twice as large.
fn new(dir: &Path, k: usize, seconds: usize, clips: &[&str]) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir.join("media"))?;
    let (width, height) = (1920 * k, 1080 * k);
    let clips = clips.iter().map(std::fs::read).collect::<Result<Vec<_>, _>>()?;
    let settings = H264Settings { width: width as u32, height: height as u32, fps: 60.0, qp: 24, threads: 4, careful: false };
    let mut e = H264Encoder::new(settings)?;
    let mut file = None;
    let count = seconds * 60;
    let mut data = vec![];
    for n in 0..count {
        let pictures = clips[n * clips.len() / count].as_chunks::<{ 1920 * 1080 * 4 }>().0;
        let picture = &pictures[n % pictures.len()];
        data.clear();
        for row in picture.chunks(1920 * 4) {
            let from = data.len();
            row.as_chunks::<4>().0.iter().for_each(|p| (0..k).for_each(|_| data.extend_from_slice(p)));
            (1..k).for_each(|_| data.extend_from_within(from..from + width * 4));
        }
        let t = n as i64 * 1_000_000_000 / 60;
        let (packet, key) = e.encode(&Picture { data: &data, stride: width * 4, width: width as u32, height: height as u32 }, t)?;
        // The encoder knows its header after the first picture.
        let w = match &mut file {
            Some(w) => w,
            None => file.insert(MkvWriter::create(&dir.join("media/screen-0001.mkv"), Codec::H264, e.private(), width as u32, height as u32)?),
        };
        w.write(&Packet { t, key, data: packet })?;
    }
    let end = count as i64 * 1_000_000_000 / 60;
    file.context("no pictures")?.finish(end)?;
    let mut sound = WavWriter::create(&dir.join("media/microphone.wav"), 1, 48000)?;
    let voice: Vec<i16> = (0..seconds * 48000).map(|i| {
        let t = i as f32 / 48000.0;
        ((t * 900.0).sin() * (t * 3.0).sin().abs() * (t * 0.7).sin().max(0.0) * 20000.0) as i16
    }).collect();
    sound.write(&voice)?;
    sound.finish()?;
    let recording = format!(
        r#"{{"schema_version": 2, "state": "finished", "backend": "fake", "source": {{"kind": "screen", "name": "Fake"}},
        "start_ns": 1000000000, "cursor": "separate", "clicks": "x11", "sections": [{{"start_ns": 1000000000, "end_ns": {},
        "width": {width}, "height": {height}, "screen": "screen-0001.mkv", "microphone": "microphone.wav"}}]}}"#,
        1_000_000_000 + end
    );
    std::fs::write(dir.join("recording.json"), recording)?;
    std::fs::write(dir.join("events.jsonl"), "")?;
    Ok(())
}

fn report(name: &str, mut v: Vec<f64>) {
    let fast = v.iter().filter(|v| **v <= 20.0).count();
    v.sort_by(f64::total_cmp);
    println!("{name}: {:.1} ms usually, {:.1} ms at worst, {fast} of {} within 20 ms", v[v.len() / 2], v[v.len() - 1], v.len());
}

/// Jumps to moments all over the video, each until the right picture is handed
/// to the graphics card. After the first 20, the original follows, as in the
/// editor. Without the copy, that is all there is to wait for.
fn jumps(look: &Look, player: &mut Player, gpu: &mut Gpu, count: usize) -> anyhow::Result<[Vec<f64>; 2]> {
    let size = (1920, 1080);
    let view = gpu.screen().create_view(&Default::default());
    let (mut seed, mut right, mut exact) = (7, vec![], vec![]);
    for n in 0..count {
        let t = random(&mut seed) as i64 * 1000 % look.cuts().length();
        let start = Instant::now();
        let scene = look.scene(t, size);
        let mut waiting = true;
        loop {
            let shot = player.approach(look, t, &scene, Some(Instant::now()))?;
            if shot.small || shot.there {
                gpu.show(&Scene { source: shot.source, ..scene.clone() }, shot.screen, shot.new, shot.film, &view)?;
                if std::mem::take(&mut waiting) {
                    right.push(ms(start));
                }
            }
            if shot.there {
                break exact.push(ms(start));
            } else if n >= 20 && shot.small {
                break;
            }
        }
    }
    Ok([right, exact])
}

/// Plays for some seconds as the editor does: at every sixtieth of a second,
/// the moment of the clock. Returns how many moments showed in time, and how
/// many of them came from the copy.
fn plays(look: &Look, player: &mut Player, gpu: &mut Gpu, seconds: usize) -> anyhow::Result<(usize, usize)> {
    let view = gpu.screen().create_view(&Default::default());
    let (start, mut shown, mut soft) = (Instant::now(), 0, 0);
    player.set_playing(true);
    loop {
        let n = (start.elapsed().as_secs_f64() * 60.0) as usize;
        if n >= seconds * 60 {
            break;
        }
        let t = n as i64 * 1_000_000_000 / 60 % look.cuts().length();
        let scene = look.scene(t, (1920, 1080));
        let mut until = Instant::now() + Duration::from_millis(25);
        let mut first = true;
        loop {
            let shot = player.approach(look, t, &scene, Some(until))?;
            if first {
                gpu.show(&Scene { source: shot.source, ..scene.clone() }, shot.screen, shot.new, shot.film, &view)?;
                (shown, soft) = (shown + 1, soft + usize::from(shot.small));
            }
            if shot.enough || (start.elapsed().as_secs_f64() * 60.0) as usize > n {
                break;
            }
            first = false;
            until = Instant::now() + Duration::from_millis(5);
        }
        let next = (n + 1) as f64 / 60.0 - start.elapsed().as_secs_f64();
        std::thread::sleep(Duration::from_secs_f64(next.max(0.0)));
    }
    player.set_playing(false);
    Ok((shown, soft))
}

fn measure(project: &Project, cache: &Path) -> anyhow::Result<()> {
    let movie = Arc::new(Movie::open(project)?);
    let look = Look::new(&movie, &project.load_edit()?)?;
    let seconds = movie.length() as f64 / 1e9;
    let mut gpu = Gpu::new(1920, 1080, Format::Bgrx, look.cursors((1920, 1080)))?;
    let [_, exact] = jumps(&look, &mut movie.player(), &mut gpu, 20)?;
    report("jump without the copy", exact);
    let playing = |name: &str, (shown, soft): (usize, usize)| println!("{name}: {:.0} pictures a second, {:.0} % from the copy", shown as f64 / 6.0, soft as f64 / shown as f64 * 100.0);
    playing("playing without the copy", plays(&look, &mut movie.player(), &mut gpu, 6)?);
    let t = Instant::now();
    let small = Arc::new(Small::open(&movie, Some(cache))?);
    println!("open: {:.1} ms", ms(t));
    let t = Instant::now();
    let wave = Wave::open(&movie, small.dir(), Track::Microphone, || true)?;
    println!("wave: {:.0} ms for a minute of sound, {}", ms(t) * 60.0 / seconds, if wave.is_some() { "made" } else { "no sound" });
    let t = Instant::now();
    small.make(&movie, || 0, || true);
    anyhow::ensure!(small.done() == 1.0, "the copy is not complete");
    println!("copy: {:.1} s of work and {:.1} MB for a minute of video", ms(t) / 1000.0 * 60.0 / seconds, copies_size(cache) as f64 / 1e6 * 60.0 / seconds);
    let mut player = movie.player();
    player.use_small(small.clone());
    let [right, exact] = jumps(&look, &mut player, &mut gpu, 100)?;
    report("jump with the copy", right);
    report("  the original after it", exact);
    playing("playing with the copy", plays(&look, &mut player, &mut gpu, 6)?);
    let (mut glance, mut seed) = (Glance::new(movie.clone(), small), 9);
    let mut little = |exact: bool| (0..100).map(|_| {
        let t = Instant::now();
        glance.at(random(&mut seed) as i64 * 1000 % movie.length(), None, 108, exact).map(|_| ms(t))
    }).collect::<anyhow::Result<Vec<f64>>>();
    report("small picture for the timeline", little(false)?);
    report("picture under the mouse", little(true)?);
    Ok(())
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    match &a.iter().map(String::as_str).collect::<Vec<_>>()[1..] {
        ["new", dir, rows, seconds, clips @ ..] => new(dir.as_ref(), rows.parse::<usize>()? / 1080, seconds.parse()?, clips),
        ["measure", project, cache] => measure(&Project::open(project.as_ref())?, cache.as_ref()),
        _ => anyhow::bail!("see the top of this file for usage"),
    }
}
