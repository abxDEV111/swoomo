//! Which recording pixels make up each output pixel, along one axis.
//!
//! Catmull-Rom keeps text crisp when zooming in. When the picture gets
//! smaller, the filter widens, so thin lines do not flicker.

use std::ops::Range;

/// More would only be needed below a tenth of the size.
pub const MOST: usize = 40;

#[derive(PartialEq)]
pub struct Taps {
    /// Weights for each output pixel.
    pub count: usize,
    /// The first recording pixel for each output pixel.
    pub first: Vec<u32>,
    /// `count` weights for each output pixel. All zero outside the recording.
    pub weights: Vec<f32>,
}

fn catmull_rom(x: f64) -> f64 {
    let x = x.abs();
    if x < 1.0 {
        (1.5 * x - 2.5) * x * x + 1.0
    } else if x < 2.0 {
        ((-0.5 * x + 2.5) * x - 4.0) * x + 2.0
    } else {
        0.0
    }
}

impl Taps {
    /// The left edge of output pixel `n` lands on recording position
    /// `start + n * step`. Only pixels inside `part` are used.
    pub fn new(out: u32, start: f64, step: f64, part: Range<u32>) -> Self {
        let wide = step.max(1.0).min(MOST as f64 / 4.0 - 0.5);
        let reach = 2.0 * wide;
        let length = (part.end - part.start) as usize;
        let count = ((2.0 * reach).ceil() as usize + 1).min(MOST).min(length);
        let mut first = Vec::with_capacity(out as usize);
        let mut weights = Vec::with_capacity(out as usize * count);
        for n in 0..out {
            let middle = start + (f64::from(n) + 0.5) * step;
            let from = ((middle - reach).floor().max(f64::from(part.start)) as u32).min(part.end - count as u32);
            let at = weights.len();
            let mut sum = 0.0;
            for i in 0..count {
                let w = catmull_rom((f64::from(from + i as u32) + 0.5 - middle) / wide);
                sum += w;
                weights.push(w as f32);
            }
            // Right at the edge, a part of the filter has no pixels.
            let scale = if sum.abs() > 1e-3 { (1.0 / sum) as f32 } else { 0.0 };
            weights[at..].iter_mut().for_each(|w| *w *= scale);
            first.push(from);
        }
        Self { count, first, weights }
    }

    /// Reads a picture of this size from the other side.
    pub fn flip(&mut self, whole: u32) {
        self.first.iter_mut().for_each(|f| *f = whole - *f - self.count as u32);
        self.weights.chunks_exact_mut(self.count).for_each(<[f32]>::reverse);
    }

    /// The recording pixels that are used at all.
    pub fn used(&self) -> Range<u32> {
        let first = self.first.iter().min().copied().unwrap_or(0);
        first..self.first.iter().max().copied().unwrap_or(0) + self.count as u32
    }

    pub fn of(&self, n: usize) -> (usize, &[f32]) {
        (self.first[n] as usize, &self.weights[n * self.count..][..self.count])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_size_copies_pixels_exactly() {
        let t = Taps::new(8, 0.0, 1.0, 0..8);
        for n in 0..8 {
            let (first, w) = t.of(n);
            for (i, w) in w.iter().enumerate() {
                assert_eq!(*w, f32::from(u8::from(first + i == n)), "{n}");
            }
        }
    }

    #[test]
    fn weights_add_up_to_one_inside_and_to_nothing_outside() {
        for step in [0.31, 0.5, 1.0, 1.4, 3.0, 30.0] {
            let t = Taps::new(400, -20.0, step, 5..300);
            for n in 0..400 {
                let middle = -20.0 + (n as f64 + 0.5) * step;
                let (first, w) = t.of(n);
                assert!(first >= 5 && first + w.len() <= 300);
                let sum: f32 = w.iter().sum();
                if (5.0..300.0).contains(&middle) {
                    assert!((sum - 1.0).abs() < 1e-3, "{step} {n} {sum}");
                } else if !(5.0 - 2.0 * step.max(1.0)..300.0 + 2.0 * step.max(1.0)).contains(&middle) {
                    assert_eq!(sum, 0.0, "{step} {n}");
                }
            }
        }
    }

    #[test]
    fn tiny_recordings_work() {
        assert_eq!(Taps::new(3, 0.0, 0.3, 0..1).count, 1);
    }
}
