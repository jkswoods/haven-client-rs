//! Run all WinRT calls on one MTA. Keep only the most recent requested state.
use super::{feedback, Banner, UNAVAILABLE};
use std::ffi::{c_char, CString};
use tokio::sync::watch;

unsafe extern "C" {
    fn haven_notices_start(callback: extern "C" fn(u8, u64)) -> bool;
    fn haven_notices_post(token: u64, text: *const c_char);
    fn haven_notices_stop();
}
pub(super) struct Driver(watch::Sender<Option<Banner>>);
impl Driver {
    pub(super) fn start() -> Self {
        let (tx, mut rx) = watch::channel(None::<Banner>);
        let started = std::thread::Builder::new()
            .name("haven-desktop-alerts".into())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread().build() else {
                    feedback(UNAVAILABLE, 0);
                    return;
                };
                if !unsafe { haven_notices_start(feedback) } {
                    return;
                }
                while runtime.block_on(rx.changed()).is_ok() {
                    let banner = *rx.borrow_and_update();
                    let text = banner.map(|b| CString::new(b.text).expect("static alert text"));
                    unsafe {
                        haven_notices_post(
                            banner.map_or(0, |b| b.token),
                            text.as_ref().map_or(std::ptr::null(), |t| t.as_ptr()),
                        );
                    }
                }
                unsafe {
                    haven_notices_stop();
                }
            });
        if started.is_err() {
            feedback(UNAVAILABLE, 0);
        }
        Self(tx)
    }
    pub(super) fn change(&mut self, banner: Option<Banner>) {
        let _ = self.0.send(banner);
    }
}
