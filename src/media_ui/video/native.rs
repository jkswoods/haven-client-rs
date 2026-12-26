//! System decoders own a copy of the selected attachment and cannot outlive
//! this one worker. They return tightly packed RGBA with presentation times.
use super::*;
use std::{ffi::c_void, ptr::NonNull};

unsafe extern "C" {
    fn haven_movie_open(
        bytes: *const u8,
        len: usize,
        width: *mut u32,
        height: *mut u32,
        duration: *mut f64,
    ) -> *mut c_void;
    fn haven_movie_next(movie: *mut c_void, pixels: *mut u8, len: usize, at: *mut f64) -> i32;
    fn haven_movie_seek(movie: *mut c_void, at: f64) -> i32;
    fn haven_movie_close(movie: *mut c_void);
}

pub(super) struct Native {
    inner: NonNull<c_void>,
    pub info: Info,
}
impl Native {
    pub fn open(data: &[u8]) -> Result<Self, &'static str> {
        let (mut w, mut h, mut duration) = (0, 0, 0.);
        // SAFETY: These are valid for the call. The adapter only retains
        // its own immutable copy, and returns null on failure.
        let handle =
            unsafe { haven_movie_open(data.as_ptr(), data.len(), &mut w, &mut h, &mut duration) };
        let this = Self {
            inner: NonNull::new(handle).ok_or(UNSUPPORTED)?,
            info: Info {
                size: [w as usize, h as usize],
                duration,
            },
        };
        this.info.validate()?;
        Ok(this)
    }
    pub fn seek(&mut self, at: f64) -> Result<(), &'static str> {
        // SAFETY: The non-null decoder belongs to this thread until drop.
        if unsafe { haven_movie_seek(self.inner.as_ptr(), at) } == 1 {
            Ok(())
        } else {
            Err(BAD_FRAME)
        }
    }
    pub fn next(&mut self) -> Result<Option<Frame>, &'static str> {
        let mut pixels = self.info.pixels();
        let len = pixels.len() * 4;
        let mut at = 0.;
        // SAFETY: Color32 has byte layout [r,g,b,a]. Both adapters validate
        // the destination length before writing and always set alpha to 255.
        let result = unsafe {
            haven_movie_next(
                self.inner.as_ptr(),
                pixels.as_mut_ptr().cast(),
                len,
                &mut at,
            )
        };
        match result {
            1 if at.is_finite() && at >= 0. && at <= self.info.duration + 0.1 => {
                Ok(Some(Frame { at, pixels }))
            }
            0 => Ok(None),
            _ => {
                #[cfg(test)]
                eprintln!("System video decoder returned {result:#010x} at {at:.3}s");
                Err(BAD_FRAME)
            }
        }
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        // SAFETY: Exclusive, untransferred ownership from haven_movie_open.
        unsafe {
            haven_movie_close(self.inner.as_ptr());
        }
    }
}
