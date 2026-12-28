//! Cross the same paths as a game shared mid-call from a Haven browser:
//! the official VoiceManager, Socket.IO, real Chrome WebRTC and the
//! native viewer. The separate peer tests control packet and event order.
use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command as Process, Stdio},
};

pub(crate) struct Chrome {
    child: Child,
    commands: Option<ChildStdin>,
    pub events: Receiver<(String, Value)>,
}

impl Chrome {
    pub fn start(scenario: &str) -> Self {
        let mut child = Process::new("node")
            .arg("tests/webrtc.cjs")
            .arg(scenario)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let commands = child.stdin.take();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, events) = mpsc::channel();
        std::thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if tx.send(serde_json::from_str(&line).unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            commands,
            events,
        }
    }

    pub fn send(&mut self, message: Value) {
        writeln!(self.commands.as_mut().unwrap(), "{message}").unwrap();
    }

    pub fn running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        // Closing stdin stops the browser and removes the temporary profile,
        // including on failure. Do not mask the original assertion.
        drop(self.commands.take());
        let status = self.child.wait();
        if !std::thread::panicking() {
            assert!(status.unwrap().success());
        }
    }
}

pub(crate) fn check_game_frame(image: &crate::eg::ColorImage) {
    // Chrome adapts the delivered resolution to bandwidth and CPU load.
    assert!(image.size[0] >= 320 && image.size[1] >= 180);
    // A moving white stripe crosses the green/teal game. Sample the
    // whole frame so a black surface or the red camera cannot pass.
    let samples = image.pixels.iter().step_by(997);
    let count = samples.len();
    let green = samples.filter(|p| p.g() > 60 && p.g() > p.r()).count();
    assert!(green * 4 > count * 3, "Chrome showed the wrong picture");
}

fn join_browser(relay: bool) -> (Chrome, i64) {
    if relay {
        assert_eq!(
            std::env::var("HAVEN_TEST_EPHEMERAL_SERVER").as_deref(),
            Ok("1")
        );
        assert_eq!(std::env::var("HAVEN_TEST_RELAY").as_deref(), Ok("1"));
    }
    let port = std::env::var("HAVEN_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let host = format!("http://127.0.0.1:{port}");
    let auth = account(&host, "HAVEN_TEST_SECOND");
    let token = auth["token"].as_str().unwrap();
    let author = auth["user"]["id"].as_i64().unwrap();
    assert_eq!(
        get_json(&host, "/api/ice-servers", Some(token)).unwrap()["iceServers"],
        json!([])
    );
    let mut browser = Chrome::start("haven");
    browser.send(json!(["login", {"token":token, "id":author, "relay":relay}]));
    let (event, body) = browser
        .events
        .recv_timeout(Duration::from_secs(30))
        .expect("Chrome did not join");
    assert_eq!(event, "joined", "Browser join failed: {body}");
    (browser, author)
}

#[test]
#[ignore = "needs a disposable local Haven server, Chrome, Node and three synthetic accounts"]
fn mixed_call_recovers_a_missing_browser_answer() {
    reserve_sockets(3);
    let (mut browser, author) = join_browser(false);
    let mut first = Endpoint::join("HAVEN_TEST_LOGIN");
    let start = Instant::now();
    while first.voice.snapshot().audible < 8 {
        first.poll();
        assert!(browser.running() && start.elapsed() < Duration::from_secs(15));
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut third = Endpoint::join("HAVEN_TEST_THIRD");
    let mut dropped = false;
    let mut partial = false;
    let mut checking = false;
    let start = Instant::now();
    loop {
        first.poll();
        third.poll_if(|event, body| {
            if !dropped && event == "voice-answer" && body["from"]["id"] == author {
                dropped = true;
                return false;
            }
            true
        });
        let a = first.voice.snapshot();
        let b = third.voice.snapshot();
        partial |= dropped && b.last_sound.len() == 1 && !b.last_sound.contains_key(&author);
        if !checking
            && [&a, &b].iter().all(|s| {
                s.last_sound.len() == 2
                    && s.last_sound
                        .values()
                        .all(|sound| sound.at.elapsed() < Duration::from_secs(1))
            })
        {
            browser.send(json!(["check-two-mics", {}]));
            checking = true;
        }
        if let Ok((name, body)) = browser.events.try_recv() {
            assert_eq!(name, "two-mics", "Browser audio check failed: {body}");
            assert!(dropped && partial && checking);
            break;
        }
        assert!(
            browser.running() && start.elapsed() < Duration::from_secs(24),
            "Mixed call failed, dropped={dropped} partial={partial} links={:?} / {:?}",
            a.links,
            b.links
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
#[ignore = "needs a disposable local Haven server, Chrome, Node and two synthetic accounts"]
fn haven_browser_shares_after_native_joins() {
    browser_publisher(false);
}

#[test]
#[ignore = "requires dev.py fixture browser-relay and the matching local Haven media engine"]
fn relay_browser_shares_to_native() {
    browser_publisher(true);
}

fn browser_publisher(relay: bool) {
    reserve_sockets(2);
    let (mut browser, author) = join_browser(relay);

    let ctx = crate::eg::Context::default();
    let mut guest = Endpoint::join_with_relay("HAVEN_TEST_LOGIN", relay);
    let started = Instant::now();
    let wait = |browser: &mut Chrome,
                step: &str,
                guest: &mut Endpoint,
                predicate: &mut dyn FnMut(&Endpoint) -> bool| {
        while !predicate(guest) {
            if let Ok((name, body)) = browser.events.try_recv() {
                panic!("Browser event at {step}: {name} {body}");
            }
            guest.poll();
            guest.voice.screen.poll(&ctx, true);
            assert!(
                browser.running() && started.elapsed() < Duration::from_secs(42),
                "Timed out at {step}, links {:?}, video {:?}",
                guest.voice.snapshot().links,
                guest.voice.screen.video_error()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait(&mut browser, "voice", &mut guest, &mut |g| {
        g.voice.snapshot().audible >= 8
    });
    check_transport(&guest, relay);
    guest
        .voice
        .audio
        .check_browser_audio("before watching", false);
    let before = guest.voice.snapshot().audible;
    browser.send(json!(["share", {}]));
    wait(&mut browser, "announcement", &mut guest, &mut |g| {
        !g.voice.screen.remote.is_empty()
    });
    assert!(guest.voice.screen.remote.contains_key(&author));
    guest.voice.screen.watch(author, &ctx);
    // Keep decoding as Chrome scales the picture up. The actual ramp
    // depends on its bandwidth estimate and the machine under test.
    let watch_start = Instant::now();
    let mut resolution = [0; 2];
    let mut changed_at = 0;
    let mut last_frame = 0;
    wait(&mut browser, "watch", &mut guest, &mut |g| {
        let Some((count, picture)) = g.voice.screen.latest() else {
            return false;
        };
        if count == last_frame {
            return false;
        }
        last_frame = count;
        if resolution != picture.size {
            check_game_frame(&picture);
            resolution = picture.size;
            changed_at = count;
            println!("Decoded frame {count} at {resolution:?}");
        }
        count >= 25
            && count >= changed_at + 10
            && (resolution == [1280, 720] || watch_start.elapsed() >= Duration::from_secs(26))
    });
    let (count, picture) = guest.voice.screen.latest().unwrap();
    check_game_frame(&picture);
    assert!(guest.voice.snapshot().audible > before + 4);
    guest
        .voice
        .audio
        .check_browser_audio("while watching", true);
    println!(
        "Haven browser delivered {count} frames at {:?} with continuous audio",
        picture.size
    );
    guest.voice.screen.unwatch();
    browser.send(json!(["stop", {}]));
    wait(&mut browser, "stop", &mut guest, &mut |g| {
        g.voice.screen.remote.is_empty()
    });
    assert!(guest.voice.screen.watching().is_none() && guest.voice.screen.latest().is_none());
    guest
        .voice
        .audio
        .check_browser_audio("after watching", false);
}

#[test]
#[ignore = "needs a disposable local Haven server, Chrome, Node and two synthetic accounts"]
fn haven_browser_watches_native_game_and_camera() {
    native_publisher(false, false);
}

#[test]
#[ignore = "needs a disposable local Haven server, Chrome, Node and two synthetic accounts"]
fn haven_browser_joins_two_live_native_feeds() {
    native_publisher(true, false);
}

#[test]
#[ignore = "requires dev.py fixture browser-relay and the matching local Haven media engine"]
fn relay_browser_watches_native_game_and_camera() {
    native_publisher(false, true);
}

#[test]
#[ignore = "requires dev.py fixture browser-relay and the matching local Haven media engine"]
fn relay_browser_joins_live_native_feeds() {
    native_publisher(true, true);
}

fn check_transport(endpoint: &Endpoint, relay: bool) {
    let state = endpoint.voice.snapshot();
    assert_eq!(state.server_relay, relay);
    if relay {
        assert_eq!(state.forwarded.len(), 1, "Expected one relayed participant");
        assert!(
            state.links.keys().all(|id| state.forwarded.contains(id)),
            "Unexpected direct caller"
        );
    }
}

fn native_publisher(late: bool, relay: bool) {
    reserve_sockets(2);
    let mut early = (!late).then(|| join_browser(relay).0);
    let ctx = crate::eg::Context::default();
    let mut host = Endpoint::join_with_relay("HAVEN_TEST_LOGIN", relay);
    let mut tick = |host: &mut Endpoint, phase: &str| {
        host.poll();
        host.voice.screen.poll(&ctx, true);
        assert!(
            host.voice.screen.message.is_none(),
            "{phase}: {:?}",
            host.voice.screen.message
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    fn wait_for(
        browser: &mut Chrome,
        host: &mut Endpoint,
        phase: &str,
        tick: &mut dyn FnMut(&mut Endpoint, &str),
    ) {
        let before = host.voice.snapshot().audible;
        browser.send(json!([phase, {}]));
        let start = Instant::now();
        loop {
            tick(host, phase);
            if let Ok((event, body)) = browser.events.try_recv() {
                assert_eq!(event, phase, "Chrome {phase}: {body}");
                break;
            }
            assert!(
                browser.running() && start.elapsed() < Duration::from_secs(16),
                "Chrome did not confirm {phase}"
            );
        }
        assert!(
            host.voice.snapshot().audible > before,
            "Native lost the browser mic during {phase}"
        );
    }
    let start = Instant::now();
    while !host.voice.joined() || (!late && host.voice.snapshot().audible < 10) {
        tick(&mut host, "voice");
        assert!(start.elapsed() < Duration::from_secs(15));
    }
    // Send both game tracks over the existing mic connection and check that
    // Haven's stock web client classifies them as a single share.
    fn start_share(host: &mut Endpoint, tick: &mut dyn FnMut(&mut Endpoint, &str)) {
        let start = Instant::now();
        host.voice.screen.synthetic_with_sound();
        while host.voice.screen.preview().is_none() {
            tick(host, "screen preview");
            assert!(start.elapsed() < Duration::from_secs(5));
        }
        host.voice.screen.confirm();
        while !host.voice.screen.live() {
            tick(host, "game confirmed");
            assert!(start.elapsed() < Duration::from_secs(10));
        }
    }
    start_share(&mut host, &mut tick);
    if let Some(browser) = early.as_mut() {
        wait_for(browser, &mut host, "check-game", &mut tick);
        // Silence game audio without touching the microphone, then lose and
        // replace the source. Neither action should require a new Watch.
        host.voice.screen.test_mute_game(true);
        wait_for(browser, &mut host, "check-muted-game", &mut tick);
        host.voice.screen.test_mute_game(false);
        wait_for(browser, &mut host, "check-game", &mut tick);
        host.voice.screen.test_switch_game(false);
        wait_for(browser, &mut host, "check-muted-game", &mut tick);
        host.voice.screen.test_switch_game(true);
        wait_for(browser, &mut host, "check-game", &mut tick);
        host.voice.mute(true);
        wait_for(browser, &mut host, "check-muted-mic", &mut tick);
        host.voice.mute(false);
        wait_for(browser, &mut host, "check-game", &mut tick);
        host.voice.screen.test_review_window();
        wait_for(browser, &mut host, "check-paused", &mut tick);
        host.voice.screen.test_accept_window();
        wait_for(browser, &mut host, "check-switched", &mut tick);
    }
    let start = Instant::now();
    while !host.voice.screen.synthetic_camera() {
        tick(&mut host, "camera preview");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    let mut browser = early.unwrap_or_else(|| join_browser(relay).0);
    wait_for(&mut browser, &mut host, "check-both", &mut tick);
    check_transport(&host, relay);
    if late {
        host.voice.screen.stop_camera();
        wait_for(&mut browser, &mut host, "check-game", &mut tick);
        host.voice.screen.stop();
    } else {
        host.voice.screen.stop();
        wait_for(&mut browser, &mut host, "check-camera", &mut tick);
        host.voice.screen.stop_camera();
    }
    wait_for(&mut browser, &mut host, "check-voice", &mut tick);
    // Reuse the call with a new share ID. The viewer must get a new
    // playable element even if Chrome keeps a transceiver from last time.
    start_share(&mut host, &mut tick);
    wait_for(&mut browser, &mut host, "check-game", &mut tick);
    host.voice.screen.stop();
    wait_for(&mut browser, &mut host, "check-voice", &mut tick);
}
