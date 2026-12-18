# Testing Haven Client

Run these commands from the repository root after installing the [build prerequisites](../README.md#build-from-source).

```sh
npm ci
npm run check
npm run verify
npx playwright install chromium
npm test
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

On Linux CI use `npx playwright install --with-deps chromium`. To reuse a local browser, set `CHROME_PATH` to its executable. Set `SCREENSHOT_DIR` to a temporary output directory to save manager screenshots. These environment variables apply to the tests only.

The Rust tests exercise address and link parsing, loopback health checks, redirect and size limits, profile validation, settings rollback, navigation, filenames, shortcut rules, local hosting and updater configuration. The JavaScript tests run the desktop bridge with simulated voice state and the actual bundled manager in Chromium with a stubbed native interface. This covers interaction and layout, including narrow windows and long or hostile server names.

### Optional real server test

Use a trusted, fresh [Haven server installation](https://github.com/ancsemi/Haven) with its npm dependencies installed. Choose a version that supports `HAVEN_DATA_DIR`, `HOST`, `PORT` and `FORCE_HTTP`. Keep the server installation outside this repository. No real accounts or production data are needed.

Set `HAVEN_TEST_INSTALL` to that directory in the current shell and run the following command.

```sh
cargo test --locked host::tests::launch_and_stop_local_haven -- --ignored
```

This runs the selected server code as your user, requests a random loopback port and a temporary data folder, checks the health endpoint and database creation, then checks that the listener stops. The default suite skips this test.

### Native desktop smoke test

1. Run `npm run fixture` in a terminal. In another, run `cargo run --locked`. The fixture is an isolated HTTP page with a randomly assigned loopback port. It has no accounts and uses simulated microphone controls.
2. Paste its printed address into the manager and connect. Expect the desktop bridge to be present and manager access to be denied. A failure is a release blocker.
3. Reload to increment the visit counter. Open a temporary session for the same origin. Its first visit should be independent. Close it and reopen to verify a fresh counter.
4. Enable unread badges and use **Toggle unread**. Inspect the sidebar. Use **Suggest an address** and cancel, then repeat and accept. Check the prefilled address without connecting. Open the external link and cancel at the manager.
5. Exercise both sample downloads. Cancel once and then choose a new filename. Verify the sample contains one line of text. Existing files must stay intact.
6. Use the **Voice** menu and test physical shortcuts in the foreground and from a different app. Exercise conflicting shortcuts, push to talk, push to mute, timeout and a session change while holding a key.
7. Return to the saved profile. Check normal and safe mode, close the session, forget it, then reconnect. The counter should start fresh. Remove the fixture profile, quit and stop the fixture with Ctrl C.

### Real Haven checklist

Use disposable accounts on a test server you control. Check sign-in and sign-out, account recovery, incoming and outgoing messages, reconnects, uploads, attachment downloads, invites, channel and message links, roles, DMs and key recovery. Enable a known server plugin and a theme through Haven, check their behavior, then verify safe mode and recovery. Check that simultaneous server windows do not share account state or expose the manager.

For calls, use two participants and test direct and relayed networking. Verify audio in both directions, video, mute, deafen, device switching, permission denial and capture termination. Check screen sharing separately on each target OS. Do not publish account details, screenshots of real conversations, device identifiers, ICE candidates or logs.

## Preview coverage

The initial Mac development builds were exercised with disposable Haven 4.17 and 4.32 installations. Checks included sign-in, chat, server plugins, a theme, safe mode, profile isolation, download prompts and navigation approval. A two-party 4.32 call exchanged synthetic audio and video through a local TURN relay. Mute and deafen were verified via the native menu. The direct synthetic call without a relay produced no usable connection.

The offline Linux test binary also passed its 13 default tests under an emulated Debian 12 x86-64 guest. A locally packaged development build rendered the manager at 1080 × 720 with Xvfb, WebKitGTK and Mesa software rendering. The optional real-server test ran separately on the Mac.

For v0.0.1, the GitHub Windows, Ubuntu and macOS test jobs passed. Each of the five published installers matched its original build artifact. The source archive matched all 66 tracked files at the tag. The Mac DMG’s application opened on Apple Silicon with a blank manager, displayed the expected version and had automatic reconnection and notifications off. Both CPU slices passed ad-hoc signature verification.

The executable from the published Debian package requires GLIBC_2.38 symbols. In the emulated guest with a newer glibc from Debian 13, this exact executable connected to the loopback fixture, loaded the desktop bridge and denied manager access to the server. The published build cannot run on unmodified Debian 12. A full package installation and the AppImage launcher remain untested.

Physical devices, screen sharing, a live third-party identity provider, external network conditions, physical hold-key handling, upgrades between signed releases and user-level installation on Windows, Intel Mac and Linux desktops still need platform testing.
