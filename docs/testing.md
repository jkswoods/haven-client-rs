# Build and test

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

Start with the [contributor guide](../CONTRIBUTING.md) for Windows, macOS and Ubuntu setup, including the verified speech library. You can [render Call health](../CONTRIBUTING.md#preview-call-health) with simulated readings before connecting to a server.

The [feature guide](adding-features.md) maps controls to Rust modules and focused tests. It includes a small first change you can try locally. For a fresh coding session, open the repository root and start with [AGENTS.md](../AGENTS.md).

Use the [pinned Rust toolchain](../rust-toolchain.toml). The contributor command checks the tools and speech archive before running the native tests. On Windows use `python` in Developer PowerShell.

```sh
python3 dev.py test call_ui::health::
python3 dev.py check
```

For direct Cargo commands, [prepare your shell](../CONTRIBUTING.md#prepare-the-speech-library). Launch the client with `cargo run --locked`. It uses your usual desktop profile.

Use [`$haven-dialogs`](../.agents/skills/haven-dialogs/SKILL.md) in Codex for menus and modal forms. [Preview the dialogs](../CONTRIBUTING.md#preview-dialogs) with fictional data at two window sizes. For new interactions, [`$haven-animations`](../.agents/skills/haven-animations/SKILL.md) covers the shared native timings, accessibility and checks for stable message positions and idle rendering.

## Check the speaking indicator

Run `cargo test --locked -- motion::voice:: game:: rooms:: voice::reception:: chat::tests::` for the native drawing and simulated call checks.

1. Open **Settings → Call overlays** outside a call. Watch the sample move briefly, then settle. Try **Show names beside avatars** at 75% and 150% size.
2. In a test call, enable **Show only people who are speaking**. Have two people speak, pause, then mute one locally. Check the sidebar and overlay agree, the LIVE button stays put and you can click through the game overlay.
3. Turn on **Settings → Chat & privacy → General → Reduce motion**. Check that the speaking mark appears and disappears without moving. Leave voice and verify that all speaking marks clear.

## Check the Windows soundboard wheel

Run `cargo test --locked -- game::window:: game::display:: sounds::overlay::` for simulated focus changes and mouse input. For a live check, leave [Soundboard → In game](soundboard.md#use-the-wheel-in-a-game) open for private practice. Use a borderless game's training area with a fixed point in view.

1. Hold **Alt+Q** without moving, then release. Expect no sound. Repeat and point at a loaded slot. The highlight should follow your hand while the camera stays still. Release to hear the clip once and check that moving the mouse immediately turns the camera again.
2. Return to the centre before releasing to cancel. Try a folder and a spare mouse button too. Switch apps while holding a selection. Release should neither play a clip nor pull you back to the game.
3. If Windows leaves the game in focus, check that moving the camera selects nothing and **1–8** works with number keys enabled. Turn off **Give the wheel focus in games** and verify the game keeps focus. Restore your settings afterwards.

## Check a Windows 11 Bluetooth call

Run `cargo test --locked -- voice::devices:: notifications::events::` for simulated startup, stalled input, device changes and delayed join sounds. These tests do not exercise a Bluetooth radio or driver.

For a hardware check, pair the headset directly with Windows. Use a private test call with a second participant and play quiet audio in another app. Leave **Lower other apps when people speak** off.

1. Select the headset for both input and output in **Voice & audio → Devices**. Join unmuted. Check speech in both directions and continued playback in the other app. A Bluetooth Classic headset may change quality.
2. Leave and rejoin muted. With **Warn me when I speak while muted** off, verify that the mic stays closed until you unmute. Check both directions again.
3. Choose **Restart audio** with the same devices selected. Check **Play test sound**, both voices and the other app. Repeat while muted. A restart must keep you muted.
4. With the headset set as the system default and **System default** selected in Haven, disconnect it. Verify the alert and mute, and check that no call audio moves to speakers. Reconnect and explicitly unmute. Repeat with a separate mic as a control.

## Verify a Windows 11 share with a browser viewer

Use `cargo test --locked -- voice::screen::` for synthetic captures, permission changes and player controls. `python3 dev.py preview community` renders the real sharing controls and a fictional conversation at 1040 × 700 and 520 × 480. Check the source and sound pages, live and paused states, picture-in-picture, dock, larger player, zoom and grid.

The optional hardware test needs Windows 11, the normal development dependencies and a working default playback device. Expect two short, quiet tones on that device. Keep the volume comfortable. The test does not adjust system volume, use the microphone or join a server. It starts two temporary playback processes, finds their active sessions, decodes the selected process’s Opus track and checks for the other tone. Closing the selected process must stop capture even though the other process is still playing.

```powershell
$env:HAVEN_TEST_PROCESS_AUDIO = "1"
try {
    cargo test --locked -- --exact voice::screen::game_audio::device_test::windows_selected_application --ignored --test-threads=1
} finally {
    Remove-Item Env:HAVEN_TEST_PROCESS_AUDIO
}
```

For a full test, use a disposable call, two accounts and non-sensitive content. A synthetic browser test bypasses the OS picker and WASAPI.

1. Play sound in a game or test app on Windows. Open **Share screen**, choose its window and add the **Active audio session** that owns playback. Check that the private meter responds and the other account cannot watch yet.
2. Start sharing. On the browser account, choose **Watch** and check the sound control. Verify game audio with the sender’s mic muted. Mute just the app, then verify the mic can still be heard. Other apps must stay private.
3. Pause and switch windows. Cancel once and verify the pause image and silence persist. Confirm a second switch. Video and the original app audio should return on the same player. Change the audio app and explicitly resume.
4. Close the selected playback process. Check **Audio lost**, uninterrupted video and silence. Pick a new process and resume. Test a late viewer and a second share without leaving voice. Repeat on the relay if available.
5. With a native viewer, open a share, drag and resize the floating player, dock it, expand it and use **Esc**. Zoom towards both edges of the picture, drag it and double-click to fit. Maximise and restore the separate window. Check the viewer list and volume through every transition. Stop watching and confirm the viewer disappears.

Run `cargo test --locked -- voice::peer::tests::connected_mic_survives` to drop media offers on a connected call. This checks bounded retries, a stale answer, recovery on request and the original microphone connection.

## Dependency checks

The [dependency workflow](../.github/workflows/osv.yml) runs [Google’s official OSV-Scanner action](https://github.com/google/osv-scanner-action) on every pull request to `main`, push to `main`, manual build and release. A full scan catches existing and newly introduced advisories. Results on `main` also go to GitHub code scanning.

A second job verifies the matching scanner binary by SHA-256 and scans a standalone copy of `Cargo.lock`. It compares every external package and version with the report, including indirect and platform-specific dependencies. Both jobs must pass. Advisories, deprecation flags, missing packages, scanner warnings or an unavailable scanner block the build. See **Google OSV-Scanner** and **Cargo lockfile coverage** in Actions.

To repeat the check locally, use Python 3.11 or newer and [OSV-Scanner 2.8.1](https://github.com/google/osv-scanner/releases/tag/v2.8.1) on your PATH. The scan needs network access.

```sh
python3 -B -m unittest discover -s tests -p 'test_osv_gate.py'
python3 -B packaging/osv_gate.py
```

This check covers reports available to OSV for the locked Rust packages. The separate [speech library download](../packaging/speech-libs.py) uses a pinned version and a checksum for each platform.

## Integration tests

On macOS or Linux, the [browser call test](../src/loopback/browser.rs) also needs Node.js and Google Chrome. With the disposable server described below running, use `cargo test --locked haven_browser_shares_after_native_joins -- --ignored`. Chrome uses a temporary profile, the test server’s own voice module and synthetic media. The test joins an existing voice call, starts sharing from the browser and checks the decoded game picture, voice continuity and viewer list as the native client starts and stops watching.

With the same setup and three test accounts, run `cargo test --locked mixed_call_recovers_a_missing_browser_answer -- --ignored` to drop one browser reply as a third person joins. The test checks that all three callers hear both other microphones without rejoining.

The [live tests](../src/loopback.rs) are opt-in. Use only a disposable loopback Haven server with no external ICE servers, three disposable accounts in a shared voice-enabled channel, stock extensions, test images, custom emoji and soundboard clips. They create keys and a group, change presence, send and delete messages, upload files and join voice. The admin and composer cases require a full administrator as the first test account and `HAVEN_TEST_ADMIN=1`. They edit a server setting, roles, invites, custom emoji and stickers on the disposable server. Set `HAVEN_TEST_PORT`, `HAVEN_TEST_LOGIN`, `HAVEN_TEST_SECOND` and `HAVEN_TEST_THIRD`. The last three values are paths to private login JSON files outside this repository. Choose a single case, for example `cargo test --locked loopback::native_text_round_trip -- --exact --ignored`. The relay and multi-client fixtures have extra prerequisites. Keep the server idle and respect Haven’s limit of 15 new connections per minute. To test the signed download separately, set `HAVEN_VERIFY_RELEASE` to a published version without its leading v and run `cargo test --locked live_signed_release -- --ignored`.

See the [Rust checks](../.github/workflows/checks.yml) for the separate Chrome media, Haven message, private session bus, credential store and audio mixer tests. For the message test, install Node.js, set `HAVEN_E2E_JS` to a trusted absolute path to Haven’s `public/js/e2e.js` beside `e2e-group.js` and run `cargo test --locked webcrypto_interop -- --ignored`. Chrome and Node.js are test tools only.

To check picture shapes on the disposable server, allow full member visibility and run `cargo test --locked people::avatar::tests::avatar_shape_round_trip -- --exact --ignored`. Two native clients verify that the second account’s change reaches the first. The test restores the original shape on success.

### Run the disposable server fixture

Use a clean **test checkout** of [Haven 4.33.0](https://github.com/ancsemi/Haven/tree/v4.33.0) with its Node dependencies already installed. Use the Node version in its `package.json`. The runner executes this code and its dependencies on your machine, so use a trusted checkout. It refuses a directory with an existing `.env`, database, data folder or uploads.

From the Haven Native repository, run `python3 dev.py fixture /path/to/test-checkout`. To narrow the run, append one of the suite names below. The [fixture runner](../tools/fixtures/loopback.py) builds the tests, checks their exact names and starts a fresh server on 127.0.0.1 for each scenario. It creates three fictional accounts and temporary data, checks that external ICE services are disabled, and stops its own server when each test exits. No live account or real export is needed.

| Suite | What it exercises |
| --- | --- |
| `chat` | Search and paging, reply links, quoting, groups, floating DMs, receipts, calendar and forum channels, threads, attachments, content warnings and post management |
| `bots` | Interactive messages, button updates, private replies and encrypted bot forms with disposable accounts |
| `people` | Sidebar, notifications, activity, profile and personas |
| `channels` | Channel types, organisation and channel roles |
| `admin` | Permission overrides, integrations, history import, moderation, a disconnected Ferry bridge and a temporary theme update and rollback |
| `accounts` | Guest permissions, signup, invitation confirmation, recovery and deletion of a temporary user |
| `calls` | Native WebRTC audio, two-way audio through Game Mode and back, effects, incoming calls, Listen Together and synthetic screens with up to three callers. No microphone, camera or display recording |
| `interop` | Haven’s JavaScript encryption, DMs, groups, messages, uploads, themes, plugins, session restoration and drafts. The DM directory check starts a second disposable server with matching account names. |
| `tools` | Server settings, live admin permissions, emoji, stickers, scheduled posts, composer actions and soundboard uploads |
| `regression` | Profile shapes between two clients, decoding Haven’s soundboard without a playback device and triggering a clip from the owner’s simulated microphone only |

The admin tests keep Ferry disconnected. For the update test, the [theme fixture](../tools/fixtures/theme-only.cjs) gives Haven’s updater a private installation folder, a fictional CSS file and local release data. It checks a withheld version, a permitted update and a rollback without downloading anything or touching the checkout’s installed themes.

The **browser** suite is opt-in and separate from `all`. On macOS or Linux with Google Chrome installed, run `python3 dev.py fixture /path/to/test-checkout browser`. Chrome uses temporary profiles and Haven’s own voice client. Test both directions of screen sharing, starting a camera mid-call, joining while both feeds are live and dropping one voice answer. Each check uses synthetic audio and video. The native publisher sends a 1 kHz game tone alongside a distinct 500 Hz microphone. Chrome checks fresh inbound packets, the playing screen audio element, frequency content and advancing video frames. It covers game mute, app loss and recovery, mic mute, pause, a new window on the same player, a second share in the same call and a late join. A synthetic sender bypasses the OS capture device. Test a real game separately.

The optional **relay** suite runs a mixed call through the real server on loopback. It requires the [voice relay fixture](#test-the-optional-voice-relay). Hardware and OS settings tests have their own prerequisites. The following manual setup applies when running individual Rust tests directly.

### Test channels and accounts

Use the three-account disposable loopback setup above, with the first account as owner and full member visibility. The following tests are independent. Filter by one name at a time, for example `cargo test --locked calendar_round_trip -- --ignored --test-threads=1`. Set `HAVEN_TEST_FEATURES=1` only for a purpose-built fixture. Discard its database and uploads afterwards.

| Test filter | Additional setup and changes |
| --- | --- |
| `calendar_round_trip` | A shared calendar named `events`. Creates an event, changes an RSVP, edits and removes the event. |
| `forum_and_thread_round_trip` | A forum named `posts` with the tag `Co-op`, threads and voting enabled. Creates a topic, vote and reply. |
| `batch_media_and_tags_round_trip` | Public channel `clubhouse`, uploads, media index and tag permissions. Posts two images and changes tags. |
| `floating_dm_round_trip` | Public channel `clubhouse` plus two accounts with DM key storage. Establishes keys and sends encrypted replies. |
| `content_warning_round_trip` | Two accounts in `clubhouse`. Posts a message, then checks live application and removal of a content warning in both clients. |
| `scoped_channel_role_round_trip` | Also set `HAVEN_TEST_ADMIN=1`. Uses two shared public channels named `clubhouse` and `tactics`. Grants and revokes a channel role and verifies isolation. |
| `managed_integrations_round_trip` | Same two channels and admin opt-in. Creates and edits a bot and webhook, rotates the test bot token, toggles access and deletes both. |
| `moderation_case_round_trip` | Shared `clubhouse` and admin opt-in. Issues a staff note and a warning to the second test user, checks delivery and revokes both. |
| `permission_exception_round_trip` | Also set `HAVEN_TEST_ADMIN=1`. The second account needs no existing permission exceptions. Changes and resets a server override. |

On a **throwaway server only**, set `HAVEN_TEST_FEATURES=1`, `HAVEN_TEST_ADMIN=1` and `HAVEN_TEST_EPHEMERAL_SERVER=1` together for these additional checks. Use a fresh data folder with `clubhouse`. They create or change server data. Discard the server and its data afterwards.

| Test filter | Actions |
| --- | --- |
| `notification_settings_round_trip` | Mute and unmute a member and channel, change server mentions, then refresh the saved settings. |
| `sidebar_settings_round_trip` | Reorder and reset the sidebar, check another account’s order, then pin, sort and unpin a DM. |
| `activity_privacy_round_trip` | Share a fictional game title, observe it from another account and check that Streamer Mode removes it. |
| `profile_colours_and_links_round_trip` | Set and clear a banner colour, gradient and HTTPS link. Read both changes from another account. |
| `profile_art_round_trip` | Crop, upload and remove an avatar, border and banner made from the app icon. Verify border adjustments on a second profile card. |
| `persona_round_trip` | Create a persona with an avatar, edit the bio, post to a shared channel, check the original account and delete the persona. |
| `group_management_round_trip` | Create a group with two invitations, decline, re-invite, accept, remove a member and leave. |
| `listen_together_round_trip` | Join a synchronized queue late, reorder entries, pause, seek and advance from a silent matched file. Two callers then queue and play the [test speech recording](../tests/sound/light-up.wav) and apply a simulated content warning. |
| `receipt_preferences_round_trip` | Opt in to channel and DM receipts independently, check both sides, mark messages read and opt out again. |
| `channel_operations_round_trip` | Move and tag two rooms, rotate a join code with an unsent draft, merge the rooms and create a temporary voice room. |
| `channel_type_round_trip` | Create a type, link an empty channel, check that edits propagate, unlink it and delete the type. |
| `role_menu_and_gate_round_trip` | Create a role menu and gate. A second signed-in member chooses and relinquishes the role and checks channel access. |
| `message_management_round_trip` | Create test posts, archive, restore, move them into and out of a thread, revisit the thread, move the posts to another channel and bulk delete them. |
| `staged_import_round_trip` | Upload [two fictional channel histories](../tests/fixtures/history.json), review the plan, import one and read its posts. |

`account_lifecycle_round_trip` has a separate safeguard. Set `HAVEN_TEST_EPHEMERAL_ACCOUNT=1` only on a disposable loopback server with open registration, recovery codes and account deletion enabled. It creates a random new account, generates codes, resets its password and deletes that test account. Never point this test at an existing community.

### Test local media and hosting

- `system_decodes_and_seeks_uploaded_video` reads `HAVEN_TEST_MOVIE`. Use [the silent MP4 fixture](../tests/fixtures/solid-red.mp4) or a local silent solid-red test file, 320 × 180, two seconds, 24 fps. Try an MP4 and a WebM separately. See [decoder prerequisites](media.md#play-an-uploaded-video).
- `python3 dev.py fixture /path/to/test-checkout hosting` runs two isolated checks. A temporary script tests a port collision, a non-Haven service and child shutdown. The second starts the trusted Haven test checkout with a temporary data directory, checks `/api/health`, stops it and verifies the port closed. The runner supplies a fresh home directory for both.
- On a disposable Linux runner, `bash tests/app-volume.sh` runs isolated volume and game audio tests with a private PulseAudio daemon and null sink. It needs the PulseAudio utilities. Check the captured app and a second unrelated stream on real hardware separately.

### Test the optional voice relay

The [relay fixture](../tools/fixtures/relay.cjs) loads the server’s own socket handlers and mediasoup worker. Use a trusted, disposable checkout of Haven with its matching optional relay package installed under `node_modules/mediasoup`. We tested the Haven 4.33.0 handlers with mediasoup 3.27.1. Set `HAVEN_RELAY_ROOT` to that checkout’s absolute path. If you supplied your own verified worker binary, set `MEDIASOUP_WORKER_BIN` to its path too.

```sh
python3 dev.py fixture /path/to/test-checkout relay
cargo test --locked haven_relay_round_trip -- --ignored --test-threads=1
```

The first command starts a disposable server. The [test adapter](../tools/fixtures/relay-only.cjs) binds its media engine to one ephemeral UDP port on 127.0.0.1. Two users opt into the relay and one joins directly. The test checks socket acknowledgements, audio from both other users, simultaneous screen viewing and voice after the direct caller leaves. A second disposable server checks that the owner can apply the relay settings and see the service start and stop.

The second test exercises the handlers and media engine directly with three relay callers. The fixture checks that closing both video tiles pauses the camera and game audio at the worker, then reopens both feeds.

On macOS or Linux with Chrome, also run `python3 dev.py fixture /path/to/test-checkout browser-relay`. This starts the same local worker and loads Haven’s own relay client in Chrome. It checks moving video and audio in both directions, joining an existing screen and camera share, then stopping each feed while the call continues. Both clients must use the relay. The same audio, pause, handover and repeat-share checks run through this path.

These checks use synthetic media. They require no microphone, camera or live account. Public routing and device capture need separate testing.

## Releasing

See the [release guide](releasing.md) for the release PR, four-platform rehearsal and signed update checks. Manual builds only produce artifacts. Publishing requires a matching version tag on a fully checked `main` commit.
