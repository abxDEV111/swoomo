//! Draws every shape in every style into one picture, to judge the artwork.
//!
//! Usage: sheet <out.png> [pixels per unit]

use swoomo_cursors::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let scale = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let styles = &Style::ALL[..5];
    let cell = draw(Shape::Arrow, Style::Pop, scale, 0).expect("a drawing").width as usize;
    let columns = 23;
    let block = Shape::ALL.len().div_ceil(columns);
    let (w, h) = (cell * columns, cell * block * styles.len());
    let mut out = vec![255u8; w * h * 3];
    for (s, style) in styles.iter().enumerate() {
        for (i, shape) in Shape::ALL.iter().enumerate() {
            let d = draw(*shape, *style, scale, 2).expect("a drawing");
            let (ox, oy) = (i % columns * cell, (s * block + i / columns) * cell);
            for (n, p) in d.rgba.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (ox + n % cell, oy + n / cell);
                let back = if (i + s) % 2 == 0 { [246.0, 247.0, 250.0] } else { [38.0, 42.0, 54.0] };
                for c in 0..3 {
                    let v = back[c] + (f32::from(p[c]) - back[c]) * f32::from(p[3]) / 255.0;
                    out[(y * w + x) * 3 + c] = v as u8;
                }
            }
        }
    }
    let file = std::fs::File::create(&a[1]).expect("cannot write");
    let mut e = png::Encoder::new(file, w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.write_header().and_then(|mut w| w.write_image_data(&out)).expect("cannot write");
}
