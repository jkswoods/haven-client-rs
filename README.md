# Haven Native

An independent desktop client for self-hosted Haven. Rust and egui draw the interface in one window. The client connects directly to Haven over HTTPS and Socket.IO. It uses WebRTC and Opus for voice. No Electron, browser or system WebView is required.

**[Download Haven Native 0.0.2-alpha.1](https://github.com/jkswoods/haven-client-rs/releases/tag/v0.0.2-alpha.1)** · [All releases](https://github.com/jkswoods/haven-client-rs/releases)

The earlier 0.0.1 preview uses a WebView. Choose a **Haven Native** asset for the new client.

## Choose a build

| System | File to download |
| --- | --- |
| macOS on Apple silicon | `Haven-Native-macOS-arm64.dmg` or the matching ZIP |
| macOS on Intel | `Haven-Native-macOS-x86_64.dmg` or the matching ZIP |
| Windows x64 | `Haven-Native-Windows-x64.exe` (portable) |
| Linux x86_64 | `Haven-Native-Linux-x86_64.deb` or the matching `.tar.gz` |

The macOS apps are ad hoc signed and lack Apple notarisation. The Windows executable is unsigned. Your OS may warn or block the download. Compare its SHA-256 digest with `SHA256SUMS.txt` on the same release. Linux builds target Ubuntu 24.04 and compatible distributions.

## Get started

1. Enter your Haven server’s HTTPS address and sign in with an existing account. Enter your authenticator code if prompted. There is no preset server. The client remembers your last address locally and keeps the session token in memory.
2. Select a channel. **Enter** sends the message and **Shift+Enter** adds a line. The **+** next to the composer attaches a file. Use the message menu for replies, reactions, edits and other actions your account can perform.
3. Open **Voice settings** to select input and output devices or start muted. Choose **Join voice** in a voice-enabled channel and allow microphone access when prompted. Use headphones to reduce echo. Direct calls can reveal your IP address to other participants. The client honours the server’s relay policy.
4. Open **Soundboard** or press **Alt+Shift+S** while outside a text field. Choose a slice or press **1–8**. **Private preview** plays through your output device. **Play to voice** mixes the clip into your outgoing audio while unmuted in a channel that allows it. **Stop** cuts off the clip.

## Themes and plugins

Open **Themes & plugins** for the server catalogue and local imports. The client reads Haven colour and size variables from `.theme.css` files and provides native versions of selected layouts. Styles that depend on web page selectors or CSS animations will look different.

To try a local script, import [ChannelNote.plugin.js](examples/ChannelNote.plugin.js), select **Review**, inspect the source and choose **Enable this version**. Use **Plugin actions → Draft a channel note** in a public channel. Review the draft before sending.

- Scripts run in separate QuickJS processes with execution and memory limits. Enable only scripts you trust. A changed script needs fresh approval. **Safe mode** or the `--safe-mode` launch flag disables extensions.
- The [compatibility API](src/extensions/api.js) exposes account ID and username, public channel metadata, up to 100 recent messages in the selected public channel, selected events, local plugin data, message badges and draft actions. The client keeps approvals and plugin data per server and account. Imported files stay on your device.
- Server-side bots continue to run on Haven. Plugins that require a full browser DOM, unrestricted socket writes, Node.js or direct access to the microphone need adaptation. No game store is included.

## Alpha coverage

Channel chat includes history, search, drafts, typing indicators, pins, a member list, uploads, downloads and image previews. The client caps attachment transfers at 32 MiB. The server can impose smaller limits.

Private conversations and forums are read-only. Native end-to-end encryption, registration, SSO, video, screen sharing, SFU calls and acoustic echo cancellation are outstanding. Use a supported client for encrypted conversations.

We tested against a disposable Haven 4.32.0 server, including two-way Opus audio between native peers and between a native peer and Chromium. Those tests used generated audio on a local network. Hardware microphone quality, internet calls and TURN connectivity still need field testing.

## Build and test

Use stable Rust, a C/C++ toolchain and CMake. On Ubuntu, install `libasound2-dev libssl-dev libwayland-dev libxkbcommon-dev libx11-dev libgl1-mesa-dev pkg-config cmake build-essential`. See the [build workflow](.github/workflows/native.yml) for the platform matrix.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked
```

The [live tests](src/loopback.rs) are opt-in. Use only a disposable loopback Haven server with no external ICE servers, two test accounts in a shared voice-enabled channel, stock extensions and soundboard clips. They create, edit and delete messages, upload files and join voice. Set `HAVEN_TEST_PORT`, `HAVEN_TEST_LOGIN` and `HAVEN_TEST_SECOND`. The last two values are paths to private login JSON files outside this repository. Run `cargo test --locked -- --ignored --test-threads=1`.

Pushing a `v` tag matching the package version builds and tests four targets. The workflow publishes the seven packages and checksums together on GitHub Releases. Prerelease versions are marked as such. A manual workflow run only creates build artifacts.

[AGPL-3.0-only](LICENSE) · [Inter font licence](assets/Inter-OFL.txt)
