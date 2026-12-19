//! WASAPI session volume, distinct from the device's master volume. All COM
//! objects are created, used and released on the same attenuation worker.
use super::sessions::{Mixer, Stream};
use ::windows::{
    core::Interface,
    Win32::{
        Media::Audio::{
            eRender, AudioSessionStateActive, AudioSessionStateExpired, IAudioSessionControl2,
            IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
            DEVICE_STATE_ACTIVE,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
            COINIT_MULTITHREADED,
        },
    },
};
use std::collections::HashMap;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: Paired with the successful initialization in new().
        unsafe { CoUninitialize() }
    }
}
struct Session {
    control: IAudioSessionControl2,
    volume: ISimpleAudioVolume,
}
pub(super) struct Platform {
    sessions: HashMap<String, Session>,
    devices: IMMDeviceEnumerator,
    _apartment: Apartment,
}

impl Platform {
    pub fn new() -> Option<Self> {
        // SAFETY: The dedicated thread owns the apartment, dropped last.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let apartment = Apartment;
            let devices = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            Some(Self {
                devices,
                sessions: HashMap::new(),
                _apartment: apartment,
            })
        }
    }
    fn discover(&mut self) -> Option<()> {
        // SAFETY: Core Audio interfaces stay in this COM apartment. Instance
        // identifiers are copied and released with the allocator that owns them.
        unsafe {
            let outputs = self
                .devices
                .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                .ok()?;
            for i in 0..outputs.GetCount().ok()? {
                let Ok(device) = outputs.Item(i) else {
                    continue;
                };
                let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else {
                    continue;
                };
                let Ok(sessions) = manager.GetSessionEnumerator() else {
                    continue;
                };
                for j in 0..sessions.GetCount().unwrap_or(0) {
                    let Ok(base) = sessions.GetSession(j) else {
                        continue;
                    };
                    let Ok(control) = base.cast::<IAudioSessionControl2>() else {
                        continue;
                    };
                    let Ok(pid) = control.GetProcessId() else {
                        continue;
                    };
                    // Only S_FALSE means this is definitely not a system session.
                    if pid == 0
                        || pid == std::process::id()
                        || control.IsSystemSoundsSession().0 != 1
                    {
                        continue;
                    }
                    let Ok(volume) = base.cast::<ISimpleAudioVolume>() else {
                        continue;
                    };
                    let Ok(raw) = control.GetSessionInstanceIdentifier() else {
                        continue;
                    };
                    if raw.is_null() {
                        continue;
                    }
                    let name = raw.to_string();
                    CoTaskMemFree(Some(raw.0.cast()));
                    if let Ok(name) = name {
                        if !name.is_empty() {
                            self.sessions.insert(name, Session { control, volume });
                        }
                    }
                }
            }
        }
        Some(())
    }
}

impl Mixer for Platform {
    fn streams(&mut self, refresh: bool) -> Option<Vec<Stream>> {
        if refresh {
            self.discover()?;
        }
        let mut output = Vec::new();
        // Keep a paused app around to restore it even if it stopped playing
        // between discovery and release. Retire disconnected endpoints.
        self.sessions.retain(|id, session| {
            // SAFETY: The controls are live references on the owning thread.
            unsafe {
                let Ok(state) = session.control.GetState() else {
                    return false;
                };
                if state == AudioSessionStateExpired {
                    return false;
                }
                let Ok(volume) = session.volume.GetMasterVolume() else {
                    return false;
                };
                let Ok(mute) = session.volume.GetMute() else {
                    return false;
                };
                output.push(Stream {
                    id: id.clone(),
                    active: state == AudioSessionStateActive && !mute.as_bool(),
                    levels: vec![volume],
                });
                true
            }
        });
        Some(output)
    }
    fn write(&self, id: &str, levels: &[f32]) -> Option<Vec<f32>> {
        let volume = &self.sessions.get(id)?.volume;
        let value = levels.first()?.clamp(0., 1.);
        // SAFETY: Valid scalar on a single app session. No event context needed.
        unsafe {
            volume.SetMasterVolume(value, std::ptr::null()).ok()?;
        }
        Some(vec![value])
    }
}
