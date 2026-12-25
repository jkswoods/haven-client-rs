//! Open only the camera selected in this session. No
//! microphone input. Use the same bounded VP8 encoder as a window share.
use super::*;
use scrcap::PixFmt;
use std::ffi::{c_char, c_void, CString};
use std::ptr::NonNull;

const MAX: usize = 1280 * 720 * 4;
const LOST: &str = "Camera disconnected or stopped. Turn it on again when it’s ready.";
const OPEN: &str =
    "Can’t open that camera. Check the device, camera permissions and other video apps.";
unsafe extern "C" {
    fn haven_camera_permission(ask: i32) -> i32;
    fn haven_camera_open(key: *const c_char) -> *mut c_void;
    fn haven_camera_read(
        p: *mut c_void,
        dst: *mut u8,
        capacity: usize,
        w: *mut u32,
        h: *mut u32,
    ) -> i32;
    fn haven_camera_close(p: *mut c_void);
}
struct Camera(NonNull<c_void>);
impl Drop for Camera {
    fn drop(&mut self) {
        // SAFETY: The dedicated worker is the sole owner of this handle.
        unsafe {
            haven_camera_close(self.0.as_ptr());
        }
    }
}

impl Source {
    pub(in crate::voice::screen) fn camera(
        ctx: eg::Context,
        device: Option<CString>,
    ) -> Result<Arc<Self>> {
        let source = Self::named("camera")?;
        let worker = source.clone();
        std::thread::Builder::new()
            .name("camera".into())
            .spawn(move || {
                let result = worker.capture_camera(&ctx, device);
                worker.finish(result);
                ctx.request_repaint();
            })
            .map_err(|_| OPEN)?;
        Ok(source)
    }
    fn capture_camera(&self, ctx: &eg::Context, device: Option<CString>) -> Result<()> {
        let since = Instant::now();
        let mut ask = 1;
        while !self.closed() {
            // SAFETY: Requesting permission cannot open a device, and the
            // platform completion block does not borrow anything from Rust.
            match unsafe { haven_camera_permission(ask) } {
                1 => break,
                -2 => return Err("Open the packaged Haven Native app to request camera access."),
                0 if since.elapsed() < Duration::from_secs(60) => {}
                _ => return Err("Allow camera access in system settings, then try again."),
            }
            ask = 0;
            std::thread::sleep(Duration::from_millis(100));
        }
        if self.closed() {
            return Ok(());
        }
        // SAFETY: The optional identifier lives through this call. Adapters do
        // not retain it. A successful handle stays on this thread until drop.
        let key = device.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        let camera = Camera(NonNull::new(unsafe { haven_camera_open(key) }).ok_or(OPEN)?);
        drop(device);
        let mut last = Instant::now();
        let mut pump = Pump::default();
        let mut buffer = vec![0; MAX];
        let mut previous = None;
        while !self.closed() {
            let started = Instant::now();
            let (mut width, mut height) = (0, 0);
            // SAFETY: The adapter only writes within the supplied slice.
            // It retains neither the destination nor the dimension pointers.
            let status = unsafe {
                haven_camera_read(
                    camera.0.as_ptr(),
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &mut width,
                    &mut height,
                )
            };
            match status {
                0 if last.elapsed() < Duration::from_secs(6) => {}
                1 if (2..=1280).contains(&width) && (2..=720).contains(&height) => {
                    if previous.is_some_and(|s| s != (width, height)) {
                        return Err(LOST);
                    }
                    previous = Some((width, height));
                    last = Instant::now();
                    let mut pixels = pump.latest.take().map_or_else(Vec::new, |f| f.vframe);
                    pixels.clear();
                    pixels.extend_from_slice(&buffer[..(4 * width * height) as usize]);
                    let frame = VideoFrame {
                        vframe: pixels,
                        size: (width, height),
                        pix_fmt: PixFmt::Bgra,
                        ts: 0,
                    };
                    // A camera preview moves. Keep it local and refresh it
                    // until confirmation, then release the preview texture.
                    if !self.live() {
                        pump.seen = false;
                    }
                    pump.step(self, Some(frame), ctx)?;
                }
                _ => return Err(LOST),
            }
            let delay = Duration::from_millis(if self.live() { 66 } else { 100 });
            std::thread::sleep(delay.saturating_sub(started.elapsed()));
        }
        Ok(())
    }
}
