//! Takes the noise out, with RNNoise 0.2: a small network that has learned what
//! a voice sounds like. The files are in `rnnoise/`.

use crate::STEP;
use std::ffi::c_void;
use std::ops::Range;
use std::ptr::NonNull;

/// A sound comes out so many steps after it went in.
const LATE: u64 = 2;
/// The network remembers what it has heard. When it begins in the middle of a
/// sound, it listens to this many steps before.
const WARM: u64 = 200;
/// This much of the original stays: −36 dB. Without it, the network now and then
/// swallows a quiet sound of a clear voice. Measured with six voices: a clean one
/// keeps more of itself (ESTOI 0.974 instead of 0.952), and nothing gets worse.
const STAYS: f32 = 0.0158;

unsafe extern "C" {
    fn rnnoise_create(model: *mut c_void) -> *mut c_void;
    fn rnnoise_destroy(state: *mut c_void);
    fn rnnoise_process_frame(state: *mut c_void, out: *mut f32, sound: *const f32) -> f32;
}

struct Denoiser(NonNull<c_void>);

impl Denoiser {
    fn new() -> Self {
        // SAFETY: without a model of our own, it uses the one it was built with.
        Self(NonNull::new(unsafe { rnnoise_create(std::ptr::null_mut()) }).expect("no memory"))
    }

    /// Returns how likely this is a voice, from 0.0 to 1.0.
    fn step(&mut self, sound: &[f32; STEP], out: &mut [f32; STEP]) -> f32 {
        // SAFETY: both have the 480 samples that it reads and writes.
        unsafe { rnnoise_process_frame(self.0.as_ptr(), out.as_mut_ptr(), sound.as_ptr()) }
    }
}

impl Drop for Denoiser {
    fn drop(&mut self) {
        // SAFETY: it came from `rnnoise_create`, and nobody uses it any more.
        unsafe { rnnoise_destroy(self.0.as_ptr()) }
    }
}

/// A sound without its noise.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cleaned {
    pub samples: Vec<i16>,
    /// How likely each step is a voice, from 0 to 255.
    pub talk: Vec<u8>,
}

/// Cleans these steps of a sound. `read` fills in its samples from any one on,
/// and zeros after its end. Two ranges in a row fit together, so that several
/// threads can share a long sound.
pub fn clean(steps: Range<u64>, read: &mut dyn FnMut(u64, &mut [i16]) -> anyhow::Result<()>) -> anyhow::Result<Cleaned> {
    let mut network = Denoiser::new();
    let mut out = Cleaned::default();
    let (mut raw, mut clean) = ([0; STEP], [0.0; STEP]);
    // The last ones, because the network is late.
    let mut before = [[0.0; STEP]; LATE as usize];
    for step in steps.start.saturating_sub(WARM)..steps.end + LATE {
        read(step * STEP as u64, &mut raw)?;
        let sound = raw.map(f32::from);
        let talk = network.step(&sound, &mut clean);
        if step >= steps.start + LATE {
            out.talk.push((talk * 255.0) as u8);
            out.samples.extend(clean.iter().zip(&before[0]).map(|(c, o)| (c + (o - c) * STAYS).round() as i16));
        }
        before.rotate_left(1);
        before[LATE as usize - 1] = sound;
    }
    Ok(out)
}
