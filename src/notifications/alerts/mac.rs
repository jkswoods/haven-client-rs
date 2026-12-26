use super::{feedback, Banner};
use std::ffi::{c_char, CString};

unsafe extern "C" {
    fn haven_notices_start(callback: extern "C" fn(u8, u64));
    fn haven_notices_post(token: u64, text: *const c_char);
}

pub(super) struct Driver;
impl Driver {
    pub(super) fn start() -> Self {
        // Called by the root viewport only. All Cocoa state lives on its main queue.
        unsafe {
            haven_notices_start(feedback);
        }
        Self
    }
    pub(super) fn change(&mut self, banner: Option<Banner>) {
        let text = banner.map(|b| CString::new(b.text).expect("static alert text"));
        unsafe {
            haven_notices_post(
                banner.map_or(0, |b| b.token),
                text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()),
            );
        }
    }
}
impl Drop for Driver {
    fn drop(&mut self) {
        self.change(None);
    }
}
