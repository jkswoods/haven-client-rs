//! A single colour conversion on the capture worker. Native textures receive
//! opaque RGBA, WebRTC receives I420. No intermediate files are involved.
use crate::eg;
use fast_image_resize as fir;
use scrcap::{PixFmt, VideoFrame};
use vp8_encoder::{Encoder, EncoderConfig, Picture};
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImage, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix,
};

pub(super) const FPS: u32 = 15;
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

#[derive(Default)]
pub(super) struct Frame {
    pub size: (u32, u32),
    pixels: Vec<u8>,
    rgba: Vec<u8>,
    resizer: fir::Resizer,
}
impl Frame {
    pub fn update(&mut self, frame: &VideoFrame, detail: bool) -> Result<()> {
        let (w, h) = frame.size;
        if w < 2
            || h < 2
            || w > 16384
            || h > 16384
            || (w as usize * h as usize) > 48 * 1024 * 1024
            || frame.vframe.len() != w as usize * h as usize * 4
        {
            return Err("This window can’t be shared at its current size.");
        }
        let (width, height) = if detail {
            fit(w, h, 1920, 1080)
        } else {
            fit(w, h, 1280, 720)
        };
        let n = width as usize * height as usize;
        let convert = match frame.pix_fmt {
            PixFmt::Bgra | PixFmt::Bgr0 => yuv::bgra_to_yuv420,
            PixFmt::Rgba | PixFmt::Rgb0 => yuv::rgba_to_yuv420,
            _ => return Err(CONVERSION),
        };
        let src = if (width, height) == frame.size {
            &frame.vframe[..]
        } else {
            self.rgba.resize(n * 4, 0);
            let typ = fir::PixelType::U8x4;
            let input =
                fir::images::ImageRef::new(w, h, &frame.vframe, typ).map_err(|_| CONVERSION)?;
            let mut scaled = fir::images::Image::from_slice_u8(width, height, &mut self.rgba, typ)
                .map_err(|_| CONVERSION)?;
            // A fixed kernel also bounds CPU use with large HiDPI displays.
            let options = fir::ResizeOptions::new()
                .resize_alg(fir::ResizeAlg::Interpolation(fir::FilterType::Bilinear))
                .use_alpha(false);
            self.resizer
                .resize(&input, &mut scaled, &options)
                .map_err(|_| CONVERSION)?;
            &self.rgba[..]
        };
        self.pixels.resize(n * 3 / 2, 0);
        let (y, uv) = self.pixels.split_at_mut(n);
        let (u, v) = uv.split_at_mut(n / 4);
        let mut planes = YuvPlanarImageMut {
            y_plane: BufferStoreMut::Borrowed(y),
            y_stride: width,
            u_plane: BufferStoreMut::Borrowed(u),
            u_stride: width / 2,
            v_plane: BufferStoreMut::Borrowed(v),
            v_stride: width / 2,
            width,
            height,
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
        self.size = (width, height);
        Ok(())
    }

    pub fn picture(&self) -> Result<Picture<'_>> {
        Picture::from_i420(&self.pixels, self.size.0, self.size.1).ok_or(CONVERSION)
    }

    pub fn encoder(&self) -> Result<Encoder> {
        let (width, height) = self.size;
        let bitrate = (width * height * 2).clamp(270_000, 3_200_000);
        let mut config = EncoderConfig::new(width, height, FPS, bitrate);
        config.keyframe_interval = Some(FPS * 5);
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
    fn codec_preserves_colours_dimensions_and_requested_keyframes() {
        let mut frame = Frame::default();
        let input = fixture(322, 184);
        frame.update(&input, false).unwrap();
        let mut enc = frame.encoder().unwrap();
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
