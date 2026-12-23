//! Tries the real camera for a few seconds: its light goes on. Prints how it
//! works and how even its times are. Keeps no picture.
//!
//!   camera list | camera try [seconds] [NAME]

use swoomo_camera::{Camera, Choice, list};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_none_or(|a| a != "try") {
        for f in list() {
            println!("{}", f.name);
        }
        return Ok(());
    }
    let seconds: f64 = args.get(1).map_or(Ok(3.0), |s| s.parse())?;
    let begun = std::time::Instant::now();
    let mut c = Camera::open(&args.get(2).map_or(Choice::First, |n| Choice::Name(n.clone())))?;
    println!("{}: {}x{}, {:?} pictures a second", c.name, c.width, c.height, c.fps());
    let (mut times, mut ages, mut bytes, mut first) = (vec![], vec![], 0, None);
    while begun.elapsed().as_secs_f64() < seconds {
        if let Some(s) = c.shot()? {
            first.get_or_insert_with(|| begun.elapsed());
            let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
            ages.push((now.tv_sec * 1_000_000_000 + now.tv_nsec - s.t) / 1_000_000);
            times.push(s.t);
            bytes += s.jpeg.len();
        }
    }
    let mut steps: Vec<i64> = times.windows(2).map(|t| (t[1] - t[0]) / 100_000).collect();
    steps.sort_unstable();
    ages.sort_unstable();
    println!("first picture after {:?}, {} pictures, {} KB each", first, times.len(), bytes / times.len().max(1) / 1000);
    if let (Some(a), Some(b)) = (steps.first(), steps.last()) {
        println!("steps in 0.1 ms: {a} to {b}, usually {}. Age on arrival: {} to {} ms", steps[steps.len() / 2], ages[0], ages[ages.len() - 1]);
    }
    Ok(())
}
