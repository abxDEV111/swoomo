//! C9. The sounds of clicks. Nobody recorded them: they are made of a few waves
//! that die away, so they belong to this program, and always sound the same.

use std::f64::consts::TAU;
use std::sync::OnceLock;
use swoomo_audio::RATE;
use swoomo_project::ClickSound;

/// The highest one of a sound at full volume. A click stands out by itself.
const PEAK: f64 = 20_000.0;

/// One wave: from one pitch to another, and how quickly it dies away.
struct Wave {
    /// When it begins, in seconds.
    at: f64,
    loud: f64,
    /// The pitch at first and in the end, and how quickly it gets there.
    hz: (f64, f64),
    turns: f64,
    dies: f64,
    /// How long it takes to begin. Without it, it would sound hard.
    comes: f64,
}

impl Wave {
    fn add(&self, out: &mut [f64]) {
        let mut round = 0.0;
        for (i, v) in out.iter_mut().enumerate().skip((self.at * f64::from(RATE)) as usize) {
            let t = i as f64 / f64::from(RATE) - self.at;
            round += (self.hz.1 + (self.hz.0 - self.hz.1) * (-t / self.turns).exp()) / f64::from(RATE);
            *v += self.loud * (round * TAU).sin() * (-t / self.dies).exp() * (t / self.comes).min(1.0);
        }
    }
}

fn make(what: ClickSound) -> Vec<f32> {
    let w = |at: f64, loud: f64, hz: (f64, f64), turns: f64, dies: f64, comes: f64| Wave { at, loud, hz, turns, dies, comes };
    let (long, all) = match what {
        ClickSound::None => (0.0, vec![]),
        ClickSound::Soft => (0.16, vec![w(0.0, 1.0, (330.0, 165.0), 0.012, 0.024, 0.0015), w(0.0, 0.22, (900.0, 520.0), 0.006, 0.006, 0.0008)]),
        // Down, and quieter up again. Waves that do not fit together sound like
        // plastic and not like a tone.
        ClickSound::Mouse => {
            let tick = |at: f64, loud: f64, up: f64| [(1730.0, 1.0, 0.0034), (2890.0, 0.8, 0.0024), (4370.0, 0.55, 0.0016), (6110.0, 0.3, 0.001), (420.0, 0.45, 0.006)].map(|(hz, own, dies)| w(at, loud * own, (hz * up, hz * up), 1.0, dies, 0.0002));
            (0.12, tick(0.0, 1.0, 1.0).into_iter().chain(tick(0.072, 0.4, 1.17)).collect())
        }
        ClickSound::Drop => (0.26, vec![w(0.0, 1.0, (420.0, 1180.0), 0.028, 0.036, 0.002), w(0.0, 0.16, (840.0, 2360.0), 0.028, 0.016, 0.002)]),
    };
    let mut out = vec![0.0; (long * f64::from(RATE)) as usize];
    all.iter().for_each(|w| w.add(&mut out));
    // Whatever is left at the end goes out within its last fifth.
    let n = out.len() as f64;
    for (i, v) in out.iter_mut().enumerate() {
        *v *= ((n - i as f64) / (n / 5.0)).min(1.0);
    }
    let most = out.iter().fold(1e-9_f64, |a, v| a.max(v.abs()));
    out.iter().map(|v| (v / most * PEAK) as f32).collect()
}

/// The samples of one click, the same on both sides.
pub(crate) fn click_sound(what: ClickSound) -> &'static [f32] {
    static ALL: [OnceLock<Vec<f32>>; 4] = [const { OnceLock::new() }; 4];
    ALL[what as usize].get_or_init(|| make(what))
}

/// C9. To hear one when it is chosen: both sides, at this volume.
pub fn click_alone(what: ClickSound, volume: f32) -> Vec<i16> {
    click_sound(what).iter().flat_map(|v| [(v * volume).clamp(-32_000.0, 32_000.0) as i16; 2]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c9_every_click_begins_at_once_and_ends_in_silence() {
        for what in [ClickSound::Soft, ClickSound::Mouse, ClickSound::Drop] {
            let s = click_sound(what);
            let most = |v: &[f32]| v.iter().fold(0f32, |a, b| a.max(b.abs()));
            assert!((most(s) - PEAK as f32).abs() < 2.0, "{what:?}");
            // One hears it within 10 ms, or it would come late.
            assert!(most(&s[..480]) > 0.5 * PEAK as f32, "{what:?} {}", most(&s[..480]));
            assert!(s[0].abs() < 200.0 && most(&s[s.len() - 10..]) < 5.0, "{what:?} would crackle");
            assert!(s.len() < RATE as usize * 3 / 10);
        }
        assert!(click_sound(ClickSound::None).is_empty());
        assert!(click_alone(ClickSound::Soft, 2.0).iter().all(|v| v.unsigned_abs() <= 32_000));
    }
}
