//! Measures a whole export at 1080p60: read, draw with zooms, encode.
//!
//! Usage: export-speed <recording.mkv> <seconds of video> <gpu|cpu> <openh264|x264|nothing|pipe> [out.mkv]
//! `pipe` writes raw NV12 pictures to the standard output, for another encoder.
//! `NOTES=20` in front adds that many texts and shapes. All of them are there all
//! the time. `GLASS=0.3` is a magnifying glass at the pointer, so large.
//! `scripts/export-speed.sh` makes the recordings and runs every case.

use anyhow::Context;
use std::io::Write;
use std::sync::Arc;
use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};
use swoomo_media::*;
use swoomo_notes::{Painter, Scale};
use swoomo_project::{Note, NoteKind, TextStyle};
use swoomo_render::*;

const W: u32 = 1920;
const H: u32 = 1080;

/// A text or a shape, and its corner from its middle.
type Drawn = (Arc<NoteImage>, f32, f32);

/// They are drawn for the closest zoom, as the app does.
const LEVEL: f32 = 2.0;

/// The usual ones, in turns.
fn texts(count: usize) -> Vec<Drawn> {
    let text = |words: &str, style: TextStyle| Note { words: words.into(), style, color: style.color(), ..Note::new(NoteKind::Text, 1.6) };
    let shape = |kind| Note::new(kind, 16.0 / 9.0);
    let all = [text("Press Publish", TextStyle::Label), shape(NoteKind::Arrow), Note { fill: 0.2, width: 0.15, ..shape(NoteKind::Box) }, shape(NoteKind::Number), text("Done!", TextStyle::Accent), shape(NoteKind::Circle), text("A new way", TextStyle::Title)];
    let mut painter = Painter::new(".".into());
    let scale = Scale { unit: (W as f32, H as f32), pixels: 1.0, part: (0.0, 0.0), level: LEVEL, tight: false };
    let made = (0..count).filter_map(|i| painter.draw(&Note { number: i as u32, ..all[i % all.len()].clone() }, &scale, None));
    made.map(|d| (Arc::new(NoteImage { width: d.width, height: d.height, rgba: d.rgba }), d.left as f32, d.top as f32)).collect()
}

/// Two seconds in, two seconds near, two seconds out, two seconds far. The
/// place changes each time, and the cursor never rests.
fn scene(n: usize, texts: &[Drawn], glass: Option<f32>) -> Scene {
    let t = n as f32 / 60.0;
    let ease = |v: f32| v * v * (3.0 - 2.0 * v);
    let near = match t % 8.0 {
        v if v < 2.0 => ease(v / 2.0),
        v if v < 4.0 => 1.0,
        v if v < 6.0 => ease((6.0 - v) / 2.0),
        _ => 0.0,
    };
    let zoom = 1.0 + near;
    let (w, h) = (W as f32 / zoom, H as f32 / zoom);
    let place = (t / 8.0).floor();
    let part = |k: f32| 0.5 + 0.5 * (place * k).sin();
    let view = Area::new((W as f32 - w) * part(2.3), (H as f32 - h) * part(4.1), w, h);
    let notes = texts.iter().enumerate().map(|(i, (image, left, top))| {
        let (x, y) = (270.0 + (i % 5) as f32 * 340.0 + left, 170.0 + (i / 5 % 4) as f32 * 240.0 + top);
        let (w, h) = (image.width as f32 / LEVEL, image.height as f32 / LEVEL);
        NoteAt { image: image.clone(), area: Area::new((x - view.x) * zoom, (y - view.y) * zoom, w * zoom, h * zoom), alpha: 1.0, above: false, clip: None }
    }).collect();
    Scene {
        background: [[0.36, 0.25, 0.83], [0.93, 0.42, 0.45]],
        wall: None,
        card: Area::new(96.0, 54.0, 1728.0, 972.0),
        corner: 16.0,
        inset: 0.0,
        inset_color: [0.0; 3],
        shadow: Shadow { strength: 0.5, blur: 40.0, down: 14.0 },
        source: Area::new(0.0, 0.0, W as f32, H as f32),
        view,
        dim: 0.0,
        lights: vec![],
        lenses: glass.map(|size| Lens { x: 960.0 + 700.0 * (t * 0.9).sin(), y: 540.0 + 400.0 * (t * 1.3).cos(), radius: size * 540.0, level: 2.0, line: 6.0, rim: 1.2, shadow: Shadow { strength: 0.5, blur: 26.0, down: 8.0 }, alpha: 1.0 }).into_iter().collect(),
        rings: vec![],
        cursor: Some(CursorAt { image: 0, alpha: 1.0, trail: (8.0, 6.0), x: 960.0 + 700.0 * (t * 0.9).sin(), y: 540.0 + 400.0 * (t * 1.3).cos(), scale: 0.9 }),
        notes,
        camera: None,
    }
}

/// Reads the recording again from its start when it ends.
struct Reader {
    path: String,
    mkv: MkvReader,
    decoder: Decoder,
}

impl Reader {
    fn open(path: &str) -> anyhow::Result<Self> {
        let mkv = MkvReader::open(path.as_ref())?;
        let decoder = Decoder::new(mkv.codec, &mkv.private)?;
        Ok(Self { path: path.into(), mkv, decoder })
    }

    fn next(&mut self, out: &mut Frame) -> anyhow::Result<()> {
        let p = match self.mkv.next_packet()? {
            Some(p) => p,
            None => {
                *self = Self::open(&self.path)?;
                self.mkv.next_packet()?.context("the recording is empty")?
            }
        };
        self.decoder.decode_frame(&p.data, out)
    }
}

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let [_, clip, secs, draw, encode, ..] = &a[..] else { anyhow::bail!("see the top of this file for usage") };
    let out = a.get(5);
    let frames = (secs.parse::<f64>()? * 60.0) as usize;
    let rgba = (0..32 * 32).flat_map(|i| if i % 32 <= i / 32 { [255, 255, 255, 255] } else { [0; 4] }).collect();
    let cursors = Arc::new(vec![CursorImage { width: 32, height: 32, hot: (0.0, 0.0), rgba }]);
    let texts = texts(std::env::var("NOTES").map_or(0, |n| n.parse().unwrap_or(0)));
    let glass = std::env::var("GLASS").ok().and_then(|v| v.parse().ok());
    let mut renderer = match draw.as_str() {
        "gpu" => Renderer::Gpu(Box::new(Gpu::new(W, H, Format::Yuv, cursors)?)),
        _ => Renderer::Cpu(Cpu::new(W, H, Format::Yuv, cursors)?),
    };
    let name = renderer.name();
    let mut reader = Reader::open(clip)?;
    let start = Instant::now();
    let (mut reading, mut drawing) = (Duration::ZERO, Duration::ZERO);
    let (encoding, bytes) = std::thread::scope(|s| -> anyhow::Result<_> {
        let (read_tx, read_rx) = sync_channel::<Frame>(3);
        let (read_back, read_used) = sync_channel::<Frame>(8);
        let (drawn_tx, drawn_rx) = sync_channel::<Yuv>(3);
        let (drawn_back, drawn_used) = sync_channel::<Yuv>(8);
        let reading = &mut reading;
        let read = s.spawn(move || -> anyhow::Result<()> {
            for _ in 0..frames {
                let mut img = read_used.try_recv().unwrap_or_default();
                let one = Instant::now();
                reader.next(&mut img)?;
                *reading += one.elapsed();
                if read_tx.send(img).is_err() {
                    break;
                }
            }
            Ok(())
        });
        let encoder = s.spawn(move || -> anyhow::Result<(Duration, usize)> {
            let threads = std::thread::available_parallelism()?.get().min(8) as u16;
            let mut e = H264Encoder::new(H264Settings { width: W, height: H, fps: 60.0, qp: std::env::var("QP").map_or(21, |q| q.parse().unwrap_or(21)), threads, careful: true })?;
            let (mut busy, mut bytes, mut file, mut pairs, mut outside) = (Duration::ZERO, 0, None, vec![], None::<X264>);
            for (n, img) in drawn_rx.iter().enumerate() {
                let one = Instant::now();
                match encode.as_str() {
                    "openh264" => {
                        let t = n as i64 * 1_000_000_000 / 60;
                        let (data, key) = e.encode_yuv(&img, t)?;
                        bytes += data.len();
                        if let Some(path) = out {
                            let w = match &mut file {
                                Some(w) => w,
                                None => file.insert(MkvWriter::create(path.as_ref(), Codec::H264, e.private(), W, H)?),
                            };
                            w.write(&Packet { t, key, data })?;
                        }
                    }
                    "x264" => {
                        let e = match &mut outside {
                            Some(e) => e,
                            None => {
                                let ffmpeg = std::path::Path::new(".deps/sw/bin/ffmpeg");
                                let crf = std::env::var("CRF").map_or(15, |q| q.parse().unwrap_or(15));
                                outside.insert(X264::new(&X264Settings { ffmpeg, width: W, height: H, fps: 60, crf, sound: None }, out.context("needs a file")?.as_ref())?)
                            }
                        };
                        e.encode(&img)?;
                    }
                    "pipe" => {
                        let (light, color) = img.data.split_at((W * H) as usize);
                        pairs.clear();
                        for row in color.as_chunks::<{ W as usize }>().0 {
                            let (u, v) = row.split_at(W as usize / 2);
                            pairs.extend(u.iter().zip(v).flat_map(|(u, v)| [*u, *v]));
                        }
                        std::io::stdout().write_all(light)?;
                        std::io::stdout().write_all(&pairs)?;
                    }
                    _ => {}
                }
                busy += one.elapsed();
                let _ = drawn_back.try_send(img);
            }
            if let (Some(e), Some(path)) = (outside, out) {
                e.finish()?;
                bytes = std::fs::metadata(path)?.len() as usize;
            }
            if let Some(f) = file {
                f.finish(frames as i64 * 1_000_000_000 / 60)?;
            }
            Ok((busy, bytes))
        });
        for n in 0..frames {
            let img = read_rx.recv().context("reading stopped")?;
            let one = Instant::now();
            renderer.draw(&scene(n, &texts, glass), &img, true, None)?;
            drawing += one.elapsed();
            let _ = read_back.try_send(img);
            while renderer.is_full() || (n + 1 == frames && renderer.waiting() > 0) {
                let mut out = drawn_used.try_recv().unwrap_or_default();
                let one = Instant::now();
                renderer.take(&mut out.data)?;
                (out.width, out.height) = (W, H);
                drawing += one.elapsed();
                drawn_tx.send(out).ok().context("the encoder stopped")?;
            }
        }
        drop(drawn_tx);
        read.join().expect("reader")?;
        encoder.join().expect("encoder")
    })?;
    let took = start.elapsed().as_secs_f64();
    let ms = |d: Duration| d.as_secs_f64() * 1e3 / frames as f64;
    eprintln!(
        "{:3.0} s of video in {took:5.1} s  {:4.0} fps   read {:4.1}  draw {:4.1}  encode {:4.1} ms a frame  {:5.1} Mbit/s  {name}",
        frames as f64 / 60.0,
        frames as f64 / took,
        ms(reading),
        ms(drawing),
        ms(encoding),
        bytes as f64 * 480.0 / frames as f64 / 1e6,
    );
    Ok(())
}
