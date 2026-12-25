//! Observe just the chosen button while in voice. We must not register an
//! exclusive hotkey, since the game needs the same press for team chat.
use super::audio::Controls;
use crate::eg;
use std::sync::{
    atomic::{AtomicU64, Ordering::SeqCst},
    mpsc, Arc,
};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Gate(AtomicU64);
impl Gate {
    pub fn held(&self) -> bool {
        self.0.load(SeqCst) & 1 == 1
    }
    // Start silent, even if the binding is down before the call connects.
    pub(super) fn prime(&self) {
        self.0.store(1, SeqCst)
    }
    fn replace(&self, controls: &Controls, armed: bool) -> u64 {
        // The low bit is the temporary mute. A previous worker's late release
        // must not clear a new press. Rebinding mid-press leaves manual mute on.
        loop {
            let prev = self.0.load(SeqCst);
            if prev > 1 && prev & 1 != 0 {
                controls.mute.store(true, SeqCst);
            }
            let next = (prev & !1).wrapping_add(2);
            if self
                .0
                .compare_exchange(prev, next | u64::from(armed), SeqCst, SeqCst)
                .is_ok()
            {
                return next;
            }
        }
    }
    fn apply(&self, token: u64, down: bool) -> bool {
        self.0
            .compare_exchange(
                token | u64::from(!down),
                token | u64::from(down),
                SeqCst,
                SeqCst,
            )
            .is_ok()
    }
}
#[derive(Default)]
pub(crate) struct Controller {
    key: Option<String>,
    stop: Option<mpsc::Sender<()>>,
    error: Option<mpsc::Receiver<()>>,
    pub failed: bool,
}
impl Controller {
    pub fn sync(&mut self, key: Option<&str>, controls: &Arc<Controls>, ctx: &eg::Context) {
        if key == self.key.as_deref() {
            if !self.failed
                && self
                    .error
                    .as_ref()
                    .is_some_and(|r| !matches!(r.try_recv(), Err(mpsc::TryRecvError::Empty)))
            {
                self.failed = true;
                controls.mute.store(true, SeqCst);
                controls.push_mute.replace(controls, false);
            }
            return;
        }
        let token = controls.push_mute.replace(controls, key.is_some());
        *self = Self::default();
        let Some(key) = key else { return };
        self.key = Some(key.to_owned());
        let key = key.to_owned();
        let (stop, rx) = mpsc::channel();
        let (error, err) = mpsc::channel();
        self.stop = Some(stop);
        self.error = Some(err);
        let control = Arc::downgrade(controls);
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("call-mute-key".into())
            .spawn(move || {
                let mut poll = platform::reader(&key);
                let mut held = true;
                loop {
                    let Some(audio) = control.upgrade() else {
                        return;
                    };
                    if audio.stop.load(SeqCst) {
                        return;
                    }
                    let Some(down) = poll.as_mut().and_then(|state| state()) else {
                        if error.send(()).is_ok() {
                            ctx.request_repaint();
                        }
                        return;
                    };
                    if down != held {
                        if !audio.push_mute.apply(token, down) {
                            return;
                        }
                        if down {
                            audio.hold(false);
                            audio.words.reset();
                        }
                        ctx.request_repaint();
                        held = down;
                    }
                    drop(audio);
                    if !matches!(
                        rx.recv_timeout(Duration::from_millis(8)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        return;
                    }
                }
            });
        if worker.is_err() {
            controls.mute.store(true, SeqCst);
            controls.push_mute.replace(controls, false);
            self.failed = true;
        }
    }
}

const KEYS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
fn function(key: &str) -> Option<usize> {
    let digits = key.strip_prefix('F')?;
    if !matches!(digits.as_bytes(), [b'1'..=b'9'] | [b'1', b'0'..=b'2']) {
        return None;
    }
    digits
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|&n| n < 12)
}
fn normal(key: &str) -> Option<usize> {
    (key.len() == 1).then(|| KEYS.iter().position(|n| *n == key.as_bytes()[0]))?
}
fn mouse(key: &str) -> Option<usize> {
    ["Mouse 3", "Mouse 4", "Mouse 5"]
        .iter()
        .position(|v| *v == key)
}
pub(crate) fn valid(key: &str) -> bool {
    mouse(key).is_some() || function(key).is_some() || normal(key).is_some() || key == "Space"
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    }
    pub fn reader(key: &str) -> Option<impl FnMut() -> Option<bool>> {
        // Physical ANSI virtual codes in the same order as KEYS.
        const ANSI: [u16; 36] = [
            0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7,
            16, 6, 29, 18, 19, 20, 21, 23, 22, 26, 28, 25,
        ];
        const FN: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
        let button = mouse(key);
        let code = if key == "Space" {
            49
        } else if let Some(n) = normal(key) {
            ANSI[n]
        } else if button.is_some() {
            0
        } else {
            FN[function(key)?]
        };
        // SAFETY: System APIs returning the state of this one configured key.
        Some(move || {
            Some(unsafe {
                if let Some(n) = button {
                    CGEventSourceButtonState(0, n as u32 + 2)
                } else {
                    CGEventSourceKeyState(0, code)
                }
            })
        })
    }
}
#[cfg(target_os = "windows")]
mod platform {
    use super::*;
    pub fn reader(key: &str) -> Option<impl FnMut() -> Option<bool>> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let code = if let Some(n) = mouse(key) {
            [VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2][n]
        } else if key == "Space" {
            VK_SPACE
        } else if let Some(n) = normal(key) {
            u16::from(KEYS[n])
        } else {
            VK_F1 + function(key)? as u16
        };
        // SAFETY: Only use the down bit for the one selected button.
        Some(move || Some(unsafe { GetAsyncKeyState(i32::from(code)) < 0 }))
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use crate::sounds::platform::Pointer;
    use x11rb::{
        connection::Connection,
        protocol::{
            xinput::{ConnectionExt as _, DeviceType},
            xproto::ConnectionExt as _,
        },
    };
    pub fn reader(key: &str) -> Option<impl FnMut() -> Option<bool>> {
        let pointer = Pointer::connect().ok()?;
        let conn = &pointer.conn;
        let mut button = None;
        let mut code = 0;
        if let Some(n) = mouse(key) {
            conn.xinput_xi_query_version(2, 0).ok()?.reply().ok()?;
            let devices = conn.xinput_xi_query_device(1u16).ok()?.reply().ok()?;
            let id = devices
                .infos
                .iter()
                .find(|x| x.enabled && x.type_ == DeviceType::MASTER_POINTER)?
                .deviceid;
            button = Some((id, [2, 8, 9][n]));
        } else {
            let symbol = if key == "Space" {
                32
            } else if let Some(n) = normal(key) {
                u32::from(KEYS[n].to_ascii_lowercase())
            } else {
                0xffbe + function(key)? as u32
            };
            let first = conn.setup().min_keycode;
            let count = conn
                .setup()
                .max_keycode
                .checked_sub(first)?
                .checked_add(1)?;
            let map = conn.get_keyboard_mapping(first, count).ok()?.reply().ok()?;
            if map.keysyms_per_keycode == 0 {
                return None;
            }
            code = usize::from(first)
                + map
                    .keysyms
                    .chunks(usize::from(map.keysyms_per_keycode))
                    .position(|v| v.first() == Some(&symbol))?;
        }
        Some(move || {
            if let Some((device, bit)) = button {
                let reply = pointer
                    .conn
                    .xinput_xi_query_pointer(pointer.root, device)
                    .ok()?
                    .reply()
                    .ok()?;
                Some(reply.buttons.first()? & (1u32 << bit) != 0)
            } else {
                let reply = pointer.conn.query_keymap().ok()?.reply().ok()?;
                Some(reply.keys.get(code / 8)? & (1u8 << (code % 8)) != 0)
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_never_undoes_manual_mute_deafen_or_a_new_binding() {
        let controls = Controls::default();
        let gate = &controls.push_mute;
        let a = gate.replace(&controls, false);
        assert!(!controls.silent());
        assert!(gate.apply(a, true) && controls.silent());
        controls.mute.store(true, SeqCst);
        assert!(gate.apply(a, false) && controls.silent());
        controls.mute.store(false, SeqCst);
        assert!(gate.apply(a, true));
        controls.deaf.store(true, SeqCst);
        assert!(gate.apply(a, false) && controls.silent());
        controls.deaf.store(false, SeqCst);
        assert!(!controls.silent());
        gate.apply(a, true);
        let b = gate.replace(&controls, false);
        assert!(controls.mute.load(SeqCst));
        assert!(gate.apply(b, true));
        assert!(!gate.apply(a, false) && gate.held());
    }
}
