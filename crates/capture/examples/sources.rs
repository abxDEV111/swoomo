//! Lists what can be recorded through X11.

use swoomo_capture::x11;

fn main() -> anyhow::Result<()> {
    for m in x11::monitors()? {
        println!("monitor {}: {}x{}{}", m.name, m.area.width, m.area.height, if m.primary { " (main)" } else { "" });
    }
    for w in x11::windows()? {
        println!("window {:#x}: {}", w.id, w.title);
    }
    Ok(())
}
