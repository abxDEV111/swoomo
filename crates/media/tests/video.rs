use std::path::Path;
use swoomo_media::*;

/// Text-like detail that moves, so a wrong or swapped frame is obvious.
fn frame(n: u32, width: u32, height: u32) -> Image {
    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let ink = (x / 3 + (y + n * 4) / 5 * 7) % 11 < 3;
            let v = if ink { 220 } else { 30 };
            data.extend([v, v, if x < width / 2 { v } else { 200 }, 0]);
        }
    }
    Image { data, width, height }
}

/// Average colour error per channel.
fn error(a: &Image, b: &Image) -> f64 {
    let mut sum = 0u64;
    for y in 0..a.height.min(b.height) as usize {
        let (ra, rb) = (&a.data[y * a.width as usize * 4..], &b.data[y * b.width as usize * 4..]);
        for x in 0..a.width.min(b.width) as usize {
            sum += (0..3).map(|c| u64::from(ra[x * 4 + c].abs_diff(rb[x * 4 + c]))).sum::<u64>();
        }
    }
    sum as f64 / f64::from(a.width * a.height * 3)
}

fn settings(width: u32, height: u32) -> H264Settings {
    H264Settings { width, height, fps: 60.0, qp: 24, threads: 1, careful: false }
}

fn write(path: &Path, codec: Codec, frames: u32, w: u32, h: u32) -> Vec<Packet> {
    let mut h264 = H264Encoder::new(settings(w, h)).unwrap();
    let mut jpeg = JpegEncoder::new(90).unwrap();
    let mut out = None;
    let mut packets = vec![];
    for n in 0..frames {
        let img = frame(n, w, h);
        let t = i64::from(n) * 16_700_000; // 0.1 ms steps, as the file stores them
        let (data, key) = match codec {
            Codec::H264 => h264.encode(&img.as_picture(), t).unwrap(),
            Codec::Jpeg => (jpeg.encode(&img.as_picture()).unwrap(), true),
        };
        let private = if codec == Codec::H264 { h264.private() } else { &[] };
        let out = out.get_or_insert_with(|| MkvWriter::create(path, codec, private, w, h).unwrap());
        let p = Packet { t, key, data };
        out.write(&p).unwrap();
        packets.push(p);
    }
    out.unwrap().finish(i64::from(frames) * 16_700_000).unwrap();
    packets
}

#[test]
fn both_codecs_come_back_with_the_right_picture_and_time() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, w, h) in [(Codec::H264, 320, 180), (Codec::H264, 321, 181), (Codec::Jpeg, 321, 181)] {
        let path = dir.path().join(format!("{codec:?}{w}.mkv"));
        let written = write(&path, codec, 250, w, h);
        let mut r = MkvReader::open(&path).unwrap();
        assert_eq!((r.codec, r.width, r.height), (codec, w, h));
        let mut d = Decoder::new(r.codec, &r.private).unwrap();
        let (mut img, mut n, mut first, mut worst) = (Image::default(), 0, 0f64, 0f64);
        while let Some(p) = r.next_packet().unwrap() {
            assert_eq!(p, written[n]);
            d.decode(&p.data, &mut img).unwrap();
            let want = frame(n as u32, w, h);
            let e = error(&want, &img);
            worst = worst.max(e);
            if n == 0 {
                first = e;
            }
            // Later frames must stay as good as the first one.
            assert!(e < first * 1.3 + 0.5, "{codec:?} {w}x{h} frame {n}: off by {e:.1}, the first by {first:.1}");
            assert!(e * 2.0 < error(&frame(n as u32 + 1, w, h), &img), "frame {n} looks like another frame");
            n += 1;
        }
        println!("{codec:?} {w}x{h}: first frame off by {first:.2}, worst {worst:.2}");
        assert_eq!(n, 250);
    }
}

#[test]
fn any_frame_can_be_reached_from_any_other() {
    let dir = tempfile::tempdir().unwrap();
    for codec in [Codec::H264, Codec::Jpeg] {
        let path = dir.path().join(format!("{codec:?}.mkv"));
        // Over 3 s apart, blocks start a new cluster.
        let written = write(&path, codec, 400, 64, 48);
        let frames = MkvReader::frames(&path).unwrap();
        assert!(frames.iter().map(|f| (f.t, f.key)).eq(written.iter().map(|p| (p.t, p.key))));
        let mut r = MkvReader::open(&path).unwrap();
        for i in [399, 0, 250, 120, 121, 399, 5] {
            r.jump(&frames[i]).unwrap();
            assert_eq!(r.next_packet().unwrap().unwrap(), written[i]);
            assert_eq!(r.next_packet().unwrap(), written.get(i + 1).cloned());
        }
    }
}

#[test]
fn colours_are_exact_on_flat_areas() {
    for bgr in [[0, 0, 0], [255, 255, 255], [40, 40, 220], [200, 60, 30], [50, 180, 60]] {
        let data = [bgr[0], bgr[1], bgr[2], 0].repeat(64 * 64);
        let img = Image { data, width: 64, height: 64 };
        let mut e = H264Encoder::new(settings(64, 64)).unwrap();
        let (h, _) = e.encode(&img.as_picture(), 0).unwrap();
        let j = JpegEncoder::new(90).unwrap().encode(&img.as_picture()).unwrap();
        for (codec, private, data) in [(Codec::H264, e.private(), h), (Codec::Jpeg, &[][..], j)] {
            let mut out = Image::default();
            Decoder::new(codec, private).unwrap().decode(&data, &mut out).unwrap();
            let e = error(&img, &out);
            assert!(e < 2.5, "{codec:?} {bgr:?} is off by {e:.1}");
        }
    }
}

#[test]
fn a_file_cut_anywhere_keeps_every_whole_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mkv");
    let written = write(&path, Codec::H264, 200, 64, 48);
    let bytes = std::fs::read(&path).unwrap();
    let cut = dir.path().join("cut.mkv");
    let mut best = 0;
    // Every byte of the header and the last frames, and samples in between.
    let edges = |n: &usize| *n < 600 || n + 1500 > bytes.len() || n.is_multiple_of(211);
    for len in (0..bytes.len()).filter(edges) {
        // Also what a power cut can leave: the size grew, the data did not.
        for zeros in [0, 4096] {
            let mut part = bytes[..len].to_vec();
            part.resize(len + zeros, 0);
            std::fs::write(&cut, part).unwrap();
            let Ok(mut r) = MkvReader::open(&cut) else {
                assert_eq!(best, 0, "could not open a file cut at {len}");
                continue;
            };
            let mut n = 0;
            while let Ok(Some(p)) = r.next_packet() {
                // With zeros, the torn frame itself may come back damaged.
                if p != written[n] {
                    assert!(zeros > 0);
                    break;
                }
                n += 1;
            }
            assert!(n >= best || zeros > 0, "cut at {len} lost frames");
            best = best.max(n);
        }
    }
    assert!(best >= 199);
}

#[test]
fn damaged_files_give_errors_not_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.mkv");
    write(&path, Codec::H264, 20, 64, 48);
    let good = std::fs::read(&path).unwrap();
    let bad = dir.path().join("bad.mkv");
    let mut seed = 7u64;
    for _ in 0..400 {
        let mut b = good.clone();
        for _ in 0..3 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let at = (seed >> 33) as usize % b.len();
            b[at] = (seed >> 20) as u8;
        }
        std::fs::write(&bad, b).unwrap();
        let Ok(mut r) = MkvReader::open(&bad) else { continue };
        let Ok(mut d) = Decoder::new(r.codec, &r.private) else { continue };
        let mut img = Image::default();
        while let Ok(Some(p)) = r.next_packet() {
            let _ = d.decode(&p.data, &mut img);
        }
    }
}

#[test]
fn bad_pictures_are_refused() {
    let mut e = H264Encoder::new(settings(64, 64)).unwrap();
    let short = Picture { data: &[0; 100], stride: 256, width: 64, height: 64 };
    assert!(e.encode(&short, 0).is_err());
    assert!(JpegEncoder::new(90).unwrap().encode(&short).is_err());
    let other = frame(0, 32, 32);
    assert!(e.encode(&other.as_picture(), 0).is_err());
}

/// E21: pictures of the small copy can be read alone when that is asked for.
#[test]
fn e21_whole_pictures_come_when_they_are_wanted() {
    let mut e = H264Encoder::for_jumps(settings(320, 180), 3).unwrap();
    let mut keys = vec![];
    let mut d = None;
    for n in 0..12 {
        if n >= 6 {
            e.whole_next().unwrap();
        }
        let (data, key) = e.encode(&frame(n, 320, 180).as_picture(), i64::from(n) * 16_700_000).unwrap();
        keys.push(key);
        // One header is good for all of them.
        let mut img = Image::default();
        d.get_or_insert_with(|| Decoder::new(Codec::H264, e.private()).unwrap()).decode(&data, &mut img).unwrap();
        assert!(error(&frame(n, 320, 180), &img) < 12.0, "picture {n}");
    }
    let t = true;
    let f = false;
    assert_eq!(keys, [t, f, f, t, f, f, t, t, t, t, t, t]);
}
