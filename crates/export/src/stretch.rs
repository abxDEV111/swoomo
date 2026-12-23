//! E2. Plays sound faster or slower without changing its pitch.
//!
//! The sound is taken apart into short overlapping pieces, which are put
//! together again closer or further apart. Each piece may move a little, to
//! the place where its waves continue those before it.

/// Half of a piece, in samples: 15 ms.
const HOP: usize = 720;
/// How far a piece may move to each side: 7.5 ms.
const MOVE: i64 = 360;
/// Only every so many samples are compared.
const COARSE: usize = 6;

/// Reads stereo samples from a place that may lie outside the recording.
pub type Read<'a> = dyn FnMut(i64, &mut [[f32; 2]]) -> anyhow::Result<()> + 'a;

pub struct Stretcher {
    /// Where the sound starts, and how fast it runs.
    from: f64,
    speed: f64,
    /// Pieces taken so far.
    count: u64,
    /// What would come next if the last piece simply went on.
    next: Vec<[f32; 2]>,
    /// Finished samples that were not taken yet.
    ready: Vec<[f32; 2]>,
    taken: usize,
}

/// Rises from 0 to 1. Together with its mirror image it always gives 1.
fn rise(i: usize) -> f32 {
    let v = (i as f32 + 0.5) / HOP as f32;
    0.5 - 0.5 * (v * std::f32::consts::PI).cos()
}

impl Stretcher {
    pub fn new(from: f64, speed: f64) -> Self {
        Self { from, speed, count: 0, next: vec![], ready: vec![], taken: 0 }
    }

    fn piece(&mut self, read: &mut Read) -> anyhow::Result<()> {
        // The middle of a piece is exactly on time.
        let middle = self.from + (self.count + 1) as f64 * HOP as f64 * self.speed;
        let place = middle.round() as i64 - HOP as i64;
        let mut near = vec![[0.0; 2]; 2 * HOP + 2 * MOVE as usize];
        read(place - MOVE, &mut near)?;
        // The first piece stays where it is.
        let shift = if self.next.is_empty() { MOVE as usize } else { best(&self.next, &near) };
        let piece = &near[shift..shift + 2 * HOP];
        self.ready.clear();
        self.taken = 0;
        if self.next.is_empty() {
            self.ready.extend_from_slice(&piece[..HOP]);
        } else {
            self.ready.extend(self.next.iter().zip(piece).enumerate().map(|(i, (a, b))| {
                let v = rise(i);
                [a[0] * (1.0 - v) + b[0] * v, a[1] * (1.0 - v) + b[1] * v]
            }));
        }
        self.next = piece[HOP..].to_vec();
        self.count += 1;
        Ok(())
    }

    pub fn read(&mut self, out: &mut [[f32; 2]], read: &mut Read) -> anyhow::Result<()> {
        let mut done = 0;
        while done < out.len() {
            if self.taken == self.ready.len() {
                self.piece(read)?;
            }
            let n = (self.ready.len() - self.taken).min(out.len() - done);
            out[done..done + n].copy_from_slice(&self.ready[self.taken..self.taken + n]);
            self.taken += n;
            done += n;
        }
        Ok(())
    }
}

/// How far into `near` the sound looks most like `goal`.
fn best(goal: &[[f32; 2]], near: &[[f32; 2]]) -> usize {
    let mono = |s: &[[f32; 2]]| s.iter().map(|v| v[0] + v[1]).collect::<Vec<f32>>();
    let (goal, near) = (mono(goal), mono(near));
    let alike = |shift: usize| {
        let (mut both, mut power) = (0.0f32, 1.0f32);
        for i in (0..HOP).step_by(COARSE) {
            both += goal[i] * near[shift + i];
            power += near[shift + i] * near[shift + i];
        }
        both / power.sqrt()
    };
    let most = 2 * MOVE as usize;
    let find = |all: &mut dyn Iterator<Item = usize>, start: usize| {
        // In silence every place is as good, and it stays where it is.
        all.fold((start, alike(start) + 1e-3), |a, s| { let v = alike(s); if v > a.1 { (s, v) } else { a } }).0
    };
    let rough = find(&mut (0..=most).step_by(COARSE), MOVE as usize);
    find(&mut (rough.saturating_sub(COARSE)..=(rough + COARSE).min(most)), rough)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(t: i64) -> f32 {
        // 440 Hz at 48,000 samples a second.
        8000.0 * (t as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin()
    }

    fn run(speed: f64, sound: impl Fn(i64) -> f32) -> Vec<f32> {
        let mut s = Stretcher::new(4800.0, speed);
        let mut out = vec![[0.0; 2]; 48_000];
        for part in out.chunks_mut(1111) {
            s.read(part, &mut |at, to| {
                to.iter_mut().enumerate().for_each(|(i, v)| *v = [sound(at + i as i64); 2]);
                Ok(())
            }).unwrap();
        }
        out.iter().map(|v| v[0]).collect()
    }

    #[test]
    fn e2_the_pitch_stays() {
        for speed in [0.5, 1.0, 1.25, 2.0, 4.0] {
            let out = run(speed, tone);
            // A tone crosses zero twice in each wave: 880 times a second.
            let turns = out.windows(2).filter(|w| (w[0] < 0.0) != (w[1] < 0.0)).count();
            assert!(turns.abs_diff(880) <= 12, "{speed}: {turns}");
            // No holes and no jumps between the pieces.
            let step = out.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(step < 600.0, "{speed}: {step}");
            for part in out.chunks(480) {
                assert!(part.iter().any(|v| v.abs() > 6000.0), "{speed}");
            }
        }
    }

    #[test]
    fn e2_things_are_heard_at_the_right_time() {
        for speed in [0.5, 1.5, 2.0, 4.0] {
            // A beep of half a second, starting 0.4 s in.
            let out = run(speed, |t| if (24_000..48_000).contains(&t) { tone(t) } else { 0.0 });
            let first = out.iter().position(|v| v.abs() > 1000.0).unwrap();
            let ideal = (24_000.0 - 4800.0) / speed;
            assert!((first as f64 - ideal).abs() < 900.0, "{speed}: {first} {ideal}");
        }
    }
}
