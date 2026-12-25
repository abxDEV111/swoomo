//! How loud something is for people, in LUFS (ITU-R BS.1770-4). Our ears hear
//! high sounds better than low ones, and pauses do not make a voice quieter.

use crate::filter::Filter;

/// The weighting of the standard, for 48,000 samples a second.
pub fn weighting() -> [Filter; 2] {
    [
        Filter::new([1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85], [-1.690_659_293_182_41, 0.732_480_774_215_85]),
        Filter::new([1.0, -2.0, 1.0], [-1.990_047_454_833_98, 0.990_072_250_366_21]),
    ]
}

/// From the mean square of weighted samples, where 1.0 is full scale. A voice is
/// the same on both sides, so it counts twice.
pub fn lufs(power: f64) -> f64 {
    10.0 * (2.0 * power).max(1e-20).log10() - 0.691
}

/// Of a whole sound, from its weighted power in steps of 10 ms. Quiet passages do
/// not count. None if there is nothing but silence.
pub fn whole(power: impl Iterator<Item = f64>) -> Option<f64> {
    let mut sums = vec![0.0];
    for p in power {
        sums.push(sums[sums.len() - 1] + p);
    }
    // Blocks of 400 ms, one every 100 ms.
    const BLOCK: usize = 40;
    let blocks: Vec<f64> = if sums.len() <= BLOCK {
        vec![sums[sums.len() - 1] / (sums.len() - 1).max(1) as f64]
    } else {
        (0..sums.len() - BLOCK).step_by(10).map(|i| (sums[i + BLOCK] - sums[i]) / BLOCK as f64).collect()
    };
    let mean = |least: f64| {
        let loud = blocks.iter().filter(|p| lufs(**p) > least);
        let (sum, n) = loud.fold((0.0, 0), |a, p| (a.0 + p, a.1 + 1));
        (n > 0).then(|| lufs(sum / f64::from(n)))
    };
    mean(mean(-70.0)? - 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::STEP;

    fn tone(hz: f64, db: f64, steps: usize) -> Vec<f64> {
        let (mut w, k) = (weighting(), 10f64.powf(db / 20.0));
        let mut one = |n: usize| w.iter_mut().fold(k * (n as f64 * hz * std::f64::consts::TAU / 48_000.0).sin(), |v, f| f.run(v)).powi(2);
        (0..steps).map(|s| (0..STEP).map(|i| one(s * STEP + i)).sum::<f64>() / STEP as f64).collect()
    }

    #[test]
    fn a2_loudness_follows_the_standard() {
        // The first cases of EBU Tech 3341.
        let near = |p: Vec<f64>, to: f64| assert!((whole(p.into_iter()).unwrap() - to).abs() < 0.1);
        near(tone(1000.0, -23.0, 2000), -23.0);
        near(tone(1000.0, -33.0, 2000), -33.0);
        near([tone(1000.0, -36.0, 1000), tone(1000.0, -23.0, 6000), tone(1000.0, -36.0, 1000)].concat(), -23.0);
        near([tone(1000.0, -72.0, 1000), tone(1000.0, -36.0, 1000), tone(1000.0, -23.0, 6000), tone(1000.0, -36.0, 1000), tone(1000.0, -72.0, 1000)].concat(), -23.0);
        assert_eq!(whole(std::iter::repeat_n(0.0, 500)), None);
        assert_eq!(whole(std::iter::empty()), None);
        // Shorter than one block.
        near(tone(1000.0, -20.0, 20), -20.0);
    }
}
