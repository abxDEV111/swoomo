//! How long the editor waits for a picture: playing on, jumping, and after a
//! change of the settings.
//!
//! Usage: preview-speed PROJECT

use std::time::Instant;
use swoomo_export::{Look, Movie};
use swoomo_project::Project;
use swoomo_render::{Format, Renderer};

fn main() -> anyhow::Result<()> {
    let project = Project::open(std::env::args().nth(1).expect("a project").as_ref())?;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let t = Instant::now();
    let movie = Movie::open(&project)?;
    println!("open: {:.0} ms for {:.0} s of recording", ms(t), movie.length() as f64 / 1e9);
    let t = Instant::now();
    let look = Look::new(&movie, &project.load_edit()?)?;
    println!("new settings: {:.0} ms", ms(t));
    let (size, length) = ((1280, 720), look.cuts().length());
    let t = Instant::now();
    let cursors = look.cursors(size);
    println!("draw {} pointers: {:.0} ms", cursors.len(), ms(t));
    let mut renderer = Renderer::new(size.0, size.1, Format::Bgrx, cursors)?;
    let mut player = movie.player();
    let (mut out, mut back) = (vec![], vec![]);
    let (mut second, mut other) = (Renderer::new(size.0, size.1, Format::Bgrx, look.cursors(size))?, movie.player());
    let mut show = |t: i64| -> anyhow::Result<f64> {
        let start = Instant::now();
        let scene = look.scene(t, size);
        let shot = player.show(&look, t, &scene)?;
        renderer.draw(&scene, shot.screen, shot.new, shot.film)?;
        renderer.take(&mut out)?;
        Ok(ms(start))
    };
    let report = |name: &str, mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        println!("{name}: {:.1} ms (median), {:.1} ms (worst of {})", v[v.len() / 2], v[v.len() - 1], v.len());
    };
    // The window does not wait for the card, so neither does this.
    let start = Instant::now();
    let row = 600;
    for n in 0..row {
        let t = n * 16_666_667 % length;
        let scene = look.scene(t, size);
        let shot = other.show(&look, t, &scene)?;
        second.draw(&scene, shot.screen, shot.new, shot.film)?;
        while second.is_full() {
            second.take(&mut back)?;
        }
    }
    println!("playing: {:.0} pictures a second", row as f64 / start.elapsed().as_secs_f64());
    let frames = (length / 16_666_667).min(600);
    report("one picture alone", (0..frames).map(|n| show(n * 16_666_667)).collect::<Result<_, _>>()?);
    report("jump", (0..40).map(|n| show(length / 41 * (n * 17 % 41))).collect::<Result<_, _>>()?);
    let mut third = movie.player();
    report("jump, first picture", (0..40).map(|n| {
        let start = Instant::now();
        let t = length / 41 * (n * 17 % 41);
        third.approach(&look, t, &look.scene(t, size), Some(start)).map(|_| ms(start))
    }).collect::<Result<_, _>>()?);
    Ok(())
}
