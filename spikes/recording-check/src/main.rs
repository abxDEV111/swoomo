//! Checks a finished recording of `test-target`: missed pictures, their
//! timing, and how the sound clocks compare.
//!
//! Usage: recording-check <project.swoomo>

use spike_common::Marker;
use std::path::Path;
use swoomo_audio::WavReader;
use swoomo_media::{Decoder, Image, MkvReader};
use swoomo_project::{Event, Project, Track};

const SLOT: f64 = 1e9 / 60.0;

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("which project?"))?;
    let p = Project::open(Path::new(&path))?;
    let r = p.load()?;
    let events: Vec<Event> = p.events()?.collect();
    let (mut total, mut empty) = (0.0, 0.0);
    for (i, s) in r.sections.iter().enumerate() {
        let mut m = MkvReader::open(&p.media(&s.screen)?)?;
        let mut d = Decoder::new(m.codec, &m.private)?;
        let (mut img, mut times, mut marks, mut bytes) = (Image::default(), vec![], vec![], 0);
        while let Some(k) = m.next_packet()? {
            bytes += k.data.len();
            times.push(k.t);
            d.decode(&k.data, &mut img)?;
            marks.push(Marker::read(&img.data, img.width as usize * 4).map(|m| m.frame));
        }
        let length = (s.end_ns.unwrap_or(s.start_ns) - s.start_ns) as f64;
        // Each picture fills its own 60 fps slot. Slots without one are misses.
        let slots: Vec<f64> = times.windows(2).map(|w| (((w[1] - w[0]) as f64 / SLOT).round() - 1.0).max(0.0)).collect();
        let missed = slots.iter().fold(0.0, |a, b| a + b);
        // The very next number after a gap: the screen showed nothing new.
        let next = |w: &[Option<u16>]| matches!(w, [Some(a), Some(b)] if b.wrapping_sub(*a) <= 1);
        let still = slots.iter().zip(marks.windows(2)).filter(|(_, w)| next(w)).fold(0.0, |a, (n, _)| a + n);
        let marks: Vec<u16> = marks.into_iter().flatten().collect();
        let longest = times.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0) as f64 / 1e6;
        let ordered = marks.windows(2).all(|w| w[1].wrapping_sub(w[0]) < 1 << 15);
        println!(
            "section {}: {:.1} s, {}x{}, {:?}, {} pictures, {missed} slots missed ({still} while the screen stood still), longest gap {longest:.0} ms, {:.0} Mbit/s, {} readable markers{}",
            i + 1, length / 1e9, s.width, s.height, m.codec, times.len(),
            bytes as f64 * 8e3 / length, marks.len(), if ordered { "" } else { ", OUT OF ORDER" }
        );
        total += length / SLOT;
        empty += missed;
        for (track, name) in [(Track::Microphone, &s.microphone), (Track::System, &s.system)] {
            let Some(name) = name else { continue };
            let w = WavReader::open(&p.media(name)?)?;
            let c: Vec<(f64, f64)> = events.iter().filter_map(|e| match e {
                Event::Clock { t, track: k, section, sample } if *k == track && *section == i as u32 => {
                    Some(((*t - s.start_ns) as f64 / 1e9, *sample as f64))
                }
                _ => None,
            }).collect();
            let (Some(a), Some(b)) = (c.first(), c.last()) else { println!("  {track:?}: no clock readings"); continue };
            let rate = (b.1 - a.1) / (b.0 - a.0);
            let first = a.0 - a.1 / rate;
            println!(
                "  {track:?}: {:.2} s of sound, first sample at {:+.0} ms, {rate:.1} samples/s over {} readings",
                w.samples as f64 / f64::from(w.rate), first * 1e3, c.len()
            );
        }
        if let Some(name) = &s.camera {
            let frames = MkvReader::frames(&p.media(name)?)?;
            let mut steps: Vec<i64> = frames.windows(2).map(|f| f[1].t - f[0].t).collect();
            steps.sort_unstable();
            let usual = steps.get(steps.len() / 2).copied().unwrap_or(1).max(1);
            let missed: i64 = steps.iter().map(|s| (*s as f64 / usual as f64).round() as i64 - 1).map(|n| n.max(0)).sum();
            println!(
                "  Camera: {} pictures, usually {:.1} ms apart, {missed} missed ({:.2}%), longest gap {:.0} ms, ends {:.0} ms before the end",
                frames.len(), usual as f64 / 1e6, missed as f64 * 100.0 / (frames.len() as f64 + missed as f64),
                steps.last().copied().unwrap_or(0) as f64 / 1e6, (length - frames.last().map_or(0, |f| f.t) as f64) / 1e6
            );
        }
    }
    println!("missed {:.2}% of 60 fps slots", empty / total * 100.0);
    Ok(())
}
