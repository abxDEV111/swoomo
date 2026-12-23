/// Turns a camera's own times into `CLOCK_MONOTONIC`. Nearly all cameras use
/// that clock already. For others the difference is measured: the picture that
/// came through fastest shows it best.
#[derive(Default)]
pub struct Stamps {
    difference: Option<i64>,
    last: i64,
    /// It uses our clock, and has shown that it does.
    ours: bool,
}

/// A picture never needs longer from the camera to us.
const LONGEST: i64 = 1_000_000_000;

impl Stamps {
    pub fn time(&mut self, stamp: i64, ours: bool, now: i64) -> i64 {
        let age = now - stamp;
        self.ours = ours && (self.ours || (0..LONGEST).contains(&age));
        // After that, an old picture has only waited for a busy computer.
        let t = if self.ours && age >= 0 {
            stamp
        } else if stamp == 0 {
            now
        } else {
            // A clock that was set to another time starts over.
            let d = self.difference.filter(|d| (age - d).abs() < LONGEST).map_or(age, |d| d.min(age));
            self.difference = Some(d);
            stamp + d
        };
        self.last = t.max(self.last + 1).min(now.max(self.last + 1));
        self.last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: i64 = 1_000_000;

    #[test]
    fn r5_our_clock_is_used_as_it_is() {
        let mut s = Stamps::default();
        for n in 1..100 {
            assert_eq!(s.time(n * 33 * MS, true, n * 33 * MS + 40 * MS), n * 33 * MS);
        }
        // The computer was busy for 3 s, and four pictures waited.
        for n in 100..104 {
            assert_eq!(s.time(n * 33 * MS, true, 6300 * MS), n * 33 * MS);
        }
    }

    #[test]
    fn r5_another_clock_is_measured() {
        let mut s = Stamps::default();
        // 50 years ahead, and pictures take 30 to 50 ms to arrive.
        let far = 1_600_000_000_000 * MS;
        for n in 1..100 {
            let taken = 10_000 * MS + n * 33 * MS;
            let t = s.time(taken + far, false, taken + 30 * MS + n * 7 % 20 * MS);
            if n > 20 {
                assert_eq!(t, taken + 30 * MS);
            }
        }
        // The user corrects the time of day by an hour.
        let taken = 20_000 * MS;
        assert_eq!(s.time(taken + far + 3_600_000 * MS, false, taken + 35 * MS), taken + 35 * MS);
    }

    #[test]
    fn r5_times_always_go_up_and_never_ahead() {
        let mut s = Stamps::default();
        let t: Vec<i64> = [(0, 50), (0, 60), (55, 70), (300, 80)].map(|(a, b)| s.time(a * MS, true, b * MS)).into();
        assert!(t.windows(2).all(|t| t[0] < t[1]) && t[3] <= 80 * MS, "{t:?}");
    }
}
