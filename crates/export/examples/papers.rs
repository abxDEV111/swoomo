//! L1. All wallpapers on one sheet, in a wide and in an upright form:
//! `cargo run --release -p swoomo-export --example papers -- out.png`

fn main() -> anyhow::Result<()> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "papers.png".into());
    let (w, h, gap) = (480usize, 270usize, 12usize);
    let (width, height) = (4 * (w + gap) + gap, 3 * (h + gap) + gap + 420 + gap);
    let mut all = vec![40u8; width * height * 4];
    let mut put = |i: &swoomo_render::NoteImage, x: usize, y: usize| {
        for (n, row) in i.rgba.chunks(i.width as usize * 4).enumerate() {
            all[((y + n) * width + x) * 4..][..row.len()].copy_from_slice(row);
        }
    };
    let start = std::time::Instant::now();
    for (i, name) in swoomo_export::PAPERS.iter().enumerate() {
        put(&swoomo_export::paper(name, (w as u32, h as u32)).expect(name), gap + i % 4 * (w + gap), gap + i / 4 * (h + gap));
        if i % 2 == 0 {
            put(&swoomo_export::paper(name, (236, 420)).expect(name), gap + i / 2 * (236 + gap), 3 * (h + gap) + gap);
        }
    }
    println!("{:.0} ms for all of them", start.elapsed().as_secs_f32() * 1000.0);
    for name in swoomo_export::PAPERS {
        let start = std::time::Instant::now();
        swoomo_export::paper(name, (1920, 1080));
        println!("{name}: {:.0} ms in 1080p", start.elapsed().as_secs_f32() * 1000.0);
    }
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out)?), width as u32, height as u32);
    e.set_color(png::ColorType::Rgba);
    all.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    e.write_header()?.write_image_data(&all)?;
    Ok(())
}
