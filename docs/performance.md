# Native client performance

## Message delivery, screen sharing and audio

On a quiet connection, the median delay from queueing a command to the local server reading it fell from **46.55 ms to 0.12 ms**. The 95th percentile fell from 88.98 ms to 0.16 ms. A queued command now wakes the connection immediately. Previously, it could wait for a 90 ms read timeout. The [command benchmark](../src/protocol/bench.rs) measures local dispatch over a loopback WebSocket. Internet transit and server processing add their own delays.

### Sharing a desktop

| Output and scene | Before per input frame | After per input frame | Change |
| --- | ---: | ---: | ---: |
| 720p, still | 19.63 ms | 1.42 ms | 92.8% less |
| 1080p, still | 44.60 ms | 3.09 ms | 93.1% less |
| 720p, a few rows change | 25.63 ms | 17.65 ms | 31.1% less |
| 1080p, a few rows change | 56.41 ms | 38.39 ms | 31.9% less |
| 720p, every row changes | 23.38 ms | 20.64 ms | 11.7% less |
| 1080p, every row changes | 51.18 ms | 45.94 ms | 10.2% less |

Across eight seconds at 15 input frames per second, an unchanged desktop sent **8 frames instead of 120**. All four moving scenes still sent 120 frames. A new peer or a keyframe request prompts a fresh frame. The sender compares pixels, updates only affected rows when possible and keeps pending edits across rate limits. Resizing in strips reduces temporary memory. If the input and output rows cannot line up exactly, the sender processes the whole image. Times for a still desktop include the one-second refresh.

The [share benchmark](../src/voice/screen/capture/bench.rs) resizes 1920 × 1080 to 720p or 2560 × 1440 to 1080p. A 32-pixel strip moves horizontally or vertically over a simple background. The measurements include comparison, scaling, colour conversion and VP8 encoding. They exclude the operating system's capture cost and network delivery. A game with complex motion may take longer.

#### Narrow changes on tall screens

The sender now [compares the sides of changed rows](../src/voice/screen/frame/patch.rs) too. When only a narrow area changes, it converts that rectangle and keeps the rest of the picture. It combines changes across skipped frames. Wide motion, awkward scale ratios or a change of source still use the full width.

In a separate **debug-build** run of the share benchmark on macOS, the median for a moving 32-pixel vertical strip fell from 325 to 36 ms at 720p and from 707 to 72 ms at 1080p. Both runs sent 120 moving frames per scene and 8 still frames. These timings compare the same test build settings before and after the change. The synthetic test advances its own clock and measures CPU work per input frame. It does not measure live game frame rates.

### Voice and soundboard

| Operation | Before | After | Change |
| --- | ---: | ---: | ---: |
| Process a 20 ms speech block alone | 663 µs | 212 µs | 68.0% less |
| Process a 20 ms block muted and alone | 234 µs | &lt;1 µs | >99.9% less |
| Process and encode speech with a listener | 669 µs | 655 µs | 2.1% less |
| Queue 20 ms of mono 48 kHz microphone input | 7.04 µs | &lt;1 µs | 91.3% less |
| Queue 20 ms of stereo 48 kHz microphone input | 7.35 µs | &lt;1 µs | 87.2% less |
| Hand a cached 30-second clip to the mixer | 298 µs | &lt;1 µs | >99.9% less |
| Mix a 20 ms block from that clip | 2.92 µs | 1.47 µs | 49.6% less |
| Draw a 30-second waveform | 75.71 µs | 66.92 µs | 11.6% less |
| Draw a 5-minute waveform | 127.50 µs | 67.83 µs | 46.8% less |

- [Voice processing](../src/voice/bench.rs) still runs local controls, metering and effects when nobody is listening. It skips encoding until a WebRTC sender subscribes. With a listener, mean processing time improved in five of eight pairs, with a 2.1% difference overall. The [input benchmark](../src/voice/audio/bench.rs) measures conversion and queueing separately.
- [Cached playback](../src/sounds/deck/bench.rs) shares the recording between the cache, editor, local monitor and outgoing call. Each playback keeps its own position and settings. A 30-second recording at 48 kHz would otherwise need a 5.5 MiB copy on each start. The handoff time excludes download, decoding and the wait for the next audio callback. Values below one microsecond should be treated as approximate.
- The [waveform test](../src/sounds/editor/bench.rs) includes layout and tessellation with a moving playhead. Dragging a selection can reuse the waveform peaks. Zooming or changing the number of columns recomputes them.

In eight separate pairs of the cached playback test, median peak resident memory fell from **30.3 MiB to 19.2 MiB**. For all six real-time benchmarks run together, the median fell from 192.9 MiB to 182.1 MiB. The process executed 40.7% fewer instructions for this specific workload. Peak resident memory was lower in seven of the eight full-suite pairs. These measurements describe the benchmark processes. They exclude a running desktop window, GPU memory and actual audio devices.

### Reproduce the real-time measurements

The baseline includes the busy room changes below. Both builds used the same lockfile and fixtures on an Apple M1 running macOS 27.3 with Rust 1.100.1. The test executables ran in alternating order for eight pairs. The tables show the median of the per-run means to include occasional expensive frames. Command latency uses the median of the per-run medians and 95th percentiles. Percentages use values before display rounding.

The workflow uses optimisation level 2 and 16 code generation units by default. The revised build uses level 3 and one code generation unit for the VP8 encoder and microphone denoiser. Run on a quiet machine with localhost sockets enabled. No account, external server or physical devices are required.

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=2 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo test --locked --release bench_realtime -- --ignored --test-threads=1 --nocapture
```

To isolate process memory on macOS, build the tests with the same settings and `--no-run`, then run the resulting test executable directly.

```sh
/usr/bin/time -l "$TEST_BINARY" bench_realtime_board --ignored --test-threads=1
/usr/bin/time -l "$TEST_BINARY" bench_realtime --ignored --test-threads=1
```

## Busy rooms in the native client

The biggest improvement was in rooms with long sidebars. With 1,200 channels, the median CPU time to prepare a frame fell from 2.64 ms to 0.57 ms. A reaction update now costs about as much as drawing an unchanged room.

| Scenario | Median before | Median after | Less time | 95th percentile before | 95th percentile after |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1,200 channels | 2.641 ms | 0.566 ms | 78.6% | 3.053 ms | 0.653 ms |
| Channel finder open on the same server | 1.614 ms | 0.480 ms | 70.3% | 1.825 ms | 0.532 ms |
| Reaction on every frame | 1.113 ms | 0.467 ms | 58.0% | 1.304 ms | 0.520 ms |
| Formatted messages | 0.693 ms | 0.442 ms | 36.2% | 0.774 ms | 0.493 ms |
| Unchanged room | 0.558 ms | 0.462 ms | 17.2% | 0.625 ms | 0.514 ms |
| Scrolling | 0.680 ms | 0.580 ms | 14.8% | 0.800 ms | 0.700 ms |

These figures come from ten paired runs on an Apple M1 running macOS 27.3 and Rust 1.100.1. The baseline was the local development build after the animation changes, before this performance pass. Both builds used the same dependencies, fixture and release settings. The order alternated between pairs. Each time column reports the median of the ten corresponding run statistics. Percentages use the values before display rounding.

Across the complete suite of three chat benchmarks, median peak resident memory fell from **106.7 MiB to 89.6 MiB**. This is the test process measured with macOS `/usr/bin/time -l`. An installed client has additional costs for the graphics window, active servers, media and calls.

### Reproduce the busy room measurements

The [busy room benchmark](../src/messages/bench.rs) runs the session update, chat layout and tessellation with 1,500 generated messages at 1180 × 820. It waits for colour emoji to load and checks that the room draws real message text. Each scenario warms up for 32 frames and measures the next 240. GPU presentation, network delays and voice devices are outside the measurement.

The ordinary room has 24 channels. The reaction case alternates between one and two reactions on the latest message using a server event every frame. The large sidebar has 1,200 channels in 100 categories and 400 voice roster rows. The filtered case keeps `ROOM 1` in the channel finder on that server. It measures reading with results open, excluding the initial search. Scrolling uses wheel events. The formatted text case mixes Unicode emoji, shortcodes, mentions, bold and italic text.

To run the same fixture with the release workflow's optimisation settings, use a quiet machine and run one build at a time. No account or server is required.

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=2 CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 \
  cargo test --locked --release messages::bench::bench_busy_room -- --ignored --test-threads=1 --nocapture
```

For the memory test, build with the same settings and `cargo test --locked --release --no-run`. Run the resulting test executable directly so Cargo and the compiler are excluded.

```sh
/usr/bin/time -l "$TEST_BINARY" messages::bench:: --ignored --test-threads=1 --nocapture
```

## Earlier measurements from alpha.5 and alpha.6

In a room with 1,500 messages and 1,500 members, the median time to prepare a frame fell from about 11.1 ms to 5.6 ms. The same room with 30 members took about 5.6 ms in the preview.

These are local measurements on one Apple silicon Mac with unoptimised Rust test builds. Each cell shows the two runs’ medians in milliseconds. The baseline uses the alpha.5 code at `46263f5` with the same benchmark fixtures added. Times include CPU layout and tessellation for the chat tests. They exclude GPU presentation, network traffic and actual audio devices.

| Task | Alpha.5 | Alpha.6 preview |
| --- | ---: | ---: |
| Full room, 1,500 members | 11.11 / 11.06 | 5.66 / 5.58 |
| Full room, 30 members | 5.89 / 5.64 | 5.68 / 5.59 |
| Scroll the feed, 1,500 messages | 3.74 / 3.57 | 2.25 / 2.27 |
| Mix 20 ms of audio from 2 people | 0.0423 / 0.0424 | 0.0276 / 0.0276 |
| Mix 20 ms of audio from 12 people | 0.1417 / 0.1417 | 0.1058 / 0.1058 |

### Reproduce the earlier measurements

Run this twice on the same machine without other builds running. The tests use generated messages, members and audio. They need no Haven account.

```sh
cargo test --locked bench_ -- --ignored --test-threads=1 --nocapture
```

- [Room and feed](../src/messages/bench.rs) use the default theme. The room test measures 40 frames after six warm-up frames at 1260 × 850. The feed test measures 11 scrolling frames at 765 × 720, with separate cold-start timings.
- [Mixer](../src/voice/audio.rs) queues a 48 kHz signal from each peer and renders stereo output 300 times after ten warm-up blocks. It measures the default mix, with automatic balancing off.

## Work that happens less often

- A reaction or poll vote updates the message in each open view. Visible rows still measure changes in height, including the first or last reaction. The rest of the history keeps its layout.
- The sidebar reuses the grouped results until the filter or channel list changes. Unread totals refresh after new messages, marking a channel read or replacing the channel list.
- The text parser reuses formatting ranges across consecutive frames in a session. The cache stores no message bodies. A room or server change clears it. External links still go through validation on each draw.
- Only visible typing indicators schedule a redraw when the earliest name expires. A server in the background can expire names during its normal update.
- Offscreen GIFs and stickers can prefetch without running animation timers. The sign-in illustration loads in the background on demand and is released when neither sign-in nor the overlay preview needs it.
- The room indexes members once per roster change and lays out only visible rows. It reuses message measurements when possible.
- In the idle room test, the next scheduled repaint moved from about 2 seconds to 10 seconds. Incoming events can wake the UI immediately. Calls, typing and active uploads have shorter refresh intervals. The test measures scheduling only.
- After a minute on another server, the image cache target for the inactive server falls from 80 MiB to 12 MiB of RGBA pixels. The cache evicts older frames first. The budget excludes other app memory and graphics driver overhead.
- Plugins with no pending timer wait for work. Mouse and modifier-only soundboard bindings check the selected input every 10 ms while available. A change wakes the window. The interval excludes operating system and display latency.
