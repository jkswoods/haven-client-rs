# Haven Native

An independent desktop client for self-hosted Haven. Rust and egui draw the interface in one window. The client connects directly to Haven over HTTPS and Socket.IO. It uses WebRTC and Opus for voice. No Electron, browser or system WebView is required.

**[Download Haven Native 0.0.2-alpha.2](https://github.com/jkswoods/haven-client-rs/releases/tag/v0.0.2-alpha.2)** · [All releases](https://github.com/jkswoods/haven-client-rs/releases)

![Haven Native showing the server sidebar, a channel with a shared photo, emoji and the member list](docs/preview.png)

*Channel view on macOS using a local demonstration server and fictional accounts.*

## Choose a build

| System | File to download |
| --- | --- |
| macOS on Apple silicon | `Haven-Native-macOS-arm64.dmg` or the matching ZIP |
| macOS on Intel | `Haven-Native-macOS-x86_64.dmg` or the matching ZIP |
| Windows x64 | `Haven-Native-Windows-x64.exe` (portable) |
| Linux x86_64 | `Haven-Native-Linux-x86_64.deb` or the matching `.tar.gz` |

The macOS apps are ad hoc signed and lack Apple notarisation. The Windows executable is unsigned. Your OS may warn or block the download. Compare its SHA-256 digest with `SHA256SUMS.txt` on the same release. Linux builds target Ubuntu 24.04 and compatible distributions.

## Get started

1. Enter the HTTPS address of your Haven server and sign in with an existing account. Enter your authenticator code if prompted. The **+** in the left rail adds another server. Click a server icon to switch. Addresses and server labels are saved locally. Sessions and drafts last until you sign out or quit.
2. Open a channel and use **Enter** to send or **Shift+Enter** for a new line. Use the **+** beside the composer to attach a file, or drop a file into the chat. Click a photo to enlarge it. Hover a message to reply or react. Click an avatar for a profile.
3. In **Voice settings**, choose devices, test your mic and speakers, adjust gain and sensitivity, or set up push-to-talk. Choose **Join voice** and allow microphone access when prompted. Push-to-talk uses a key while Haven has focus. Headphones help reduce echo. Direct calls can reveal your IP address to participants. Haven Native honours the server’s relay policy.
4. Open **Soundboard** or press **Alt+Shift+S** while outside a text field. Choose a slice or press **1–8**. **Private preview** plays through your output device. **Play to voice** mixes the clip into your outgoing audio while unmuted in a channel that allows it. **Stop** cuts off the clip.

Use **Ctrl** on Windows and Linux or **⌘** on macOS with **K** to jump, **F** to search, **E** for emoji and **Shift+I** to attach an image from the clipboard. Type `:` for emoji suggestions or `@` for mentions.

## Direct messages

Choose **+** beside Direct Messages or open a profile to start a conversation. Signing in normally unlocks your password-protected key backup. If you use a separate passphrase or an older password, open **Encryption** in the conversation and unlock it there. New accounts must opt in to creating a key. No backup is replaced on a failed unlock.

Haven Native supports encrypted one-to-one messages, replies, edits, attachments and signed messages in existing groups. Open **Encryption** to set up group signing or share a new group key after membership changes. The client remembers key fingerprints per account and server. If a contact’s keys change, verify the displayed information with the person over a trusted channel before accepting it. Messages from before you joined, unavailable backups and messages with unverifiable keys can stay locked.

Private conversations use local search over loaded messages. Public link cards and remote images use Haven’s preview and media services. Private and encrypted conversations do not automatically send pasted links for previews. Server policies can disable these services.

## Updating

Install this build manually once if you have an older preview. Open **Updates** to **Check for updates** or change automatic checks and downloads. Automatic checks contact GitHub at startup and every six hours. Prerelease builds include prereleases by default.

**Install and restart** verifies the signed manifest, version, platform, size and SHA-256 digest, then tests the new executable before replacing the old one. Finish any calls and save drafts before restarting. You’ll need to sign in again. Use a writable app folder on macOS or a portable executable on Windows or Linux. For managed Linux installations, download and install the new package from Releases.

## Themes and plugins

Open **Themes & plugins** for the server catalogue and local imports. The client reads Haven colour and size variables from `.theme.css` files and provides native versions of selected layouts. Styles that depend on web page selectors or CSS animations will look different.

To try a local script, import [ChannelNote.plugin.js](examples/ChannelNote.plugin.js), select **Review**, inspect the source and choose **Enable this version**. Use **Plugin actions → Draft a channel note** in a public channel. Review the draft before sending.

- Scripts run in separate QuickJS processes with execution and memory limits. Enable only scripts you trust. A changed script needs fresh approval. **Safe mode** or the `--safe-mode` launch flag disables extensions.
- The [compatibility API](src/extensions/api.js) exposes account ID and username, public channel metadata, up to 100 recent messages in the selected public channel, selected events, local plugin data, message badges and draft actions. The client keeps approvals and plugin data per server and account. Imported files stay on your device.
- Server-side bots continue to run on Haven. Plugins that require a full browser DOM, unrestricted socket writes, Node.js or direct access to the microphone need adaptation. No game store is included.

## Alpha coverage

Channel chat includes history, search, drafts, typing indicators, pins, a member list, uploads, downloads and image previews. The client caps attachment transfers at 32 MiB. The server can impose smaller limits.

Forums are read-only. Use another Haven client for creating and managing groups, recovery of lost keys, registration, SSO, video, screen sharing and SFU calls. This alpha has no acoustic echo cancellation. The encryption implementation has interoperability tests and has not undergone an independent audit.

We tested against a disposable Haven 4.32.0 server, including two-way Opus audio between native peers and between a native peer and Chromium. Those tests used generated audio on a local network. Hardware microphone quality, internet calls and TURN connectivity still need field testing.

## Build and test

Use stable Rust, a C/C++ toolchain and CMake. On Ubuntu, install `libasound2-dev libssl-dev libwayland-dev libxkbcommon-dev libx11-dev libgl1-mesa-dev pkg-config cmake build-essential`. See the [build workflow](.github/workflows/native.yml) for the platform matrix.

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked
```

The [live tests](src/loopback.rs) are opt-in. Use only a disposable loopback Haven server with no external ICE servers, three disposable accounts in a shared voice-enabled channel, stock extensions, test images, custom emoji and soundboard clips. They create keys and a group, change presence, send and delete messages, upload files and join voice. Set `HAVEN_TEST_PORT`, `HAVEN_TEST_LOGIN`, `HAVEN_TEST_SECOND` and `HAVEN_TEST_THIRD`. The last three values are paths to private login JSON files outside this repository. For the interoperability test, install Node.js and set `HAVEN_E2E_JS` to an absolute trusted path to Haven’s `public/js/e2e.js` beside `e2e-group.js`. Run `cargo test --locked -- --ignored --test-threads=1`. Set `HAVEN_VERIFY_RELEASE` to a published version without its leading v to verify the download for the current platform.

Pushing a `v` tag matching the package version builds and tests four targets. The workflow publishes seven packages, checksums, third-party notices, `updates.json` and its Ed25519 signature together on GitHub Releases. Only the signing step receives the repository secret `HAVEN_RELEASE_SIGNING_KEY`. Forks need their own signing key and public key, and their own release URLs in `src/updates/release.rs`. Prerelease versions are marked as such. A manual workflow run only creates build artifacts.

[AGPL-3.0-only](LICENSE) · [Artwork and font credits](assets/CREDITS.md) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
