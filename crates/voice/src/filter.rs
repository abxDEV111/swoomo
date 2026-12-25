//! Filters that change how a voice sounds, after the well-known formulas of
//! Robert Bristow-Johnson.

use crate::RATE;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Nothing below this frequency.
    Above(f64),
    /// Louder or quieter around it: frequency, width (Q) and dB.
    Around(f64, f64, f64),
    /// All below it, or all above it: frequency and dB.
    Low(f64, f64),
    High(f64, f64),
}

/// It has a memory, so each sound needs its own.
#[derive(Debug, Clone, Copy)]
pub struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Filter {
    pub const fn new(b: [f64; 3], a: [f64; 2]) -> Self {
        Self { b, a, z: [0.0; 2] }
    }

    pub fn of(shape: Shape) -> Self {
        let (hz, q, db) = match shape {
            Shape::Above(hz) => (hz, std::f64::consts::FRAC_1_SQRT_2, 0.0),
            Shape::Around(hz, q, db) => (hz, q, db),
            Shape::Low(hz, db) | Shape::High(hz, db) => (hz, std::f64::consts::FRAC_1_SQRT_2, db),
        };
        let w = std::f64::consts::TAU * hz / f64::from(RATE);
        let (sin, cos) = w.sin_cos();
        let (alpha, k) = (sin / (2.0 * q), 10f64.powf(db / 40.0));
        let r = 2.0 * k.sqrt() * alpha;
        let (b, a) = match shape {
            Shape::Above(_) => ([(1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0], [1.0 + alpha, -2.0 * cos, 1.0 - alpha]),
            Shape::Around(..) => ([1.0 + alpha * k, -2.0 * cos, 1.0 - alpha * k], [1.0 + alpha / k, -2.0 * cos, 1.0 - alpha / k]),
            Shape::Low(..) => (
                [k * (k + 1.0 - (k - 1.0) * cos + r), 2.0 * k * (k - 1.0 - (k + 1.0) * cos), k * (k + 1.0 - (k - 1.0) * cos - r)],
                [k + 1.0 + (k - 1.0) * cos + r, -2.0 * (k - 1.0 + (k + 1.0) * cos), k + 1.0 + (k - 1.0) * cos - r],
            ),
            Shape::High(..) => (
                [k * (k + 1.0 + (k - 1.0) * cos + r), -2.0 * k * (k - 1.0 + (k + 1.0) * cos), k * (k + 1.0 + (k - 1.0) * cos - r)],
                [k + 1.0 - (k - 1.0) * cos + r, 2.0 * (k - 1.0 - (k + 1.0) * cos), k + 1.0 - (k - 1.0) * cos - r],
            ),
        };
        Self::new(b.map(|v| v / a[0]), [a[1] / a[0], a[2] / a[0]])
    }

    pub fn run(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z = [self.b[1] * x - self.a[0] * y + self.z[1], self.b[2] * x - self.a[1] * y];
        y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much louder a tone is after the filter, in dB.
    fn at(shape: Shape, hz: f64) -> f64 {
        let mut f = Filter::of(shape);
        let (mut most, w) = (0f64, std::f64::consts::TAU * hz / f64::from(RATE));
        for n in 0..96_000 {
            let y = f.run((f64::from(n) * w).sin());
            if n > 48_000 {
                most = most.max(y.abs());
            }
        }
        20.0 * most.log10()
    }

    #[test]
    fn a2_filters_change_only_what_they_should() {
        let near = |a: f64, b: f64| assert!((a - b).abs() < 0.2, "{a:.2} instead of {b}");
        near(at(Shape::Above(80.0), 80.0), -3.0);
        assert!(at(Shape::Above(80.0), 20.0) < -23.0);
        near(at(Shape::Above(80.0), 1000.0), 0.0);
        near(at(Shape::Around(3000.0, 1.0, 4.0), 3000.0), 4.0);
        near(at(Shape::Around(3000.0, 1.0, 4.0), 100.0), 0.0);
        near(at(Shape::Low(200.0, 3.0), 30.0), 3.0);
        near(at(Shape::Low(200.0, 3.0), 5000.0), 0.0);
        near(at(Shape::High(8000.0, -6.0), 20_000.0), -6.0);
        near(at(Shape::High(8000.0, -6.0), 300.0), 0.0);
    }
}
