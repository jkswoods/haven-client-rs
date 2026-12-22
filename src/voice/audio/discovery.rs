//! Device discovery only. Streams and their callbacks stay on their existing
//! audio threads, and a missing selection never falls back to another mic.
use cpal::{
    traits::{DeviceTrait, HostTrait},
    Device,
};

fn lookup(input: bool, name: &str) -> Option<Device> {
    let host = cpal::default_host();
    if name.is_empty() {
        return if input {
            host.default_input_device()
        } else {
            host.default_output_device()
        };
    }
    let mut devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    }
    .ok()?;
    devices.find(|d| d.name().as_deref() == Ok(name))
}

fn list(input: bool) -> Vec<String> {
    let host = cpal::default_host();
    let devices = if input {
        host.input_devices()
    } else {
        host.output_devices()
    };
    devices
        .into_iter()
        .flatten()
        .filter_map(|d| d.name().ok())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn names(input: bool) -> Vec<String> {
    #[cfg(windows)]
    return owner::query(move || list(input)).unwrap_or_default();
    #[cfg(not(windows))]
    list(input)
}

fn select<T: Send + 'static>(input: bool, name: &str, read: fn(Device) -> Option<T>) -> Option<T> {
    #[cfg(windows)]
    {
        let name = name.to_owned();
        owner::query(move || lookup(input, &name).and_then(read))?
    }
    #[cfg(not(windows))]
    lookup(input, name).and_then(read)
}

pub(in crate::voice) fn device(input: bool, name: &str) -> Option<Device> {
    select(input, name, Some)
}

pub(in crate::voice) fn resolve(input: bool, name: &str) -> Option<(String, Device)> {
    select(input, name, |dev| {
        let actual = dev.name().ok().filter(|s| !s.is_empty())?;
        Some((actual, dev))
    })
}

// CPAL 0.16 caches the WASAPI enumerator in the first caller's COM apartment
// (RustAudio/cpal#1302). Let one lazy, process-lifetime thread own all queries,
// even when the first caller is a short-lived notification or Soundcheck.
#[cfg(any(windows, test))]
mod owner {
    use std::{
        panic::{catch_unwind, AssertUnwindSafe},
        sync::{mpsc, OnceLock},
        thread,
        time::{Duration, Instant},
    };

    type Query = Box<dyn FnOnce() + Send>;
    static OWNER: OnceLock<Option<mpsc::SyncSender<Query>>> = OnceLock::new();
    const LIMIT: Duration = Duration::from_secs(2);

    fn start() -> Option<mpsc::SyncSender<Query>> {
        let (tx, rx) = mpsc::sync_channel::<Query>(16);
        thread::Builder::new()
            .name("audio discovery".into())
            .spawn(move || {
                for query in rx {
                    // A driver can fail while reading a disappearing endpoint.
                    // Keep the owning apartment alive for subsequent requests.
                    let _ = catch_unwind(AssertUnwindSafe(query));
                }
            })
            .ok()?;
        Some(tx)
    }

    pub(super) fn query<T: Send + 'static>(read: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let owner = OWNER.get_or_init(start).as_ref()?;
        let (reply, result) = mpsc::sync_channel(1);
        let queued = Instant::now();
        owner
            .try_send(Box::new(move || {
                if queued.elapsed() < LIMIT {
                    let _ = reply.send(read());
                }
            }))
            .ok()?;
        result.recv_timeout(LIMIT).ok()
    }

    #[test]
    fn discovery_survives_the_first_caller_and_serializes_other_callers() {
        let caller = || {
            thread::spawn(|| {
                let id = query(|| thread::current().id()).unwrap();
                assert_ne!(id, thread::current().id());
                id
            })
        };
        let first = caller().join().unwrap();
        let others = (0..4).map(|_| caller()).collect::<Vec<_>>();
        for handle in others {
            assert_eq!(handle.join().unwrap(), first);
        }
    }
}

#[cfg(all(windows, test))]
#[test]
fn settings_and_call_device_lookups_outlive_the_opening_thread() {
    // Use the real Windows backend without opening streams or requiring
    // a hardware device on the runner. Never print endpoint names.
    for _ in 0..3 {
        std::thread::spawn(|| {
            for input in [true, false] {
                let _ = names(input);
                let _ = resolve(input, "");
                assert!(device(input, "\0missing").is_none());
            }
            assert_eq!(owner::query(|| true), Some(true));
        })
        .join()
        .unwrap();
    }
}
