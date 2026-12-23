use crate::{Image, Picture};
use anyhow::ensure;
use turbojpeg::{Compressor, Decompressor, Image as Raw, PixelFormat, ScalingFactor, Subsamp};

/// One JPEG per frame. Frames are independent, so several of these can work
/// side by side, each on its own thread.
pub struct JpegEncoder(Compressor);

impl JpegEncoder {
    pub fn new(quality: i32) -> anyhow::Result<Self> {
        let mut inner = Compressor::new()?;
        inner.set_quality(quality)?;
        inner.set_subsamp(Subsamp::Sub2x2)?;
        Ok(Self(inner))
    }

    pub fn encode(&mut self, p: &Picture) -> anyhow::Result<Vec<u8>> {
        p.check()?;
        let raw = Raw {
            pixels: p.data,
            width: p.width as usize,
            pitch: p.stride,
            height: p.height as usize,
            format: PixelFormat::BGRX,
        };
        Ok(self.0.compress_to_owned(raw)?.to_vec())
    }
}

pub struct JpegDecoder(Decompressor);

impl JpegDecoder {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self(Decompressor::new()?))
    }

    pub fn decode(&mut self, data: &[u8], out: &mut Image) -> anyhow::Result<()> {
        let h = self.0.read_header(data)?;
        ensure!(h.width <= 16384 && h.height <= 16384, "picture is too large");
        out.resize(h.width as u32, h.height as u32);
        let raw =
            Raw { pixels: &mut out.data[..], width: h.width, pitch: h.width * 4, height: h.height, format: PixelFormat::BGRX };
        Ok(self.0.decompress(data, raw)?)
    }

    /// For the pictures of cameras. Those often have small faults that cannot
    /// be seen. The result is scaled down by up to 8, which is much faster, but
    /// keeps at least this many rows.
    pub fn decode_camera(&mut self, data: &[u8], rows: u32, out: &mut Image) -> anyhow::Result<()> {
        self.0.set_accept_warnings(true);
        self.0.set_scaling_factor(ScalingFactor::ONE)?;
        let h = self.0.read_header(data)?;
        ensure!((1..=8192).contains(&h.width) && (1..=8192).contains(&h.height), "bad picture size");
        let small = [ScalingFactor::ONE_EIGHTH, ScalingFactor::ONE_QUARTER, ScalingFactor::ONE_HALF];
        let by = small.into_iter().find(|f| f.scale(h.height) >= rows as usize).unwrap_or(ScalingFactor::ONE);
        self.0.set_scaling_factor(by)?;
        let (width, height) = (by.scale(h.width), by.scale(h.height));
        out.resize(width as u32, height as u32);
        let raw = Raw { pixels: &mut out.data[..], width, pitch: width * 4, height, format: PixelFormat::BGRX };
        Ok(self.0.decompress(data, raw)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r5_camera_pictures_come_out_small_and_without_their_tables() {
        let data = (0..640 * 360).flat_map(|i| [(i % 640 / 3) as u8, (i / 640 / 2) as u8, 90, 0]).collect();
        let image = Image { data, width: 640, height: 360 };
        let jpeg = JpegEncoder::new(90).unwrap().encode(&image.as_picture()).unwrap();
        // Many cameras leave out the tables that every JPEG shares.
        let (mut short, mut at) = (jpeg[..2].to_vec(), 2);
        while jpeg[at + 1] != 0xda {
            let end = at + 2 + usize::from(jpeg[at + 2]) * 256 + usize::from(jpeg[at + 3]);
            if jpeg[at + 1] != 0xc4 {
                short.extend(&jpeg[at..end]);
            }
            at = end;
        }
        short.extend(&jpeg[at..]);
        assert!(short.len() + 300 < jpeg.len());
        let mut d = JpegDecoder::new().unwrap();
        let mut out = Image::default();
        for (rows, size) in [(360, (640, 360)), (200, (640, 360)), (180, (320, 180)), (60, (160, 90)), (0, (80, 45)), (9999, (640, 360))] {
            d.decode_camera(&short, rows, &mut out).unwrap();
            assert_eq!((out.width, out.height), size);
            let middle = &out.data[(out.height / 2 * out.width + out.width / 2) as usize * 4..][..3];
            assert!(middle.iter().zip([106u8, 90, 90]).all(|(a, b)| a.abs_diff(b) < 6), "{middle:?}");
        }
        // Cut off in the middle, as by a bad cable: the upper half still shows.
        d.decode_camera(&jpeg[..jpeg.len() / 2], 360, &mut out).unwrap();
        assert!(d.decode_camera(&[7; 100], 360, &mut out).is_err());
    }
}
