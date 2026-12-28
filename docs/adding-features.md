# Adding a feature to Haven Native

Use the [setup guide](../CONTRIBUTING.md) for the toolchain and an offline UI example. Run the commands below from the repository root. A useful first question for any change is **what should happen if I switch servers halfway through?**

## First change

Try a small exercise in a scratch branch. Someone searching Settings for **choppy audio** should find **Voice & audio**. The search must still respect which pages are visible. This exercise only changes local search.

1. Open [the settings dialog](../src/desktop/settings.rs). Find the `tests` module beside `soundcheck_search_is_available_before_sign_in` and add this test inside it.

   ```rust
   #[test]
   fn choppy_audio_finds_voice_settings() {
       let mut app = App::default();
       assert!(Page::Voice.matches(&app, "choppy audio"));

       app.prefs.streamer = true;
       assert!(!Page::Voice.matches(&app, "choppy audio"));
   }
   ```

2. Run `python3 dev.py test choppy_audio_finds_voice_settings`. Check that the first assertion fails because the phrase is missing. If it already passes, try another missing search phrase.
3. In `Page::matches`, append ` choppy audio` to the **search keywords** for `Self::Voice`. Leave `Page::visible` in front of the matching logic. A signed-out person in Streamer Mode should still see only the permitted pages.
4. Run the focused test again, then `python3 dev.py test desktop::settings::`. Check the other search terms and permission tests still pass. This change needs no new settings page, saved value or protocol event.

## Where to work

Use the last column as a filter after `cargo test --locked`. For example, `cargo test --locked composer::` runs the composer tests. Some modules implement methods on `App` in a separate file.

| User action | Start reading here | Test filter |
| --- | --- | --- |
| Switch server or restore sign-in | [Desktop](../src/desktop.rs), [saved sessions](../src/access.rs), [reconnect](../src/connection.rs) | `each_server_keeps_its_own_state` |
| Find a DM across servers | [Direct Messages](../src/desktop/direct.rs), [conversation list](../src/desktop/direct/list.rs), [room membership and unread counts](../src/chat.rs) | `rail_search_pick_and_return_work_on_both_layouts_and_palettes` |
| Change a device preference | [Chat preferences](../src/preferences.rs), [settings](../src/desktop/settings.rs), [Streamer Mode](../src/streamer.rs) | `preferences::` |
| Find a setting or open a form | [Settings index](../src/desktop/settings/navigation.rs), [dialog controls](../src/widgets/dialog.rs), [test harness](../src/widgets/dialog/harness.rs) | `desktop::settings::` |
| Join, register or manage security | [Joining](../src/joining.rs), [account](../src/account/mod.rs), [DM backup](../src/dm/recovery.rs) | `account::` |
| Launch an installed server | [Hosting](../src/desktop/hosting/mod.rs), [child process](../src/desktop/hosting/process.rs) | `desktop::hosting::` |
| Use desktop notifications | [Alerts and delivery](../src/notifications/alerts.rs), [mute settings](../src/notifications/events/controls.rs) | `notifications::` |
| Change a picture shape | [Profile editor](../src/people.rs), [avatar rendering](../src/people/avatar.rs) | `people::avatar::` |
| Open a channel or read history | [Channel events](../src/chat.rs), [rooms](../src/rooms.rs), [timeline](../src/messages/timeline.rs), [expiry](../src/messages/expiry.rs) | `messages::timeline::` |
| Search, pin or organise conversations | [Sidebar order](../src/rooms/order.rs), [search](../src/rooms/search.rs), [pins](../src/rooms/pins.rs) | `rooms::` |
| Follow a thread or forum | [Discussions](../src/discussions/mod.rs), [forum](../src/discussions/forum.rs), [panel](../src/discussions/panel.rs) | `discussions::` |
| Plan events | [Calendar](../src/calendar/mod.rs), [local dates](../src/calendar/dates.rs) | `calendar::` |
| Use a bot interaction | [Bot messages](../src/bots/mod.rs), [forms](../src/bots/form.rs) | `bots::` |
| Manage a server | [Permissions](../src/admin/access.rs), [operations](../src/admin/operations/mod.rs), [roles](../src/admin/roles.rs) | `admin::` |
| Open a saved message or reminder | [Inbox state](../src/inbox.rs), [inbox controls](../src/inbox/ui.rs) | `inbox::` |
| Compose, attach or send | [Composer](../src/composer.rs), [plus menu](../src/composer/menu.rs), [files](../src/files.rs), [outbox](../src/outbox.rs) | `composer::` |
| Attach several files | [Batch](../src/files/batch.rs), [channel index](../src/media_ui/browser/catalog.rs) | `files::` |
| Play an uploaded video | [Player](../src/media_ui/video/mod.rs), [container checks](../src/media_ui/video/container.rs) | `media_ui::video::` |
| Capture or edit an image | [Screenshot](../src/picture/screenshot.rs), [tools](../src/picture/ui.rs), [export](../src/picture/render.rs) | `picture::` |
| Share game audio or a camera | [Preview](../src/voice/screen/setup/review.rs), [app picker](../src/voice/screen/setup/sound.rs), [camera](../src/voice/screen/camera.rs), [game audio](../src/voice/screen/game_audio.rs) | `voice::screen::` |
| Use the optional server relay | [Relay](../src/voice/peer/relay/mod.rs), [fixture](../tools/fixtures/relay.cjs) | `voice::peer::relay::` |
| Control the shared player | [Listen Together](../src/call_ui/listen/mod.rs) and [chat file checks](../src/call_ui/listen/uploads.rs) | `call_ui::listen::` |
| Read encrypted messages | [DM handling](../src/dm.rs), [group keys](../src/dm/group.rs), [signed messages](../src/dm/signed.rs) | `dm::` |
| Expand a link or browse photos | [Media cache](../src/media.rs), [provider IDs](../src/media/links.rs), [cards](../src/media_ui/previews.rs), [browser](../src/media_ui/browser.rs) | `media::preview_tests::` |
| Reuse or clear public preview images | [Preview images](../src/media/artwork.rs), [disk limits](../src/media/artwork/disk.rs) | `media::artwork::` |
| Join a call or change audio | [Call controls](../src/call_ui.rs), [voice session](../src/voice/mod.rs), [devices](../src/voice/audio.rs), [mix](../src/voice/mix.rs) | `call_ui::` |
| Switch away during a call | [Game Mode](../src/desktop/game_mode.rs), [media](../src/media.rs), [plugins](../src/extensions/mod.rs) | `game_mode` |
| Change a voice effect | [Preset list](../src/voice/effects.rs), [effect controls](../src/call_ui/effects.rs), [processing](../src/voice/process.rs) | `voice::effects::` |
| Share or watch a screen | [Sharing state](../src/voice/screen/mod.rs), [capture](../src/voice/screen/capture.rs), [pause and switch](../src/voice/screen/capture/window.rs), [viewer](../src/voice/screen/viewer.rs), [player](../src/voice/screen/ui.rs), [picture-in-picture](../src/voice/screen/ui/picture.rs), [zoom](../src/voice/screen/ui/zoom.rs), [WebRTC](../src/voice/peer.rs), [offer retries](../src/voice/peer/recovery.rs) | `voice::screen::`, `voice::peer::` |
| Play, edit or stop a clip | [Soundboard layout](../src/sounds/panel/layout.rs), [playback](../src/sounds/deck.rs), [editor](../src/sounds/editor.rs), [wheel](../src/sounds/radial.rs) | `sounds::` |
| Control a call from a game | [Shared actions](../src/call_ui/more.rs), [floating controls](../src/game/controls.rs), [tray](../src/tray.rs) | `call_ui::more::` |
| Receive a notification | [Events](../src/notifications/events.rs), [sound cues](../src/notifications/cues.rs), [preferences](../src/notifications/ui.rs) | `notifications::` |
| Manage roles or server settings | [Permissions](../src/admin/access.rs), [server state](../src/admin/mod.rs), [forms](../src/admin/form.rs) | `admin::` |
| Import a theme or plugin | [Theme picker](../src/extensions/themes.rs), [palette](../src/theme.rs), [catalogue](../src/extensions/catalog.rs), [plugin host](../src/extensions/mod.rs), [worker](../src/extensions/runtime.rs) | `extensions::` |
| Open What’s new | [Guide](../src/desktop/news.rs), [version and layout checks](../src/desktop/news/tests.rs) | `desktop::news::` |

## Follow an action through the client

1. **Window and session.** [main.rs](../src/main.rs) starts eframe. [Desktop::poll](../src/desktop.rs) pumps the active `App` and parked servers. `App::render` draws the active one. A parked server may still be in a call. Keep window state on `Desktop`, server state on `App` and call resources on [Voice](../src/voice/mod.rs).
2. **Outgoing work.** Prefer the existing feature method, especially for sends and uploads. For a supported Haven event, `App::emit` queues a command and `App::request` returns a request ID. [protocol.rs](../src/protocol.rs) and [socket.rs](../src/protocol/socket.rs) handle transport. Wait for the matching event or reply before confirming success.
3. **Results.** Workers wake the UI. `App::pump` drains events into `App::receive`. It sends packets to [App::packet](../src/chat.rs) and routes replies by request ID. Match a late result to its original request and session before changing visible state. The [scheduler](../src/composer/schedule.rs) is an example.
4. **Leaving.** Check `App::select_around` on a channel change, `Desktop::switch` on a server change, [App::failed](../src/connection.rs) on an outage and `App::disconnect` on sign-out. Cancel stale work, drop sensitive state and keep each draft tied to its original conversation.

## Patterns to copy

For menus and modal forms, follow [Haven Dialogs](../.agents/skills/haven-dialogs/SKILL.md). [Render the dialog examples](../CONTRIBUTING.md#preview-dialogs) at both sizes to check your changes against adjacent screens.

### Add a local preference

Follow `reduce_motion` in [Preferences](../src/preferences.rs). Give older `chat.json` files a safe default, add the control in `Preferences::page` and include its search terms in `Page::matches`. The dialog saves on change. `Desktop::apply_preferences` updates active and parked sessions through [App::set_preferences](../src/streamer.rs). Test an older file, a save and reload, and switching servers. Keep account data out of device-wide settings.

### Add a composer action

Trace `Tool::Time` through [`menu_items` and `show_option`](../src/composer/menu.rs). Check the current conversation and grants when opening the menu and again on activation. Use `Sheet` for a chooser and `insert_option` for draft text so cursor selection survives. Preserve [delivery checks](../src/composer/delivery.rs) and send through the [outbox](../src/outbox.rs). Try a DM, a read-only channel and a channel change while the chooser is open. Extend `plus_menu_tracks_the_current_conversation_and_grants`.

### Add a link preview

Recognise an exact provider and resource in [Target::detect](../src/media/links.rs). If it needs extra data, build a typed query from the validated ID in the [provider API](../src/media/links/api.rs). Keep provider requests credential-free and behind the existing consent and visibility checks. Preserve the ordinary card when details fail.

Reserve the card's height from its type and width in [Brand::height](../src/media_ui/previews.rs) before any response arrives. Test delayed results, retry, unsupported URLs, narrow widths and private channels with [synthetic cards](../src/media/preview_tests.rs). Compare the scroll position before and after loading. See [the existing examples](link-previews.md).

### Add a call action

Follow `CallAction::Health` through [CallMenu::for_app](../src/call_ui/more.rs). Recheck the original call and current capability before executing. Check the small header and [floating panel](../src/game/controls.rs) as well as the main window. Keep stop actions reachable. Test leaving and joining another call with the old menu open.

For audio work, [device callbacks](../src/voice/audio.rs) run at the hardware rate. The voice path uses 960-sample mono blocks at 48 kHz. Keep blocking work outside callbacks and private previews out of the outgoing mix. Check mute, push-to-talk release, device loss and cancellation. [Performance measurements](performance.md) explain which costs the benchmarks cover.

### Extend a plugin

Start with [ChannelNote.plugin.js](../examples/ChannelNote.plugin.js). It registers a draft action and removes it on stop. For a new client API, trace [the JavaScript bridge](../src/extensions/api.js), the [filtered snapshot](../src/extensions/mod.rs) and the [worker limits](../src/extensions/runtime.rs). Keep credentials, private and expiring content out of events and snapshots. Test a script change that needs approval again, plus disabled and Safe mode behaviour.

When the feature works, follow the [checks and handoff guide](../CONTRIBUTING.md#check-a-change).
