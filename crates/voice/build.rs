//! Compiles RNNoise 0.2 in `rnnoise/`. Its files are unchanged, from
//! https://github.com/xiph/rnnoise/releases/download/v0.2/rnnoise-0.2.tar.gz
//! (SHA-256 90fce4b00b9ff24c08dbfe31b82ffd43bae383d85c5535676d28b0a2b11c0d37),
//! without the ones that it only needs for training.

use cc::Build;

/// It chooses the fastest of these itself, when it runs.
const X86: [(&str, &str, &[&str]); 2] = [
    ("nnet_sse4_1.c", "rnnoise-sse41", &["-msse4.1"]),
    ("nnet_avx2.c", "rnnoise-avx2", &["-mavx", "-mfma", "-mavx2"]),
];

fn main() {
    println!("cargo:rerun-if-changed=rnnoise");
    let x86 = std::env::var("CARGO_CFG_TARGET_ARCH").is_ok_and(|a| a == "x86_64");
    let new = || {
        let mut b = Build::new();
        // Also in our own test builds: unoptimised, it would take minutes.
        b.include("rnnoise/include").include("rnnoise/src").define("RNNOISE_BUILD", None).opt_level(3).warnings(false);
        if x86 {
            b.define("RNN_ENABLE_X86_RTCD", None).define("CPU_INFO_BY_ASM", None);
        }
        b
    };
    let mut all = new();
    for f in ["celt_lpc", "denoise", "kiss_fft", "nnet", "nnet_default", "parse_lpcnet_weights", "pitch", "rnn", "rnnoise_data", "rnnoise_tables"] {
        all.file(format!("rnnoise/src/{f}.c"));
    }
    if x86 {
        all.files(["rnnoise/src/x86/x86cpu.c", "rnnoise/src/x86/x86_dnn_map.c"]);
    }
    all.compile("rnnoise");
    for (file, name, flags) in X86.iter().filter(|_| x86) {
        let mut b = new();
        for f in *flags {
            b.flag(f);
        }
        b.file(format!("rnnoise/src/x86/{file}")).compile(name);
    }
}
