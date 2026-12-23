//! For tests. With SWOOMO_PLACES set to a file, the names and places of all
//! controls are always written there. So a script can find a button by its name,
//! as a person does, and not by a place that changes with every new design.
//!
//! Each line has the left, top, width and height in pixels, then `on`, `off` or
//! `-`, then `ready` or `grey`, then the name. Tabs are between them.

use eframe::egui::{Context, FullOutput, Plugin};
use std::fmt::Write;
use std::path::PathBuf;

struct Places {
    file: PathBuf,
    last: String,
}

impl Plugin for Places {
    fn debug_name(&self) -> &'static str {
        "places"
    }

    fn setup(&mut self, ctx: &Context) {
        // This is what a screen reader gets as well.
        ctx.enable_accesskit();
    }

    fn output_hook(&mut self, _: &Context, out: &mut FullOutput) {
        let Some(tree) = &out.platform_output.accesskit_update else { return };
        let k = f64::from(out.pixels_per_point);
        let mut text = String::new();
        for (_, n) in &tree.nodes {
            let (Some(name), Some(b)) = (n.label().or(n.value()), n.bounds()) else { continue };
            let on = n.toggled().map_or("-", |t| if format!("{t:?}") == "True" { "on" } else { "off" });
            let ready = if n.is_disabled() { "grey" } else { "ready" };
            let _ = writeln!(text, "{:.0}\t{:.0}\t{:.0}\t{:.0}\t{on}\t{ready}\t{}", b.x0 * k, b.y0 * k, (b.x1 - b.x0) * k, (b.y1 - b.y0) * k, name.replace(['\n', '\t'], " "));
        }
        if text != self.last {
            // Nobody ever reads half of it.
            let new = self.file.with_extension("new");
            if std::fs::write(&new, &text).and_then(|()| std::fs::rename(&new, &self.file)).is_ok() {
                self.last = text;
            }
        }
    }
}

pub fn watch(ctx: &Context) {
    if let Some(file) = std::env::var_os("SWOOMO_PLACES") {
        ctx.add_plugin(Places { file: file.into(), last: String::new() });
    }
}
