# Haven Native

A native Rust desktop client for self-hosted [Haven](https://github.com/ancsemi/Haven). Chat, join calls and share your screen on Windows, macOS and Linux. The interface uses egui and connects directly to your server.

**[Download Haven Native 0.0.2-alpha.17](https://github.com/jkswoods/haven-client-rs/releases/tag/v0.0.2-alpha.17)** · [Update an existing install](docs/setup.md#updating) · [All releases](https://github.com/jkswoods/haven-client-rs/releases) · [Contribute](CONTRIBUTING.md)

![Haven Native showing the server sidebar, a channel with a shared photo, emoji and the member list](docs/preview.png)

*Channel view on macOS using a local demonstration server and fictional accounts.*

## Choose a build

| System | Installer or disk image | Portable or unpacked build |
| --- | --- | --- |
| Windows x64 | [Setup](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-Windows-x64-Setup.exe) | [Portable EXE](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-Windows-x64.exe) |
| Mac with Apple silicon | [Disk image](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-macOS-arm64.dmg) | [ZIP](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-macOS-arm64.zip) |
| Mac with Intel | [Disk image](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-macOS-x86_64.dmg) | [ZIP](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-macOS-x86_64.zip) |
| Linux x86-64 | [Debian package](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-Linux-x86_64.deb) | [Tarball](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/Haven-Native-Linux-x86_64.tar.gz) |

The macOS apps are ad hoc signed and lack Apple notarisation. The Windows builds are unsigned. Your OS may warn or block the download. Compare the file’s SHA-256 digest with the [published checksums](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.17/SHA256SUMS.txt). Linux builds target Ubuntu 24.04 and compatible distributions.

## Get started

Enter your server’s HTTPS address or invitation link and [sign in or join](docs/account.md). Use **+** on the left to add another server. For your first call, open **Settings → Voice & audio**, run [Soundcheck](docs/soundcheck.md) and choose **Join voice** in a channel.

[Installation and updates](docs/setup.md) · [What’s new](docs/setup.md#whats-new) · [Feature coverage and limits](docs/compatibility.md)

## Feature guides

These guides follow the current source. For the published build, see the [alpha.17 release notes](docs/releases/0.0.2-alpha.17.md).

| Area | Guides |
| --- | --- |
| Chat | [Messages, inbox and reminders](docs/chat.md) · [Threads, forums and calendars](docs/discussions.md) · [Direct Messages and encryption](docs/direct-messages.md) · [Shared media and image editing](docs/media.md) |
| Links | [Previews and privacy](docs/links.md) · [Screenshot gallery](docs/link-previews.md) |
| Calls | [Voice, shortcuts and overlays](docs/calls.md) · [Game Mode](docs/calls.md#haven-game-mode) · [Screen sharing and cameras](docs/screen-sharing.md) · [Soundcheck](docs/soundcheck.md) |
| Audio | [Soundboard and voice triggers](docs/soundboard.md) · [Voice changer](docs/voice-changer.md) |
| Account | [Joining, security and recovery](docs/account.md) · [Settings, profiles and notifications](docs/settings.md) · [Themes and plugins](docs/extensions.md) |
| Servers | [Administration and moderation](docs/administration.md) · [Local hosting](docs/hosting.md) |

## Development

[Contribute](CONTRIBUTING.md) · [Add a feature](docs/adding-features.md) · [Build and test](docs/testing.md) · [Performance](docs/performance.md) · [Release guide](docs/releasing.md)

[Report a security vulnerability privately](SECURITY.md) · [AGPL-3.0-only](LICENSE) · [Artwork and font credits](assets/CREDITS.md) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
