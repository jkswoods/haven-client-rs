//! Keep narrow changes cheap without trusting capture APIs to supply dirty
//! rectangles. Work only on exact source and chroma boundaries so the scaler
//! sees the same ratio as the full picture.
use super::{band_height, valid_input, Frame, Resolution, Result, VideoFrame};
use std::ops::Range;

const MAX_PIXELS: u32 = 256 * 1024;

#[derive(Default)]
pub(in crate::voice::screen) struct Patch {
    raw: Vec<u8>,
    converted: Frame,
}

pub(in crate::voice::screen) struct Damage {
    rows: Range<u32>,
    cols: Range<u32>,
}

impl Damage {
    pub fn full((w, h): (u32, u32)) -> Self {
        Self {
            rows: 0..h,
            cols: 0..w,
        }
    }
    fn include(&mut self, other: Self) {
        self.rows.start = self.rows.start.min(other.rows.start);
        self.rows.end = self.rows.end.max(other.rows.end);
        self.cols.start = self.cols.start.min(other.cols.start);
        self.cols.end = self.cols.end.max(other.cols.end);
    }
}

impl Frame {
    /// Accumulate edits while the encoder is rate-limited or transport is
    /// busy. Changing format or dimensions invalidates all earlier bounds.
    pub fn changes(
        &self,
        old: &VideoFrame,
        next: &VideoFrame,
        pending: Option<Damage>,
    ) -> Option<Damage> {
        let (w, h) = next.size;
        if old.size != next.size
            || old.pix_fmt != next.pix_fmt
            || old.vframe.len() != next.vframe.len()
            || !valid_input(next)
            || self.size.1 == 0
        {
            return Some(Damage::full(next.size));
        }
        if pending
            .as_ref()
            .is_some_and(|p| p.rows == (0..h) && p.cols == (0..w))
        {
            return pending;
        }
        let Some(rows) = self.changed_rows(old, next) else {
            return pending;
        };
        let cols = self.changed_columns(old, next, &rows).unwrap_or(0..w);
        let mut area = Damage { rows, cols };
        if let Some(previous) = pending {
            area.include(previous);
        }
        Some(area)
    }

    fn changed_columns(
        &self,
        old: &VideoFrame,
        next: &VideoFrame,
        rows: &Range<u32>,
    ) -> Option<Range<u32>> {
        let w = next.size.0;
        let width = self.size.0;
        let lines = rows.end - rows.start;
        if width < 512 || !width.is_multiple_of(16) || w * lines < 128 * 1024 {
            return None;
        }
        // Multiples of 16 destination pixels keep SIMD and chroma blocks
        // intact. Skip awkward ratios and abandon wide motion immediately.
        let unit = band_height(w, width / 8);
        let step = unit * 64_u32.div_ceil(unit);
        let max = (w / 3).min(MAX_PIXELS / lines);
        if step > max {
            return None;
        }
        let stride = w as usize * 4;
        let bytes = step as usize * 4;
        let slice = rows.start as usize * stride..rows.end as usize * stride;
        let mut left = stride;
        let mut right = 0;
        for (a, b) in old.vframe[slice.clone()]
            .chunks_exact(stride)
            .zip(next.vframe[slice].chunks_exact(stride))
        {
            // The two large comparisons become memcmp on unchanged margins.
            // Only search by block when a margin actually changes.
            if left > 0 && a[..left] != b[..left] {
                left = a[..left]
                    .chunks(bytes)
                    .zip(b[..left].chunks(bytes))
                    .position(|(x, y)| x != y)?
                    * bytes;
            }
            let start = right.max(left);
            if start < stride && a[start..] != b[start..] {
                let block = a[start..]
                    .chunks(bytes)
                    .zip(b[start..].chunks(bytes))
                    .rposition(|(x, y)| x != y)?;
                right = (start + (block + 1) * bytes).min(stride);
            }
            if right.saturating_sub(left) > max as usize * 4 {
                return None;
            }
        }
        (right > left).then_some((left / 4) as u32..(right / 4) as u32)
    }

    pub fn update_area(
        &mut self,
        frame: &VideoFrame,
        resolution: Resolution,
        area: Damage,
        patch: &mut Patch,
    ) -> Result<()> {
        let Damage { rows, cols } = area;
        let (w, h) = frame.size;
        let (width, height) = self.size;
        if !valid_input(frame)
            || self.size != resolution.fit(w, h)
            || cols.len() >= w as usize
            || cols.len() * rows.len() > MAX_PIXELS as usize
        {
            return self.update_rows(frame, resolution, rows);
        }
        let stride = w as usize * 4;
        let bytes = cols.start as usize * 4..cols.end as usize * 4;
        // Pack a bounded rectangle to reuse the full-frame converter. The
        // buffers belong to this capture worker and never enter the UI.
        patch.raw.clear();
        patch.raw.reserve_exact(rows.len() * bytes.len());
        for line in frame.vframe[rows.start as usize * stride..rows.end as usize * stride]
            .chunks_exact(stride)
        {
            patch.raw.extend_from_slice(&line[bytes.clone()]);
        }
        let input = VideoFrame {
            size: (cols.end - cols.start, rows.end - rows.start),
            vframe: std::mem::take(&mut patch.raw),
            pix_fmt: frame.pix_fmt,
            ts: frame.ts,
        };
        let pw = input.size.0 * width / w;
        let ph = input.size.1 * height / h;
        patch.converted.pixels.resize((pw * ph * 3 / 2) as usize, 0);
        patch
            .converted
            .convert_rows(&input, pw, ph, 0..input.size.1)?;
        patch.raw = input.vframe;
        let left = cols.start * width / w;
        let top = rows.start * height / h;
        let mut pixels = self.pixels.as_mut_slice();
        let mut source = patch.converted.pixels.as_slice();
        for scale in [1, 2, 2] {
            let (plane, rest) = pixels.split_at_mut((width * height / (scale * scale)) as usize);
            let (src, tail) = source.split_at((pw * ph / (scale * scale)) as usize);
            let stride = (width / scale) as usize;
            let start = (top / scale) as usize * stride + (left / scale) as usize;
            for (to, from) in plane[start..]
                .chunks_mut(stride)
                .zip(src.chunks_exact((pw / scale) as usize))
            {
                to[..from.len()].copy_from_slice(from);
            }
            pixels = rest;
            source = tail;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{fixture, PixFmt};
    use super::*;

    #[test]
    fn narrow_changes_match_whole_i420_frames_through_repeated_edits() {
        for (w, h, size, format) in [
            (1920, 1080, Resolution::Standard, PixFmt::Bgra),
            (2560, 1440, Resolution::Full, PixFmt::Rgba),
            (1280, 720, Resolution::Standard, PixFmt::Bgr0),
            (1024, 768, Resolution::Standard, PixFmt::Rgb0),
        ] {
            let mut src = fixture(w, h);
            src.pix_fmt = format;
            let mut seed = 7847_u32;
            for v in &mut src.vframe {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                *v = (seed >> 24) as u8;
            }
            let mut f = Frame::default();
            let mut patch = Patch::default();
            let mut all = Frame::default();
            f.update_rows(&src, size, 0..h).unwrap();
            assert!(f.changes(&src, &src, None).is_none());
            for x in [0, w / 2 + 7, w - 32] {
                let mut next = src.clone();
                for (i, line) in next.vframe.chunks_exact_mut(w as usize * 4).enumerate() {
                    if x == 0 || (i >= 15 && i < h as usize - 13) {
                        let pixel = (x as usize + i % 32) * 4;
                        line[pixel..pixel + 3].fill(i as u8);
                    }
                }
                let area = f.changes(&src, &next, None).unwrap();
                assert!(area.cols.contains(&x) && area.cols.contains(&(x + 31)));
                assert!(area.cols.len() < (w / 2) as usize, "{w}×{h}, x={x}");
                f.update_area(&next, size, area, &mut patch).unwrap();
                all.update_rows(&next, size, 0..h).unwrap();
                assert!(f.pixels == all.pixels, "{w}×{h}, x={x}");
                src = next;
            }
            assert!(patch.raw.capacity() <= 4 * MAX_PIXELS as usize);
        }
    }
    #[test]
    fn pending_damage_survives_skipped_ticks_and_resets_on_source_change() {
        let a = fixture(1280, 720);
        let mut b = a.clone();
        let mut c = a.clone();
        let mut f = Frame::default();
        f.update(&a, false).unwrap();
        b.vframe[110] ^= 255;
        let last = b.vframe.len() - 4;
        b.vframe[last - 1279 * 4] ^= 255;
        c.vframe.clone_from(&b.vframe);
        c.vframe[last] ^= 255;
        let first = f.changes(&a, &b, None);
        let same = f.changes(&b, &b, first);
        let all = f.changes(&b, &c, same).unwrap();
        assert_eq!(all.rows, 0..720);
        assert_eq!(all.cols, 0..1280);
        let smaller = fixture(519, 311);
        let area = f.changes(&c, &smaller, Some(all)).unwrap();
        assert_eq!(area.rows, 0..311);
        assert_eq!(area.cols, 0..519);
        f.update_area(&smaller, Resolution::Standard, area, &mut Patch::default())
            .unwrap();
        assert_eq!(f.size, (518, 310));
    }
}
