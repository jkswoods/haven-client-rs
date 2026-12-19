# Native client performance

In a room with 1,500 messages and 1,500 members, the median time to prepare a frame fell from about 11.1 ms to 5.6 ms. The same room with 30 members took about 5.6 ms in the preview.

These are local measurements on one Apple silicon Mac with unoptimised Rust test builds. Each cell shows the two runs’ medians in milliseconds. The baseline uses the alpha.5 code at `46263f5` with the same benchmark fixtures added. Times include CPU layout and tessellation for the chat tests. They exclude GPU presentation, network traffic and actual audio devices.

| Task | Alpha.5 | Alpha.6 preview |
| --- | ---: | ---: |
| Full room, 1,500 members | 11.11 / 11.06 | 5.66 / 5.58 |
| Full room, 30 members | 5.89 / 5.64 | 5.68 / 5.59 |
| Scroll the feed, 1,500 messages | 3.74 / 3.57 | 2.25 / 2.27 |
| Mix 20 ms of audio from 2 people | 0.0423 / 0.0424 | 0.0276 / 0.0276 |
| Mix 20 ms of audio from 12 people | 0.1417 / 0.1417 | 0.1058 / 0.1058 |

## Reproduce the measurements

Run this twice on the same machine without other builds running. The tests use generated messages, members and audio. They need no Haven account.

```sh
cargo test --locked bench_ -- --ignored --test-threads=1 --nocapture
```

- [Room and feed](../src/messages/bench.rs) use the default theme. The room test measures 40 frames after six warm-up frames at 1260 × 850. The feed test measures 11 scrolling frames at 765 × 720, with separate cold-start timings.
- [Mixer](../src/voice/audio.rs) queues a 48 kHz signal from each peer and renders stereo output 300 times after ten warm-up blocks. It measures the default mix, with automatic balancing off.

## Work that happens less often

- The room indexes members once per roster change and lays out only visible rows. It reuses message measurements when possible.
- In the idle room test, the next scheduled repaint moved from about 2 seconds to 10 seconds. Incoming events can wake the UI immediately. Calls, typing and active uploads have shorter refresh intervals. The test measures scheduling only.
- After a minute on another server, the image cache target for the inactive server falls from 80 MiB to 12 MiB of RGBA pixels. The cache evicts older frames first. The budget excludes other app memory and graphics driver overhead.
- Plugins with no pending timer wait for work. Mouse and modifier-only soundboard bindings check the selected input every 10 ms while available. A change wakes the window. The interval excludes operating system and display latency.
