//! A single colour conversion on the capture worker. Native textures receive
//! opaque RGBA, WebRTC receives I420. No intermediate files are involved.
use crate::eg;
use fast_image_resize as fir;
use scrcap::{PixFmt, VideoFrame};
use std::ops::Range;
use vp8_encoder::{Encoder, EncoderConfig, Picture};
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImage, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix,
};

mod patch;
pub(super) use patch::{Damage, Patch};

pub(super) const FPS: u32 = 15;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(super) enum Resolution {
    #[default]
    Standard,
    Full,
    Quad,
}

impl Resolution {
    pub fn height(self) -> u32 {
        match self {
            Self::Standard => 720,
            Self::Full => 1080,
            Self::Quad => 1440,
        }
    }
    fn fit(self, w: u32, h: u32) -> (u32, u32) {
        fit(w, h, self.height() * 16 / 9, self.height())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Quality {
    pub size: Resolution,
    pub fps: u32,
    /// User-selected encoder target in kb/s. None follows the actual window size.
    pub kbps: Option<u32>,
}

impl Default for Quality {
    fn default() -> Self {
        Self {
            size: Resolution::Standard,
            fps: FPS,
            kbps: None,
        }
    }
}
impl Quality {
    pub fn period(self) -> std::time::Duration {
        std::time::Duration::from_nanos(1_000_000_000 / self.fps as u64)
    }
    pub fn target(self, width: u32, height: u32) -> u32 {
        if let Some(kbps) = self.kbps {
            return kbps.clamp(300, 10_000) * 1000;
        }
        let factor = match self.fps {
            60 => 4,
            30 => 3,
            _ => 2,
        };
        (width * height * factor).clamp(
            270_000,
            if self.fps == FPS && self.size != Resolution::Quad {
                3_200_000
            } else {
                10_000_000
            },
        )
    }
}

pub(super) const MAX_BYTES: usize = 4 * 1024 * 1024;
const CONVERSION: &str = "Haven couldn’t process this video format.";
pub(super) type Result<T> = std::result::Result<T, &'static str>;

/// Constrain either orientation without stretching narrow or ultra-wide windows.
fn fit(width: u32, height: u32, long: u32, short: u32) -> (u32, u32) {
    let ratio = (long as f64 / width.max(height) as f64)
        .min(short as f64 / width.min(height) as f64)
        .min(1.);
    let even = |v: u32| ((v as f64 * ratio).round() as u32 & !1).max(2);
    (even(width), even(height))
}

fn valid_input(frame: &VideoFrame) -> bool {
    let (w, h) = frame.size;
    (2..=16384).contains(&w)
        && (2..=16384).contains(&h)
        && w * h <= 48 * 1024 * 1024
        && frame.vframe.len() == w as usize * h as usize * 4
}

/// Smallest number of source rows that covers an exact number of I420
/// chroma rows. Coprime heights fall back to processing a whole picture.
fn band_height(input: u32, output: u32) -> u32 {
    let (mut a, mut b) = (input, output / 2);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    input / a
}

#[derive(Default)]
pub(super) struct Frame {
    pub size: (u32, u32),
    pixels: Vec<u8>,
    rgba: Vec<u8>,
    resizer: fir::Resizer,
}
impl Frame {
    /// Private review never needs a full-size video frame or a round trip
    /// through I420. Reuse the scaler and write directly into the UI image.
    pub fn thumbnail(&mut self, frame: &VideoFrame) -> Result<eg::ColorImage> {
        if !valid_input(frame) {
            return Err("This window can’t be shared at its current size.");
        }
        let swap = match frame.pix_fmt {
            PixFmt::Bgra | PixFmt::Bgr0 => true,
            PixFmt::Rgba | PixFmt::Rgb0 => false,
            _ => return Err(CONVERSION),
        };
        let (w, h) = frame.size;
        let (width, height) = fit(w, h, 768, 432);
        let mut image =
            eg::ColorImage::filled([width as usize, height as usize], eg::Color32::BLACK);
        let typ = fir::PixelType::U8x4;
        let input = fir::images::ImageRef::new(w, h, &frame.vframe, typ).map_err(|_| CONVERSION)?;
        let mut scaled = fir::images::Image::from_slice_u8(width, height, image.as_raw_mut(), typ)
            .map_err(|_| CONVERSION)?;
        let options = fir::ResizeOptions::new()
            .resize_alg(fir::ResizeAlg::Interpolation(fir::FilterType::Bilinear))
            .use_alpha(false);
        self.resizer
            .resize(&input, &mut scaled, &options)
            .map_err(|_| CONVERSION)?;
        for pixel in image.as_raw_mut().as_chunks_mut::<4>().0 {
            if swap {
                pixel.swap(0, 2);
            }
            pixel[3] = 255;
        }
        Ok(image)
    }

    /// Compare all the pixels against the previous input. Split the
    /// source where the same boundary is an even row of the I420 image.
    /// Each band can then be scaled at exactly the full picture's ratio.
    pub fn changed_rows(&self, old: &VideoFrame, next: &VideoFrame) -> Option<Range<u32>> {
        let h = next.size.1;
        if old.size != next.size
            || old.pix_fmt != next.pix_fmt
            || old.vframe.len() != next.vframe.len()
            || !valid_input(next)
            || self.size.1 == 0
        {
            return Some(0..h);
        }
        let rows = band_height(h, self.size.1);
        let bytes = rows as usize * next.size.0 as usize * 4;
        let mut changes = old
            .vframe
            .chunks_exact(bytes)
            .zip(next.vframe.chunks_exact(bytes))
            .enumerate()
            .filter(|(_, (a, b))| a != b);
        let first = changes.next()?.0 as u32;
        let last = changes.next_back().map_or(first, |(i, _)| i as u32);
        Some(first * rows..(last + 1) * rows)
    }

    #[cfg(test)]
    pub fn update(&mut self, frame: &VideoFrame, detail: bool) -> Result<()> {
        self.update_rows(
            frame,
            if detail {
                Resolution::Full
            } else {
                Resolution::Standard
            },
            0..frame.size.1,
        )
    }

    pub fn update_rows(
        &mut self,
        frame: &VideoFrame,
        resolution: Resolution,
        rows: Range<u32>,
    ) -> Result<()> {
        let (w, h) = frame.size;
        if !valid_input(frame) {
            return Err("This window can’t be shared at its current size.");
        }
        let (width, height) = resolution.fit(w, h);
        // A bilinear downsample never needs a neighbouring band when
        // both edges line up. Keep each chroma pair together.
        let band = band_height(h, height);
        let rows = if self.size == (width, height)
            && !rows.is_empty()
            && rows.end <= h
            && rows.start.is_multiple_of(band)
            && rows.end.is_multiple_of(band)
        {
            rows
        } else {
            0..h
        };
        // Resize and convert a few rows at a time so the RGBA staging
        // area and the resizer scratch buffer stay small on large screens.
        const TARGET_ROWS: u32 = 360;
        let step = if (width, height) == frame.size {
            h
        } else {
            band * (TARGET_ROWS / (band * height / h)).max(1)
        };
        self.pixels
            .resize(width as usize * height as usize * 3 / 2, 0);
        for top in (rows.start..rows.end).step_by(step as usize) {
            self.convert_rows(frame, width, height, top..(top + step).min(rows.end))?;
        }
        self.size = (width, height);
        Ok(())
    }

    fn convert_rows(
        &mut self,
        frame: &VideoFrame,
        width: u32,
        height: u32,
        rows: Range<u32>,
    ) -> Result<()> {
        let (w, h) = frame.size;
        let n = width as usize * height as usize;
        let convert = match frame.pix_fmt {
            PixFmt::Bgra | PixFmt::Bgr0 => yuv::bgra_to_yuv420,
            PixFmt::Rgba | PixFmt::Rgb0 => yuv::rgba_to_yuv420,
            _ => return Err(CONVERSION),
        };
        let first = rows.start * height / h;
        let lines = (rows.end - rows.start) * height / h;
        let stride = w as usize * 4;
        let raw = &frame.vframe[rows.start as usize * stride..rows.end as usize * stride];
        let count = width as usize * lines as usize;
        let src = if (width, height) == frame.size {
            raw
        } else {
            if self.rgba.len() < count * 4 {
                self.rgba.resize(count * 4, 0);
            }
            let typ = fir::PixelType::U8x4;
            let input = fir::images::ImageRef::new(w, rows.end - rows.start, raw, typ)
                .map_err(|_| CONVERSION)?;
            let mut scaled = fir::images::Image::from_slice_u8(width, lines, &mut self.rgba, typ)
                .map_err(|_| CONVERSION)?;
            // A fixed kernel also bounds CPU use with large HiDPI displays.
            let options = fir::ResizeOptions::new()
                .resize_alg(fir::ResizeAlg::Interpolation(fir::FilterType::Bilinear))
                .use_alpha(false);
            self.resizer
                .resize(&input, &mut scaled, &options)
                .map_err(|_| CONVERSION)?;
            &self.rgba[..count * 4]
        };
        let (y, uv) = self.pixels.split_at_mut(n);
        let (u, v) = uv.split_at_mut(n / 4);
        let offset = first as usize * width as usize;
        let chroma = offset / 4..(offset + count) / 4;
        let mut planes = YuvPlanarImageMut {
            y_plane: BufferStoreMut::Borrowed(&mut y[offset..offset + count]),
            y_stride: width,
            u_plane: BufferStoreMut::Borrowed(&mut u[chroma.clone()]),
            u_stride: width / 2,
            v_plane: BufferStoreMut::Borrowed(&mut v[chroma]),
            v_stride: width / 2,
            width,
            height: lines,
        };
        convert(
            &mut planes,
            src,
            width * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt601,
            YuvConversionMode::Balanced,
        )
        .map_err(|_| CONVERSION)?;
        Ok(())
    }

    pub fn picture(&self) -> Result<Picture<'_>> {
        Picture::from_i420(&self.pixels, self.size.0, self.size.1).ok_or(CONVERSION)
    }

    pub fn encoder(&self, quality: Quality) -> Result<Encoder> {
        let (width, height) = self.size;
        let bitrate = quality.target(width, height);
        let mut config = EncoderConfig::new(width, height, quality.fps, bitrate);
        config.keyframe_interval = Some(quality.fps * 5);
        Encoder::new(config).map_err(|_| "Video encoding isn’t available for this source.")
    }
}

pub(super) fn display(p: Picture<'_>) -> Result<eg::ColorImage> {
    let (width, height) = (p.width, p.height);
    let planes = YuvPlanarImage {
        y_plane: p.y,
        y_stride: p.y_stride as u32,
        u_plane: p.u,
        u_stride: p.uv_stride as u32,
        v_plane: p.v,
        v_stride: p.uv_stride as u32,
        width,
        height,
    };
    let mut image = eg::ColorImage::filled([width as usize, height as usize], eg::Color32::BLACK);
    yuv::yuv420_to_rgba(
        &planes,
        image.as_raw_mut(),
        width * 4,
        YuvRange::Limited,
        YuvStandardMatrix::Bt601,
    )
    .map_err(|_| CONVERSION)?;
    Ok(image)
}

/// A VP8 keyframe can change the decoder's allocation. Reject improbable
/// dimensions before decoding. Inter frames cannot set dimensions.
pub(super) fn keyframe(data: &[u8]) -> Result<bool> {
    if data.len() < 3 || data.len() > MAX_BYTES {
        return Err(CONVERSION);
    }
    if data[0] & 1 != 0 {
        return Ok(false);
    }
    if data.len() < 10 || data[3..6] != [0x9d, 0x01, 0x2a] {
        return Err(CONVERSION);
    }
    let w = u16::from_le_bytes([data[6], data[7]]) as usize & 0x3fff;
    let h = u16::from_le_bytes([data[8], data[9]]) as usize & 0x3fff;
    if w == 0 || h == 0 || w > 8192 || h > 8192 || w * h > 4096 * 2160 {
        return Err("This share exceeds the viewer’s 4K limit.");
    }
    Ok(true)
}

#[cfg(test)]
pub(super) fn fixture(width: u32, height: u32) -> VideoFrame {
    let mut vframe = vec![0u8; (width * height * 4) as usize];
    for (idx, px) in vframe.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        px.copy_from_slice(if idx % width as usize >= width as usize / 2 {
            &[248, 90, 31, 255]
        } else {
            &[42, 50, 255, 255]
        });
    }
    VideoFrame {
        size: (width, height),
        vframe,
        pix_fmt: PixFmt::Bgra,
        ts: 0,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_caps_are_orientation_independent_and_rate_is_bounded() {
        assert_eq!(Resolution::Quad.fit(3840, 2160), (2560, 1440));
        assert_eq!(Resolution::Full.fit(1440, 2560), (1080, 1920));
        assert_eq!(Resolution::Quad.fit(401, 301), (400, 300));
        assert_eq!(Quality::default().target(1280, 720), 1_843_200);
        for fps in [15, 30, 60] {
            let q = Quality {
                fps,
                size: Resolution::Quad,
                kbps: None,
            };
            assert_eq!(q.period().as_nanos(), 1_000_000_000 / fps as u128);
            assert!(q.target(2560, 1440) <= 10_000_000);
            assert_eq!(
                Quality {
                    kbps: Some(5000),
                    ..q
                }
                .target(1920, 1080),
                5_000_000
            );
            let mut frame = Frame::default();
            frame.update_rows(&fixture(128, 96), q.size, 0..96).unwrap();
            let out = frame
                .encoder(q)
                .unwrap()
                .encode(&frame.picture().unwrap(), true)
                .unwrap()
                .unwrap();
            assert!(keyframe(&out.data).unwrap());
        }
    }
    #[test]
    fn partial_rows_match_full_resizes_and_colour_conversion() {
        for (w, h, detail) in [
            (160, 90, false),
            (321, 183, false),
            (1920, 1080, false),
            (2560, 1440, true),
            (1024, 768, false),
            (1080, 1920, false),
            (1280, 719, false),
            (115, 1440, false),
        ] {
            let mut original = fixture(w, h);
            if h % 2 == 1 || detail {
                original.pix_fmt = PixFmt::Rgba;
            }
            let mut seed = 35_u32;
            for v in &mut original.vframe {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (seed >> 24) as u8;
            }
            let mut partial = Frame::default();
            let mut whole = Frame::default();
            partial.update(&original, detail).unwrap();
            assert_eq!(partial.changed_rows(&original, &original), None);
            for (start, end) in [(0, 0), (h / 2, h / 2 + 7), (h - 1, h - 1), (0, h - 1)] {
                let mut next = original.clone();
                let stride = w as usize * 4;
                next.vframe[start as usize * stride] ^= 255;
                next.vframe[(end as usize + 1) * stride - 2] ^= 255;
                let rows = partial.changed_rows(&original, &next).unwrap();
                assert!(rows.start <= start && rows.end > end);
                if w == 1920 && start == end {
                    assert_eq!(rows.len(), 3);
                }
                partial
                    .update_rows(
                        &next,
                        if detail {
                            Resolution::Full
                        } else {
                            Resolution::Standard
                        },
                        rows,
                    )
                    .unwrap();
                // Compare with a single, full-height resize. This also
                // checks the boundaries between neighbouring strips.
                let (width, height) = partial.size;
                whole.pixels.resize(partial.pixels.len(), 0);
                whole.convert_rows(&next, width, height, 0..h).unwrap();
                assert!(partial.pixels == whole.pixels, "{w}×{h}, {start}..={end}");
                if w == 2560 {
                    assert!(partial.rgba.len() <= whole.rgba.len() / 3);
                    assert!(
                        partial.resizer.size_of_internal_buffers()
                            < whole.resizer.size_of_internal_buffers()
                    );
                }
                original = next;
            }
        }
    }

    #[test]
    fn codec_preserves_colours_dimensions_and_requested_keyframes() {
        let mut frame = Frame::default();
        let input = fixture(322, 184);
        frame.update(&input, false).unwrap();
        let mut enc = frame.encoder(Quality::default()).unwrap();
        let mut dec = vp8_decoder::Decoder::new();
        for request in [false, false, true] {
            let packet = enc
                .encode(&frame.picture().unwrap(), request)
                .unwrap()
                .unwrap();
            assert_eq!(keyframe(&packet.data), Ok(packet.keyframe));
            if request {
                assert!(packet.keyframe)
            }
            let picture = dec.decode(&packet.data).unwrap().unwrap();
            let image = display(picture).unwrap();
            assert_eq!(image.size, [322, 184]);
            assert!(image[(22, 22)].r() > 220 && image[(22, 22)].b() < 77);
            assert!(image[(295, 22)].b() > 220 && image[(295, 22)].r() < 77);
        }
    }
    #[test]
    fn orientation_and_limits() {
        assert_eq!(fit(1920, 1080, 1280, 720), (1280, 720));
        assert_eq!(fit(1080, 1920, 1280, 720), (720, 1280));
        assert_eq!(fit(767, 767, 1280, 720), (720, 720));
        assert_eq!(fit(63, 25, 1280, 720), (62, 24));
        let mut frame = Frame::default();
        let mut source = fixture(101, 75);
        frame.update(&source, false).unwrap();
        assert_eq!(frame.size, (100, 74));
        source.vframe.pop();
        assert!(frame.update(&source, false).is_err());
        assert!(keyframe(&[0; 3]).is_err());
        assert!(keyframe(&[0, 0, 0, 0x9d, 1, 0x2a, 0xff, 0xff, 0xff, 0xff]).is_err());
        assert!(keyframe(&vec![3; MAX_BYTES + 1]).is_err());
    }
}
