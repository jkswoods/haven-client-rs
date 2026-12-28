//! Opt-in Windows 11 device check. Two temporary, sibling playback processes
//! use the default output. Only their generated tones may enter this test.
//! Keep this type-checked on development Macs without opening any devices.
use super::*;
use cpal::{
    traits::{DeviceTrait, HostTrait, StreamTrait},
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig,
};
use std::{
    env,
    f32::consts::TAU,
    process::{Child, Command},
    thread,
};

const CONSENT: &str = "HAVEN_TEST_PROCESS_AUDIO";
const PLAYBACK: &str = "HAVEN_TEST_TONE_HZ";
const NAME: &str = "voice::screen::game_audio::device_test::windows_selected_application";

fn output<T: SizedSample + FromSample<f32>>(device: &Device, cfg: StreamConfig, hz: f32) -> Stream {
    let step = TAU * hz / cfg.sample_rate.0 as f32;
    let channels = cfg.channels as usize;
    let mut phase = 0_f32;
    device
        .build_output_stream(
            &cfg,
            move |samples: &mut [T], _| {
                for frame in samples.chunks_exact_mut(channels) {
                    frame.fill(T::from_sample(0.04 * phase.sin()));
                    phase = (phase + step) % TAU;
                }
            },
            |_| eprintln!("Test output interrupted"),
            None,
        )
        .expect("Open default playback device")
}

fn play(hz: f32) {
    assert!(hz == 500. || hz == 1000.);
    let dev = cpal::default_host()
        .default_output_device()
        .expect("Connect a playback device");
    let cfg = dev.default_output_config().unwrap();
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => output::<f32>(&dev, cfg.config(), hz),
        SampleFormat::I16 => output::<i16>(&dev, cfg.config(), hz),
        SampleFormat::I32 => output::<i32>(&dev, cfg.config(), hz),
        _ => panic!("Choose a device with float or 16/32-bit PCM output"),
    };
    stream.play().unwrap();
    thread::sleep(Duration::from_secs(12));
}

struct Player(Child);
impl Player {
    fn new(hz: u32) -> Self {
        let mut child = Command::new(env::current_exe().unwrap());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            child.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        Self(
            child
                .args(["--exact", NAME, "--ignored", "--test-threads=1"])
                .env(PLAYBACK, hz.to_string())
                .spawn()
                .unwrap(),
        )
    }

    fn session(&mut self) -> Application {
        let until = Instant::now() + Duration::from_secs(4);
        while Instant::now() < until {
            assert!(
                self.0.try_wait().unwrap().is_none(),
                "Playback process exited"
            );
            if let Some(app) = list()
                .into_iter()
                .find(|a| a.active && a.pid == self.0.id())
            {
                return app;
            }
            thread::sleep(Duration::from_millis(50));
        }
        panic!("Playback process missing from active Windows audio sessions")
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn level(samples: &[f32], hz: f32) -> f32 {
    let step = TAU * hz / RATE as f32;
    let (mut real, mut imag) = (0., 0.);
    for (i, v) in samples.iter().enumerate() {
        let (s, c) = (step * i as f32).sin_cos();
        real += c * v;
        imag += s * v;
    }
    2. * real.hypot(imag) / samples.len() as f32
}

#[test]
#[ignore = "Windows 11 with a playback device and HAVEN_TEST_PROCESS_AUDIO=1 only"]
fn windows_selected_application() {
    assert!(
        cfg!(windows) && env::var(CONSENT).as_deref() == Ok("1"),
        "Only run on Windows with explicit consent to play the test tones"
    );
    if let Ok(hz) = env::var(PLAYBACK) {
        play(hz.parse().unwrap());
        return;
    }
    let mut chosen = Player::new(1000);
    let mut other = Player::new(500);
    let app = chosen.session();
    assert_ne!(app.pid, other.session().pid);
    let track = Track::default();
    assert!(track.start(app.clone()));
    let mut rx = track.samples().unwrap().subscribe();
    let mut decoder = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let until = Instant::now() + Duration::from_secs(6);
    let mut good = 0;
    while Instant::now() < until && good < 10 {
        assert!(!track.failed(), "WASAPI capture failed");
        let Ok(packet) = rx.try_recv() else {
            thread::sleep(Duration::from_millis(5));
            continue;
        };
        let mut samples = [0.; FRAME];
        decoder
            .decode_float(&packet.data, &mut samples, false)
            .unwrap();
        let source = level(&samples, 1000.);
        if source > 0.001 && source > level(&samples, 500.) * 5. {
            good += 1;
        }
    }
    assert_eq!(
        good, 10,
        "Expected only the selected tone in the encoded audio"
    );
    assert!(matches!(track.signal(), Signal::Active(_)));
    drop(chosen);
    let until = Instant::now() + Duration::from_secs(1);
    while Instant::now() < until && !track.failed() {
        thread::sleep(Duration::from_millis(15));
    }
    assert!(
        track.failed(),
        "The ended process should be reported as audio lost"
    );
    assert!(platform::Input::open(&app).is_none());
    assert!(other.0.try_wait().unwrap().is_none());
}
