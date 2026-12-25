//! Transform only explicitly selected, bounded still images. Coordinates stay in
//! the oriented source grid. All regions are half-open and use pixel edges.
use crate::{eg, files::Pending};
use fast_image_resize as fir;
use image::{DynamicImage, ImageDecoder, ImageEncoder, ImageFormat, ImageReader, RgbaImage};
use std::{io::Cursor, sync::Arc};

const UNSUPPORTED: &str = "Only still PNG, JPEG, WebP and BMP images can be edited.";
const INVALID: &str = "Couldn’t decode this image. You can still attach the original.";
const ANIMATED: &str = "Animated images are sent unchanged.";
const TOO_LARGE: &str = "To edit, choose an image up to 23 megapixels and 32 MiB.";
const FAILED: &str = "Couldn’t prepare a copy of this image.";
const LIMIT: usize = 32 * 1024 * 1024;
pub const MASK: [u8; 4] = [19, 22, 29, 255];
pub const INK: [u8; 4] = [255, 188, 76, 255];
pub type Size = (u32, u32);
pub type Point = (f32, f32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}
impl Area {
    pub fn full((w, h): Size) -> Self {
        Self {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        }
    }
    pub fn size(self) -> Size {
        (
            self.right.saturating_sub(self.left),
            self.bottom.saturating_sub(self.top),
        )
    }
    pub fn clamp(self, to: Self) -> Option<Self> {
        let a = Self {
            left: self.left.max(to.left),
            right: self.right.min(to.right),
            top: self.top.max(to.top),
            bottom: self.bottom.min(to.bottom),
        };
        (a.left < a.right && a.top < a.bottom).then_some(a)
    }
    pub fn drag(a: Point, b: Point) -> Self {
        Self {
            left: a.0.min(b.0).floor() as u32,
            top: a.1.min(b.1).floor() as u32,
            right: a.0.max(b.0).ceil() as u32,
            bottom: a.1.max(b.1).ceil() as u32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub tail: Point,
    pub tip: Point,
    pub width: f32,
}
impl Arrow {
    pub fn lines(self) -> [(Point, Point); 3] {
        let dx = self.tip.0 - self.tail.0;
        let dy = self.tip.1 - self.tail.1;
        let len = dx.hypot(dy).max(0.1);
        let scale = (self.width * 3.7).min(len * 0.45) / len;
        let wing = |t: f32| {
            (
                self.tip.0 - (dx + dy * t) * scale,
                self.tip.1 - (dy - dx * t) * scale,
            )
        };
        [
            (self.tail, self.tip),
            (wing(0.63), self.tip),
            (wing(-0.63), self.tip),
        ]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edits {
    pub crop: Area,
    pub covers: Vec<Area>,
    pub arrows: Vec<Arrow>,
    pub turns: u8,
    pub compact: bool,
}
impl Edits {
    pub fn new(size: Size) -> Self {
        Self {
            crop: Area::full(size),
            covers: vec![],
            arrows: vec![],
            turns: 0,
            compact: false,
        }
    }
    pub fn output_size(&self) -> Size {
        let (w, h) = self.crop.size();
        let rotated = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        if self.compact {
            fit(rotated, 1920)
        } else {
            rotated
        }
    }
}

pub struct Loaded {
    pub pixels: Arc<RgbaImage>,
    pub size: Option<usize>,
    pub thumbnail: eg::ColorImage,
}
/// Profile animations are uploaded exactly as chosen, with explicit consent.
/// Still images use the same orientation and memory limits as attachments.
pub(crate) fn portrait(bytes: &[u8]) -> Result<Option<Loaded>, &'static str> {
    if bytes.len() > LIMIT {
        return Err(TOO_LARGE);
    }
    if matches!(image::guess_format(bytes), Ok(ImageFormat::Gif)) {
        let (w, h) = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Gif)
            .into_dimensions()
            .map_err(|_| INVALID)?;
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 23_000_000 {
            return Err(TOO_LARGE);
        }
        return Ok(None);
    }
    match decode(bytes) {
        Ok(pixels) => prepare(pixels, Some(bytes.len())).map(Some),
        Err(ANIMATED) => Ok(None),
        Err(e) => Err(e),
    }
}
pub(crate) fn portrait_bytes(
    source: &RgbaImage,
    area: Area,
    edge: u32,
) -> Result<Vec<u8>, &'static str> {
    let mut edits = Edits::new(source.dimensions());
    edits.crop = area;
    let crop = paint(source, &edits)?;
    let result = scale(&crop, fit(crop.dimensions(), edge), false)?;
    encode(result, false).map(|(bytes, _)| bytes)
}
pub fn load(file: &Pending) -> Result<Loaded, &'static str> {
    let bytes = file.bytes().map_err(|_| "Couldn’t read this attachment.")?;
    let pixels = decode(&bytes)?;
    prepare(pixels, Some(bytes.len()))
}
pub(super) fn prepare(pixels: RgbaImage, size: Option<usize>) -> Result<Loaded, &'static str> {
    let mut thumb = scale(&pixels, fit(pixels.dimensions(), 1600), true)?;
    clean_alpha(&mut thumb);
    let thumbnail = eg::ColorImage::from_rgba_unmultiplied(
        [thumb.width() as usize, thumb.height() as usize],
        thumb.as_raw(),
    );
    Ok(Loaded {
        pixels: Arc::new(pixels),
        size,
        thumbnail,
    })
}
fn decode(bytes: &[u8]) -> Result<RgbaImage, &'static str> {
    if bytes.len() > LIMIT {
        return Err(TOO_LARGE);
    }
    let format = image::guess_format(bytes).map_err(|_| UNSUPPORTED)?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Bmp
    ) {
        return Err(UNSUPPORTED);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(12288);
    limits.max_image_height = Some(12288);
    limits.max_alloc = Some(115 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| INVALID)?;
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > 23_000_000
        || decoder.total_bytes() > 110 * 1024 * 1024
    {
        return Err(TOO_LARGE);
    }
    // Check the animation flags before materializing a still frame.
    match format {
        ImageFormat::Png
            if image::codecs::png::PngDecoder::new(Cursor::new(bytes))
                .map_err(|_| INVALID)?
                .is_apng()
                .map_err(|_| INVALID)? =>
        {
            return Err(ANIMATED)
        }
        ImageFormat::WebP
            if image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
                .map_err(|_| INVALID)?
                .has_animation() =>
        {
            return Err(ANIMATED)
        }
        _ => {}
    }
    let orientation = decoder.orientation().map_err(|_| INVALID)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| INVALID)?;
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}
fn fit(size: Size, edge: u32) -> Size {
    let long = size.0.max(size.1);
    if long <= edge {
        return size;
    }
    let shrink = |v: u32| ((v * edge + long / 2) / long).max(1);
    (shrink(size.0), shrink(size.1))
}
fn scale(src: &RgbaImage, (w, h): Size, preview: bool) -> Result<RgbaImage, &'static str> {
    if src.dimensions() == (w, h) {
        return Ok(src.clone());
    }
    let kind = fir::PixelType::U8x4;
    let input = fir::images::ImageRef::new(src.width(), src.height(), src.as_raw(), kind)
        .map_err(|_| FAILED)?;
    let mut output = fir::images::Image::new(w, h, kind);
    let filter = if preview {
        fir::FilterType::Bilinear
    } else {
        fir::FilterType::Lanczos3
    };
    let options = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(filter))
        .use_alpha(true);
    fir::Resizer::new()
        .resize(&input, &mut output, &options)
        .map_err(|_| FAILED)?;
    RgbaImage::from_raw(w, h, output.into_vec()).ok_or(FAILED)
}
fn clean_alpha(src: &mut RgbaImage) {
    for pixel in src.pixels_mut() {
        if pixel[3] == 0 {
            pixel.0 = [0; 4];
        }
    }
}

fn line(dst: &mut RgbaImage, from: Point, to: Point, radius: f32, color: [u8; 4]) {
    // Scan along the dominant axis. Each strip contains just the stroke and
    // its rounded ends, even for a diagonal across a very large screenshot.
    let transpose = (to.1 - from.1).abs() > (to.0 - from.0).abs();
    let xy = |(x, y): Point| if transpose { (y, x) } else { (x, y) };
    let (x, y) = xy(from);
    let (u, v) = xy(to);
    let (w, h) = if transpose {
        (dst.height(), dst.width())
    } else {
        dst.dimensions()
    };
    let (dx, dy) = (u - x, v - y);
    let denom = dx.mul_add(dx, dy * dy).max(0.0001);
    for i in (x.min(u) - radius).floor() as u32..((x.max(u) + radius).ceil() as u32).min(w) {
        let a = i as f32 + 0.5 - x;
        let center = if dx.abs() > 0.001 {
            y + (a / dx).clamp(0., 1.) * dy
        } else {
            y
        };
        let pad = radius * 1.5 + 1.;
        for j in (center - pad).floor() as u32..((center + pad).ceil() as u32).min(h) {
            let b = j as f32 + 0.5 - y;
            let t = ((a * dx + b * dy) / denom).clamp(0., 1.);
            let d = (a - t * dx).hypot(b - t * dy);
            let coverage = (radius + 0.5 - d).clamp(0., 1.);
            if coverage > 0. {
                let px = if transpose {
                    dst.get_pixel_mut(j, i)
                } else {
                    dst.get_pixel_mut(i, j)
                };
                let under = px[3] as f32 / 255. * (1. - coverage);
                let alpha = coverage + under;
                for i in 0..3 {
                    px[i] =
                        ((color[i] as f32 * coverage + px[i] as f32 * under) / alpha).round() as u8;
                }
                px[3] = (255. * alpha).round() as u8;
            }
        }
    }
}

fn paint(source: &RgbaImage, edits: &Edits) -> Result<RgbaImage, &'static str> {
    let crop = edits.crop;
    if crop.clamp(Area::full(source.dimensions())) != Some(crop) {
        return Err(FAILED);
    }
    let (w, h) = crop.size();
    let mut result = image::imageops::crop_imm(source, crop.left, crop.top, w, h).to_image();
    // Cover first, before any resampling or encoding. Outside pixels and
    // private details cannot contribute to a downsampled or JPEG boundary.
    for mask in edits.covers.iter().filter_map(|v| v.clamp(crop)) {
        for y in mask.top..mask.bottom {
            let row = (y - crop.top) * w;
            let a = ((row + mask.left - crop.left) * 4) as usize;
            let b = ((row + mask.right - crop.left) * 4) as usize;
            for p in result.as_mut()[a..b].as_chunks_mut::<4>().0 {
                *p = MASK;
            }
        }
    }
    let offset = |(x, y): Point| (x - crop.left as f32, y - crop.top as f32);
    for arrow in &edits.arrows {
        for (thickness, color) in [(0.78, MASK), (0.5, INK)] {
            for (a, b) in arrow.lines() {
                line(
                    &mut result,
                    offset(a),
                    offset(b),
                    arrow.width * thickness,
                    color,
                );
            }
        }
    }
    if edits.compact {
        let size = fit(result.dimensions(), 1920);
        if result.dimensions() != size {
            result = scale(&result, size, false)?;
        }
    }
    clean_alpha(&mut result);
    Ok(match edits.turns % 4 {
        1 => image::imageops::rotate90(&result),
        2 => image::imageops::rotate180(&result),
        3 => image::imageops::rotate270(&result),
        _ => result,
    })
}

pub fn export(source: &RgbaImage, edits: &Edits) -> Result<Pending, &'static str> {
    let image = paint(source, edits)?;
    let (bytes, jpeg) = encode(image, edits.compact)?;
    Ok(Pending::Edited {
        bytes: bytes.into(),
        jpeg,
    })
}
fn encode(image: RgbaImage, compact: bool) -> Result<(Vec<u8>, bool), &'static str> {
    let (w, h) = image.dimensions();
    let mut bytes = Vec::new();
    let jpeg = compact && image.pixels().all(|p| p[3] == 255);
    if jpeg {
        let rgb = DynamicImage::ImageRgba8(image).into_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 86)
            .write_image(rgb.as_raw(), w, h, image::ExtendedColorType::Rgb8)
            .map_err(|_| FAILED)?;
    } else {
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(image.as_raw(), w, h, image::ExtendedColorType::Rgba8)
            .map_err(|_| FAILED)?;
    }
    if bytes.len() > LIMIT {
        return Err("Edited image exceeds 32 MiB. Try Compact or crop a smaller area.");
    }
    Ok((bytes, jpeg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;
    fn source() -> RgbaImage {
        RgbaImage::from_fn(32, 16, |x, y| Rgba([x as u8, y as u8, 160, 255]))
    }
    #[test]
    fn oriented_crop_preserves_the_correct_pixels_and_sanitizes_hidden_rgb() {
        let mut original = source();
        original.put_pixel(5, 3, Rgba([21, 19, 17, 0]));
        let mut edits = Edits::new(original.dimensions());
        edits.crop = Area::drag((14., 8.), (4., 2.));
        edits.turns = 1;
        edits.covers.push(Area::drag((9., 0.), (20., 4.)));
        let file = export(&original, &edits).unwrap();
        let bytes = file.bytes().unwrap();
        let after = decode(&bytes).unwrap();
        assert_eq!(after.dimensions(), (6, 10));
        assert_eq!(after.get_pixel(0, 0).0, [4, 7, 160, 255]);
        assert_eq!(after.get_pixel(5, 9).0, MASK);
        assert_eq!(after.get_pixel(4, 1).0, [0; 4]);
        assert_eq!(original.get_pixel(5, 3).0, [21, 19, 17, 0]);
        assert_eq!(file.name(), "edited-image.png");
        assert!(!bytes
            .windows(4)
            .any(|s| s == b"eXIf" || s == b"tEXt" || s == b"iTXt"));
    }
    #[test]
    fn changing_covered_and_outside_pixels_cannot_affect_compact_or_lossless_exports() {
        let a = RgbaImage::from_pixel(2200, 24, Rgba([100, 145, 180, 255]));
        let mut b = a.clone();
        let mut edits = Edits::new(a.dimensions());
        edits.crop = Area::drag((80., 3.), (2183., 21.));
        let cover = Area::drag((1807., 8.), (1901., 19.));
        edits.covers.push(cover);
        for (x, y, p) in b.enumerate_pixels_mut() {
            if !(80..2183).contains(&x)
                || !(3..21).contains(&y)
                || (1807..1901).contains(&x) && (8..19).contains(&y)
            {
                *p = Rgba([255, 0, 50, 127]);
            }
        }
        for compact in [false, true] {
            edits.compact = compact;
            let left = export(&a, &edits).unwrap();
            let right = export(&b, &edits).unwrap();
            assert_eq!(left.bytes().unwrap(), right.bytes().unwrap());
            let image = decode(&left.bytes().unwrap()).unwrap();
            assert_eq!(image.dimensions(), edits.output_size());
            assert_eq!(image.width(), if compact { 1920 } else { 2103 });
            assert_eq!(left.name().ends_with(".jpg"), compact);
        }
    }
    #[test]
    fn arrows_apply_inside_clipped_pixels_and_transparency_stays_lossless() {
        let src = RgbaImage::from_pixel(110, 88, Rgba([0; 4]));
        let mut edits = Edits::new(src.dimensions());
        edits.arrows.push(Arrow {
            tail: (95., 81.),
            tip: (2., 6.),
            width: 5.,
        });
        edits.compact = true;
        let png = export(&src, &edits).unwrap();
        assert!(png.name().ends_with(".png"));
        let dst = decode(&png.bytes().unwrap()).unwrap();
        assert_eq!(dst.dimensions(), (110, 88));
        assert_eq!(dst.get_pixel(48, 43).0, INK);
        assert_eq!(dst.get_pixel(90, 1).0, [0; 4]);
    }
    #[test]
    fn reject_invalid_inputs_and_animated_gifs() {
        for bytes in [&b"not an image"[..], b"GIF89a", b"\x89PNG\r\n\x1a\n"] {
            assert!(decode(bytes).is_err());
        }
        let src = source();
        let mut edits = Edits::new(src.dimensions());
        edits.crop.right = 33;
        assert!(export(&src, &edits).is_err());
    }
}
