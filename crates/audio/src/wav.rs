//! Plain WAV files. A crash leaves a readable file, because the reader trusts
//! the file's length and not the length written in its header.

use anyhow::{Context, ensure};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

const HEADER: u64 = 44;

fn header(channels: u8, rate: u32, bytes: u64) -> [u8; HEADER as usize] {
    let mut h = [0; HEADER as usize];
    let frame = u16::from(channels) * 2;
    let mut put = |at: usize, b: &[u8]| h[at..at + b.len()].copy_from_slice(b);
    put(0, b"RIFF");
    put(4, &u32::try_from(bytes + HEADER - 8).unwrap_or(u32::MAX).to_le_bytes());
    put(8, b"WAVEfmt ");
    put(16, &16u32.to_le_bytes());
    put(20, &1u16.to_le_bytes());
    put(22, &u16::from(channels).to_le_bytes());
    put(24, &rate.to_le_bytes());
    put(28, &(rate * u32::from(frame)).to_le_bytes());
    put(32, &frame.to_le_bytes());
    put(34, &16u16.to_le_bytes());
    put(36, b"data");
    put(40, &u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes());
    h
}

pub struct WavWriter {
    file: File,
    channels: u8,
    rate: u32,
    bytes: u64,
    buf: Vec<u8>,
}

impl WavWriter {
    pub fn create(path: &Path, channels: u8, rate: u32) -> anyhow::Result<Self> {
        let mut file = File::create_new(path).with_context(|| format!("cannot create {}", path.display()))?;
        file.write_all(&header(channels, rate, 0))?;
        Ok(Self { file, channels, rate, bytes: 0, buf: vec![] })
    }

    /// A second handle, so another thread can flush to disk without blocking.
    pub fn sync_handle(&self) -> anyhow::Result<File> {
        Ok(self.file.try_clone()?)
    }

    pub fn write(&mut self, samples: &[i16]) -> anyhow::Result<()> {
        self.buf.clear();
        self.buf.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        self.file.write_all(&self.buf)?;
        self.bytes += self.buf.len() as u64;
        Ok(())
    }

    /// Drops everything after this many samples per channel.
    pub fn truncate(&mut self, samples: u64) -> anyhow::Result<()> {
        let bytes = samples * u64::from(self.channels) * 2;
        if bytes < self.bytes {
            self.file.set_len(HEADER + bytes)?;
            self.file.seek(SeekFrom::Start(HEADER + bytes))?;
            self.bytes = bytes;
        }
        Ok(())
    }

    /// Stores the length in the header, for other programs. The caller decides
    /// when to wait for the disk.
    pub fn finish(mut self) -> anyhow::Result<File> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header(self.channels, self.rate, self.bytes))?;
        Ok(self.file)
    }
}

/// Corrects the length in a file that a crash left behind.
pub fn repair_wav(path: &Path) -> anyhow::Result<()> {
    let r = WavReader::open(path)?;
    let bytes = r.samples * u64::from(r.channels) * 2;
    let mut f = File::options().write(true).open(path)?;
    f.set_len(HEADER + bytes)?;
    f.write_all(&header(r.channels, r.rate, bytes))?;
    f.sync_all()?;
    Ok(())
}

pub struct WavReader {
    file: BufReader<File>,
    pub channels: u8,
    pub rate: u32,
    /// Per channel.
    pub samples: u64,
    buf: Vec<u8>,
}

impl WavReader {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let f = File::open(path).with_context(|| format!("cannot open {}", path.display()))?;
        let len = f.metadata()?.len();
        let mut file = BufReader::with_capacity(1 << 16, f);
        let mut h = [0; HEADER as usize];
        file.read_exact(&mut h).context("the sound file is empty")?;
        let (channels, rate) = (h[22], u32::from_le_bytes([h[24], h[25], h[26], h[27]]));
        ensure!(
            h[..4] == *b"RIFF" && h[8..22] == *b"WAVEfmt \x10\0\0\0\x01\0" && h[34] == 16 && h[36..40] == *b"data",
            "this is not a Swoomo sound file"
        );
        ensure!(matches!(channels, 1 | 2) && (8_000..=192_000).contains(&rate), "unsupported sound file");
        Ok(Self { file, channels, rate, samples: (len - HEADER) / (u64::from(channels) * 2), buf: vec![] })
    }

    /// In nanoseconds.
    pub fn length(&self) -> i64 {
        (i128::from(self.samples) * 1_000_000_000 / i128::from(self.rate.max(1))) as i64
    }

    /// Goes to a sample, counted per channel. Past the end, nothing is read.
    pub fn seek(&mut self, sample: u64) -> anyhow::Result<()> {
        self.file.seek(SeekFrom::Start(HEADER + sample * u64::from(self.channels) * 2))?;
        Ok(())
    }

    /// Fills `out` with interleaved samples. Returns how many were read.
    pub fn read(&mut self, out: &mut [i16]) -> anyhow::Result<usize> {
        self.buf.resize(out.len() * 2, 0);
        let mut n = 0;
        while n < self.buf.len() {
            match self.file.read(&mut self.buf[n..]) {
                Ok(0) => break,
                Ok(more) => n += more,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.into()),
            }
        }
        for (o, b) in out.iter_mut().zip(self.buf[..n].as_chunks::<2>().0) {
            *o = i16::from_le_bytes(*b);
        }
        Ok(n / 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        let samples: Vec<i16> = (0..2000).map(|v| v * 7).collect();
        let mut w = WavWriter::create(&path, 2, 48_000).unwrap();
        w.write(&samples).unwrap();
        drop(w); // never finished
        // Cut in the middle of a sample.
        File::options().write(true).open(&path).unwrap().set_len(HEADER + 4 * 900 + 3).unwrap();
        let check = |bytes: u32| {
            let mut r = WavReader::open(&path).unwrap();
            assert_eq!((r.channels, r.rate, r.samples), (2, 48_000, 900));
            let mut out = vec![0; 1800];
            assert_eq!(r.read(&mut out).unwrap(), 1800);
            assert_eq!(out, samples[..1800]);
            r.seek(890).unwrap();
            assert_eq!(r.read(&mut out[..20]).unwrap(), 20);
            assert_eq!(out[..20], samples[1780..1800]);
            assert_eq!(std::fs::read(&path).unwrap()[40..44], bytes.to_le_bytes());
        };
        check(0);
        repair_wav(&path).unwrap();
        check(3600);
    }

    #[test]
    fn refuses_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.wav");
        for bad in [&b""[..], b"RIFF", &[0; 100]] {
            std::fs::write(&path, bad).unwrap();
            assert!(WavReader::open(&path).is_err());
        }
    }
}
