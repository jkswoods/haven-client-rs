//! Thin adapters for ScreenCaptureKit and WASAPI process loopback. Handles
//! never cross a thread boundary. A launch timestamp guards against PID reuse.
use super::Application;
use std::ffi::c_void;

#[derive(Clone, Copy)]
#[repr(C)]
struct Row {
    pid: u32,
    instance: u64,
    label: [u8; 256],
}
unsafe extern "C" {
    fn haven_apps(rows: *mut Row, cap: u32) -> u32;
    #[cfg(windows)]
    fn haven_playing(rows: *mut Row, cap: u32) -> u32;
    fn haven_audio_open(pid: u32, instance: u64) -> *mut c_void;
    fn haven_audio_read(handle: *mut c_void, dest: *mut f32, len: u32) -> i32;
    fn haven_audio_close(handle: *mut c_void);
}
pub(super) fn list() -> Vec<Application> {
    let apps = enumerate(haven_apps, false);
    #[cfg(windows)]
    let apps = apps
        .into_iter()
        .chain(enumerate(haven_playing, true))
        .collect();
    apps
}
fn enumerate(read: unsafe extern "C" fn(*mut Row, u32) -> u32, active: bool) -> Vec<Application> {
    let mut rows = vec![
        Row {
            pid: 0,
            instance: 0,
            label: [0; 256]
        };
        128
    ];
    // SAFETY: The native function writes at most cap rows and retains no pointer.
    let n = unsafe { read(rows.as_mut_ptr(), rows.len() as u32) };
    rows.into_iter()
        .take(n as usize)
        .map(|row| {
            let end = row
                .label
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(row.label.len());
            let label = String::from_utf8_lossy(&row.label[..end]).into_owned();
            Application {
                pid: row.pid,
                instance: row.instance,
                stream: 0,
                label,
                active,
            }
        })
        .collect()
}
pub(super) struct Input(std::ptr::NonNull<c_void>);
impl Input {
    pub(super) fn open(app: &Application) -> Option<Self> {
        // SAFETY: Returns an owned handle on this worker, or null on failure.
        std::ptr::NonNull::new(unsafe { haven_audio_open(app.pid, app.instance) }).map(Self)
    }
    pub(super) fn read(&mut self, buf: &mut [f32]) -> Option<usize> {
        // SAFETY: The worker owns the handle. No callback holds the Rust buffer.
        let n = unsafe { haven_audio_read(self.0.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        usize::try_from(n).ok().filter(|&n| n <= buf.len())
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        // SAFETY: Paired exactly once with a successful open on this thread.
        unsafe { haven_audio_close(self.0.as_ptr()) }
    }
}
