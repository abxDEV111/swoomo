//! Saves the main screen as a PNG. For looking at the invisible test screen.
//!
//! Usage: screenshot FILE.png

use swoomo_capture::still;
use swoomo_capture::x11::{Target, X11};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).expect("which file?");
    let s = still(X11::connect(Target::Monitor(None))?)?;
    let mut e = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), s.width, s.height);
    e.set_color(png::ColorType::Rgba);
    e.set_depth(png::BitDepth::Eight);
    e.write_header()?.write_image_data(&s.rgba)?;
    Ok(())
}
