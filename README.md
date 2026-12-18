# Haven Client

An independent Rust desktop client for [Haven](https://github.com/ancsemi/Haven). Connect to a self-hosted server, keep several communities open at once and use the plugins and themes that each one provides.

![Haven Client opening to an empty connection manager with an illustrated lighthouse](docs/connect.png)

## Install

Get the preview for your platform from [GitHub Releases](https://github.com/jkswoods/haven-client-rs/releases). On Windows use the setup executable or MSI. On macOS open the DMG and drag Haven Client into Applications. On Linux install the Debian package with your package manager or make the AppImage executable and launch it. These early builds have no verified publisher identity. Check the SHA-256 digest and review the [release notes](docs/NOTES.md) before installing.

## Connect

1. Open **Haven Client**. Paste your Haven address or invite into **Server address**. A bare hostname uses HTTPS. Use the final address that serves Haven at the root of the site.
2. Leave **Remember this server** checked to keep the login and local keys in a dedicated webview profile. Uncheck it for a temporary session.
3. Choose **Connect**. Verify the address, then sign in on the server’s own page. Nothing needs to be configured in the source code.
4. Use **+** for another connection. Use **…** beside a server to rename it locally, close its session, open in safe mode or forget it.

**Back up encryption keys using Haven’s own controls before changing clients, ending a temporary session or forgetting a server.** This client starts with fresh profiles. It cannot recover keys stored only in another browser or desktop app.

## What runs where

Rust and [Tauri 2](https://v2.tauri.app/) handle windows, connections, storage, menus, the tray, global shortcuts, notifications and download prompts. A small local HTML, CSS and JavaScript interface manages connections. The app uses the system webview and ships without Electron, a bundled browser or a Node runtime.

After checking `/api/health`, the client opens the server’s `/app.html` in its own window. Haven supplies sign-in, chat, channels, DMs, files, moderation, calls, themes and the plugin loader. This keeps those features aligned with the selected server. The client requires a reachable Haven installation. It has no offline message database.

### Plugins and recovery

Install or enable plugins through the normal Haven controls with the permissions your server requires. A web plugin runs in that server’s page under your signed-in identity. Trust the server and its installed code accordingly. There is no separate plugin download step or native-code plugin loader in this release.

If a theme or plugin breaks the page, go to **… → Open in safe mode**. On compatible servers this asks Haven to skip plugins and themes. Disable the problematic extension, then choose **Return to normal mode**. Safe mode relies on the server cooperating.

### Desktop controls

| Action | macOS | Windows and Linux |
| --- | --- | --- |
| Manage servers | ⌘ Shift H | Ctrl Shift H |
| Show last active server | ⌘ Shift L | Ctrl Shift L |
| Settings | ⌘ , | Ctrl , |
| Reload active window | ⌘ R | Ctrl R |

**Settings** can enable login startup, reopening the most recently saved server, closing to the tray, unread badges, notifications and message previews. All start off. Closing to the tray keeps sessions and calls alive. Use **Close session** to disconnect or **Quit Haven Client** to exit.

The **Voice** menu controls the last active server. Optional global shortcuts default to Ctrl Alt M for mute, Ctrl Alt D for deafen and Ctrl Alt H to show that server. Under **Customize shortcuts**, configure push to talk or push to mute with a hold key, initially Ctrl Alt Space. For push to talk, enable **Always join muted** in Haven first. A 90-second timeout ends a talk hold. Check the microphone indicator before relying on shortcuts, especially with older servers or desktops that reserve keys.

### Optional local server

If you already run Haven, just connect to its address. **Settings → Local server** can also start a separate trusted Haven installation on this computer. This optional feature requires a compatible Node.js runtime on the system and a clean server folder with its dependencies installed. Pick the folder that contains `server.js`, review the path and confirm. The client asks the process to bind to loopback and stores its data under `local-server` in the application data directory. Use **Stop server** or quit to stop the child process. The data remains for next time.

## Platform support

| Target | Requirements |
| --- | --- |
| macOS | macOS 14 or later, Apple Silicon or Intel, system WebKit |
| Windows | x64 Windows 10 or 11 with the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) |
| Linux | x86-64 with glibc 2.38 or newer for the published binaries, GTK 3, WebKitGTK 4.1 and GStreamer media plugins |

Version 0.0.1 is a preview. The native Mac client has been exercised against Haven 4.17 and 4.32. Voice and video depend on webview support, codecs, OS permissions and server ICE/TURN configuration. Screen sharing, system audio capture, global shortcuts and tray integration vary by platform. Per-application audio capture and Electron-specific GPU and process controls are unavailable. See [test coverage and open checks](docs/TESTING.md).

The published Linux builds target Ubuntu 24.04. For older systems such as Debian 12, build from source against the distribution’s own libraries. A local build on older glibc can have a lower runtime requirement than the published files.

## Build from source

Install stable Rust with Cargo, the platform build tools in the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) and Node.js 24 for the pinned packaging and test tools. On Windows use the MSVC toolchain. On macOS install the Xcode Command Line Tools. The Linux dependency installation is listed in the [checks workflow](.github/workflows/checks.yml).

From this directory, launch a development build with embedded local assets.

```sh
cargo run --locked
```

For a native release bundle on the current platform, run the following commands.

```sh
npm ci
npm run verify
npm run bundle
```

The default output directory is `target/release/bundle/`. The application itself only needs the platform runtime to connect to an existing Haven server.

## Troubleshooting

- **Connection fails** — Confirm the final scheme, host and port. The health route must return JSON containing `"status":"online"` without redirects. A reverse proxy should forward both the Haven site and its real-time connections. Use a certificate trusted by the OS.
- **Login opens a different site** — Confirm the identity provider’s domain before accepting a sign-in handoff. Some providers restrict embedded browsers.
- **Calls have no audio or video** — Check the device selection in Haven and OS permissions first. Check the same account in a supported browser. Ask the server operator about TURN when peers cannot connect.
- **An attachment will not save** — Choose a new filename. Downloads require a native save prompt and must come from the same server or its blob URLs.

Read [security and local data](SECURITY.md), [testing](docs/TESTING.md) and [GitHub packaging](docs/RELEASE.md) before distributing a build.

## License

Haven Client is an independent project, unaffiliated with the upstream Haven maintainers. The client source is licensed under [GNU AGPL version 3 only](LICENSE). See [third-party notices](third-party/) and the [font licenses](ui/fonts/) for bundled dependencies and assets.
