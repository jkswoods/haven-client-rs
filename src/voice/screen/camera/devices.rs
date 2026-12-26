//! Device discovery is user-initiated. Names and opaque OS identifiers
//! belong to this picker alone, never to saved settings or signalling.
use super::*;
use std::ffi::{c_char, c_void, CStr, CString};
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Found = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char);
unsafe extern "C" {
    fn haven_camera_list(context: *mut c_void, report: Found);
}
pub(super) struct Device {
    pub(super) label: String,
    pub(super) key: Option<CString>,
}

unsafe extern "C" fn collect(context: *mut c_void, key: *const c_char, label: *const c_char) {
    if key.is_null() || label.is_null() {
        return;
    }
    // SAFETY: Only called by haven_camera_list, synchronously on the scanner
    // thread. The adapter lends two NUL-terminated strings for this call.
    let (devices, key, label) = unsafe {
        (
            &mut *context.cast::<Vec<Device>>(),
            CStr::from_ptr(key),
            CStr::from_ptr(label),
        )
    };
    let bytes = key.to_bytes();
    if devices.len() >= 64
        || bytes.is_empty()
        || bytes.len() > 4096
        || devices.iter().any(|d| d.key.as_deref() == Some(key))
    {
        return;
    }
    let mut name = label
        .to_string_lossy()
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect::<String>()
        .trim()
        .to_owned();
    if name.is_empty() {
        name = "Camera".into();
    }
    if devices.iter().any(|d| d.label == name) {
        name = format!("{name} · {}", devices.len() + 1);
    }
    devices.push(Device {
        key: Some(key.to_owned()),
        label: name,
    });
}
fn scan() -> Vec<Device> {
    let mut devices: Vec<Device> = vec![];
    // SAFETY: Synchronous enumeration. No adapter stores this pointer or
    // calls the callback on a second thread.
    unsafe {
        haven_camera_list((&raw mut devices).cast(), collect);
    }
    devices
}

pub(super) struct Picker {
    scan: Option<Receiver<Vec<Device>>>,
    devices: Vec<Device>,
    index: usize,
    reveal: bool,
}
pub(super) enum Pick {
    Cancel,
    Wait,
    Open(Device),
}
impl Picker {
    pub(super) fn begin(ctx: &eg::Context) -> Self {
        let (tx, rx) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("camera-list".into())
            .spawn(move || {
                let _ = tx.send(scan());
                ctx.request_repaint();
            });
        Self {
            scan: Some(rx),
            devices: vec![],
            index: 0,
            reveal: false,
        }
    }
    fn poll(&mut self) {
        let Some(scan) = &self.scan else { return };
        self.devices = match scan.try_recv() {
            Ok(v) => v,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => vec![],
        };
        self.scan = None;
    }
    pub(super) fn show(
        &mut self,
        ctx: &eg::Context,
        p: Palette,
        room: &str,
        sharing: bool,
    ) -> Pick {
        self.poll();
        let mut cancel = false;
        let mut refresh = false;
        let mut open = false;
        let width = (ctx.content_rect().width() - 84.).clamp(236., 408.);
        let panel=w::dialog::modal(ctx,"camera-device".into(),p)
            .frame(w::panel(p).inner_margin(18))
            .show(ctx,|ui|{
                ui.set_width(width);
                ui.horizontal(|ui|{
                    ui.label(bold("Choose a camera",19.));
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                        refresh=w::hand(ui.add_enabled(self.scan.is_none(),eg::Button::new("Refresh"))).clicked();
                    });
                });
                ui.add(eg::Label::new(eg::RichText::new(format!("Share with {room}")).color(p.secondary)).truncate());
                if self.scan.is_some(){
                    ui.label("Looking for cameras…");
                }else if self.devices.is_empty() {
                    ui.label(if sharing {
                        "No cameras available. Check device access or stop sharing to try the default camera."
                    } else {
                        "No named cameras available. You can try your system’s default camera."
                    });
                }else{
                    if sharing{w::dialog::switch(ui,p,&mut self.reveal,"Show camera names");}
                    let height=(ctx.content_rect().height()-297.).clamp(68.,258.);
                    eg::ScrollArea::vertical().id_salt("camera-pick").max_height(height)
                        .auto_shrink([false,true]).show(ui,|ui|{
                        for (index,device) in self.devices.iter().enumerate(){
                            let label=if sharing && !self.reveal {format!("Camera {}",index+1)}else{device.label.clone()};
                            let button=eg::Button::selectable(self.index==index,label).truncate();
                            if w::hand(ui.add_sized([ui.available_width(),32.],button)).clicked(){
                                self.index=index;
                            }
                        }
                    });
                }
                let caption=if sharing{
                    "Your screen is live. The preview will stay hidden. Open the camera and then confirm before anyone can see it."
                }else{
                    "Check your picture privately before sharing it. Your microphone setting stays the same."
                };
                w::dialog::hint(ui,p,caption);
                ui.horizontal(|ui|{
                    cancel=w::hand(ui.button("Cancel")).clicked();
                    ui.with_layout(eg::Layout::right_to_left(eg::Align::Center),|ui|{
                        let next=if sharing{"Open camera"}else{"Preview camera"};
                        open=w::hand(ui.add_enabled(self.scan.is_none() && (!sharing || !self.devices.is_empty()),
                            eg::Button::new(bold(next,14.).color(p.accent)))).clicked();
                    });
                });
            });
        if cancel || panel.should_close() {
            return Pick::Cancel;
        }
        if refresh {
            *self = Self::begin(ctx);
        } else if open && self.scan.is_none() {
            if self.index < self.devices.len() {
                let mut d = self.devices.swap_remove(self.index);
                if sharing && !self.reveal {
                    d.label = format!("Camera {}", self.index + 1);
                }
                return Pick::Open(d);
            }
            if !sharing {
                return Pick::Open(Device {
                    key: None,
                    label: "Default camera".into(),
                });
            }
        }
        Pick::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    struct Selection(Picker, bool, Option<Device>);
    fn menu(a: &mut Selection, ctx: &eg::Context, p: Palette) {
        if a.2.is_none() {
            if let Pick::Open(selected) = a.0.show(ctx, p, "Games", a.1) {
                a.2 = Some(selected);
            }
        }
    }

    #[test]
    fn camera_choice_stays_local_and_uses_the_selected_id() {
        for size in [eg::vec2(520., 480.), eg::vec2(1240., 840.)] {
            for sharing in [false, true] {
                let mut devices: Vec<Device> = vec![];
                for id in [c"first", c"second", c"second"] {
                    // SAFETY: Same stack-owned vector and borrowed strings as a native scan.
                    unsafe {
                        collect(
                            (&raw mut devices).cast(),
                            id.as_ptr(),
                            c"Studio camera".as_ptr(),
                        );
                    }
                }
                assert_eq!(devices.len(), 2);
                let picker = Picker {
                    devices,
                    index: 0,
                    reveal: false,
                    scan: None,
                };
                let mut d = Dialog::new(Selection(picker, sharing, None), size, menu);
                if sharing {
                    assert!(!d.visible("Studio camera"));
                    assert!(d.visible("Camera 2"));
                    d.click("Show camera names");
                }
                assert!(d.visible("Studio camera"));
                d.click("Studio camera · 2");
                assert!(d.item.2.is_none());
                d.click(if sharing {
                    "Open camera"
                } else {
                    "Preview camera"
                });
                assert_eq!(d.item.2.unwrap().key.as_deref(), Some(c"second"));
            }
        }
    }
}
