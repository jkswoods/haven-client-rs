# Haven Native

An independent desktop client for self-hosted Haven. Rust and egui draw the native interface. The client connects directly to Haven over HTTPS and Socket.IO. It uses WebRTC and Opus for voice. No Electron, browser or system WebView is required.

**[Download Haven Native 0.0.2-alpha.14](https://github.com/jkswoods/haven-client-rs/releases/tag/v0.0.2-alpha.14)** · [Update an existing install](#updating) · [All releases](https://github.com/jkswoods/haven-client-rs/releases) · [Contribute](CONTRIBUTING.md)

**New in alpha.14** · Browse [18 themes](docs/themes-darcula.png), search [Settings](#settings) and play a sound straight from the [soundboard](#soundboard-in-calls-and-games). Explore [interactive previews for Steam tags, GitHub issues and pull requests](docs/link-previews.md). We also fixed profile picture shapes and black backgrounds on call overlays.

After an update, [What’s new](#whats-new) shows you how to try the changes. All of them work with your existing Haven server.

![Haven Native showing the server sidebar, a channel with a shared photo, emoji and the member list](docs/preview.png)

*Channel view on macOS using a local demonstration server and fictional accounts.*

## Choose a build

| System | Installer or disk image | Portable or unpacked build |
| --- | --- | --- |
| Windows x64 | [Setup](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-Windows-x64-Setup.exe) | [Portable EXE](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-Windows-x64.exe) |
| Mac with Apple silicon | [Disk image](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-macOS-arm64.dmg) | [ZIP](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-macOS-arm64.zip) |
| Mac with Intel | [Disk image](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-macOS-x86_64.dmg) | [ZIP](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-macOS-x86_64.zip) |
| Linux x86-64 | [Debian package](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-Linux-x86_64.deb) | [Tarball](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/Haven-Native-Linux-x86_64.tar.gz) |

The macOS apps are ad hoc signed and lack Apple notarisation. The Windows builds are unsigned. Your OS may warn or block the download. Compare the file’s SHA-256 digest with the [published checksums](https://github.com/jkswoods/haven-client-rs/releases/download/v0.0.2-alpha.14/SHA256SUMS.txt). Linux builds target Ubuntu 24.04 and compatible distributions.

On Windows, run **Setup** to add Haven Native to the Start menu and create an optional desktop shortcut. The portable EXE runs directly from a writable folder. On macOS, drag the app out of the disk image before opening it.

## Get started

1. Enter the HTTPS address of your Haven server and sign in with an existing account. Enter your authenticator code if prompted. The **+** in the left rail adds another server. Click a server icon to switch. Leave **Keep me signed in on this device** checked to restore your session after restarting.
2. Open a channel and use **Enter** to send or **Shift+Enter** for a new line. Use the **+** beside the composer to attach a file, or drop a file into the chat. Click a photo to enlarge it. Hover a message to reply or react. Photos and link cards reserve space as they load. Click an avatar to open a profile beside it.
3. In **Settings → Voice & audio**, choose devices, test your mic and speakers, adjust gain and sensitivity, or set up push-to-talk. **Input mode** includes on-device noise suppression. Try **Balanced** first, **Strong** for more noise reduction or **Off** for the original signal. Choose **Join voice** and allow microphone access when prompted. Headphones help reduce echo. Direct calls can reveal your IP address to participants. Haven Native honours the server’s relay policy.
4. In a call, use the **waveform** icon to open the [soundboard](#soundboard-in-calls-and-games). Use **⋯** beside it to [share your screen](#screen-sharing) or [enable call clips](#save-a-moment-to-the-soundboard).

Use **Ctrl** on Windows and Linux or **⌘** on macOS with **K** to jump, **F** to search, **E** for emoji and **Shift+I** to attach an image from the clipboard. Type `:` for emoji suggestions or `@` for mentions.

## Settings

Open the gear beside your name or press **Ctrl+,** (**⌘+,** on macOS). The left column stays in place as you scroll. In a small window, choose a page by its icon or open **☰** to see the labels. **Ctrl+F** (**⌘+F** on macOS) focuses search. Try “picture shape”, “Darcula”, “noise suppression” or “clear cache”. Press **Enter** to open the first match.

<img src="docs/settings.png" width="760" alt="Settings with a searchable left column, profile, current theme and account controls" />

- **Personal** contains My account, Chat & privacy and Notifications. **Calls** covers Voice & audio and Call overlays. **This device** contains Shortcuts and Startup & updates.
- The group named after your server follows your current permissions. Someone who can only invite people sees **Invite links**. Moderators and administrators may also see [members](docs/server-members.png), roles, media, AutoMod, integrations, audit logs and other server controls. Access and security, connectivity and server policies require the server’s administrator flag. Haven checks requests on the server.
- Review pending settings before saving. If your permissions change, the client clears the affected controls and reloads your access. Keep the stock Haven admin interface available for tasks outside the native controls.

The Haven icon in the system tray, or menu bar on macOS, restores a minimised window. In a call, its menu also offers mute, deafen, stop sharing and leave. Check the icon’s status under **Startup & updates**. Linux needs a desktop that displays StatusNotifier items.

### Profile picture shape

Open **Settings → My account → Edit profile & status** (or [Edit profile in a small window](docs/profile-shapes-compact.png)). Choose **Circle**, **Rounded**, **Squircle**, **Hexagon** or **Diamond** under [Picture shape](docs/profile-shapes.png). Check your photo in the preview and choose **Save changes**. **Cancel** leaves the previous shape in place. The shape also applies to initials, messages, member lists, call rosters and the speaker outline in the overlay.

### Interaction animations

Reactions animate when Haven confirms your change. Try a laughing face, a heart or a flame. Pinning a message sends a small pin to the channel header. Profiles open from the avatar you clicked, and photos expand from their thumbnails and return there on close. The microphone slash follows your mute state.

Choose **Settings → Chat & privacy → General → Reduce motion** to skip these transitions on this device. Haven also follows your desktop’s reduced motion preference when available. The controls still work immediately.

### What’s new

Haven opens **What’s new** once when you launch a newer version. Use **Next** or the left and right arrow keys to browse. Select a screenshot to enlarge it. **Esc** returns to the guide or closes it. Use the shortcuts to browse themes, open the soundboard, adjust link previews, edit your profile or set up call overlays. Available shortcuts depend on your sign-in and privacy settings.

On a fresh install, or to revisit the guide, choose **Settings → Startup & updates → What’s new**. The screenshots and instructions are built into the app and work offline.

<img src="docs/whats-new.png" width="760" alt="The alpha.14 guide showing native theme previews and a shortcut to browse all 18 palettes" />

### Start at login

Turn on **Settings → Startup & updates → Start at login** to open the normal Haven window when you sign in to your computer. The option is off by default. It applies to your computer account across all Haven servers, works before you connect and leaves **Keep me signed in** unchanged. Turn it off in the same place to remove the login item.

- **Windows** also offers the option on a fresh installation. If Windows pauses startup, check **Settings → Apps → Startup**. Reinstalling respects your choice.
- **macOS 13 or later** uses Apple’s Login Items. Move Haven Native.app to Applications first. If macOS asks for approval, use **Open Login Items** in Haven.
- **Linux** uses your desktop’s XDG autostart folder. For a portable Windows or Linux build, keep it in a permanent folder. If you move it, enable the option from the new location to switch copies.

[View startup and update settings](docs/start-at-login.png)

## In a call

Look under a channel in the sidebar to see who is in voice before you join. Haven Native shows names and mute or deafen indicators when the server supplies them. If the server only shares a count, you’ll see that number. Viewing the list never opens your microphone.

The **waveform** opens the soundboard. **⋯** beside it opens **More call actions**. The same two icons appear in the compact header and the floating panel. Choose **Share screen** or **Clip last 30s** when available. The menu also lets you stop sharing, buffering or playback. Hover an icon for its name.

<img src="docs/floating-call.png" alt="Floating controls with microphone, headphones, soundboard, more and leave icons" /> <img src="docs/floating-more.png" alt="More call actions showing Share screen, Clip last 30s and Stop buffering" />

Use the pop-out button beside **Leave call** to pin the floating controls. Drag the top of the panel to move it. By default the panel appears when you switch apps and stays out of full-screen games unless pinned. Closing the panel leaves you connected.

**Settings → Call overlays** previews a translucent list of callers. Speakers light up as they talk. Choose a corner, size, opacity and whether to show only speakers. **Full screen** uses window dimensions, so it can also appear over a full-screen video. Choose **Other apps** for windowed games. The list hides during screen sharing in Haven. Exclusive full-screen games can block overlays. The in-game list requires X11 on Linux.

[Call menu](docs/call-menu.png) · [Compact window](docs/call-compact.png) · [Overlay settings](docs/call-overlays.png)

### Save a moment to the soundboard

1. With **Manage Soundboard** permission, ask everyone in the call first. Other participants do not get an indicator. Select **⋯ → Clip last 30s → Enable for this call**. Buffering starts now. Earlier audio is unavailable.
2. A dot on **⋯** shows buffering is on. Select **Clip last 30s** again to open the [trim editor](docs/call-clip.png). Adjust the selection and volume, listen privately and name your sound. Only **Upload sound** sends the selection to the server.
3. **Stop buffering** clears the rolling buffer. Deafening, leaving, losing access or someone joining also stops buffering. Discard a clip already open in the editor separately.

The buffer holds at most 30 seconds of incoming call audio in memory on this device. It respects local participant volumes and mutes. It excludes your microphone, desktop audio and local sound previews.

## Message tools

Click **+** beside the draft to open the [message menu](docs/message-menu.png). The options depend on the conversation and your permissions.

- Attach a file, paste an image, record a voice note, find emoji, GIFs and stickers, start a poll, format text or insert a timestamp. GIF searches go through your server and its provider, including in a DM.
- **Disappearing message** sets a channel timer of 1 second to 24 hours from sending. In DMs, **Burn after reading** starts a 1–300 second timer when a recipient reveals the message. Recipients can still copy content. The native client excludes timed messages from local plugin history and speech.
- Choose **Send silently** or, where permitted, **Official message**. **Schedule message** opens Haven’s server queue. Schedule an eligible channel post 15 seconds to 30 days ahead, then edit or cancel it there. The app can be closed when it sends.

Choose a sticker to send it on its own. Your draft and any queued attachment stay in place. Stickers appear as images in chat.

Right-click a text field to cut, copy, paste, select all or undo an edit. Password fields hide cut and copy. The composer also offers **Paste image** when available.

Type `/` at the start of a draft to [browse commands](docs/commands.png). Use **↑** and **↓** to move, **Tab** to complete, **Esc** to dismiss and **Enter** to send a complete command. The list includes built-ins like `/roll`, `/me`, `/spoiler`, `/poll`, `/time` and `/schedule`, plus bot commands that Haven advertises for that channel. `/play` submits to Haven’s music queue. This client has no separate music player.

Enable spoken `/tts` posts under **Settings → Notifications**. Playback uses the device’s speech engine for new messages in the channel you’re reading. It skips DMs, spoilers and silent posts. Type `/tts:stop` to stop playback locally. Linux needs `espeak-ng` or `espeak`.

## Inbox

Use the tray icon beside Search in a conversation or press **Ctrl+Shift+U** (**⌘+Shift+U** on macOS). Click a row to jump to the original message. A dot on the icon means you have unread activity or a reminder due.

- **Unread** brings together mentions and replies on this server. The check mark dismisses an item locally. The list uses Haven’s unread IDs and messages received by this client. Older activity may have only a link to the message.
- Right-click a message and choose **Save message…**. Name a collection or choose an existing one, then add an optional note. In [Saved](docs/collections.png), search or select a collection. Use the pencil to move or remove an item.
- Choose **Remind me…** on a message or the clock beside a saved item. Pick a preset or a custom delay from 1 minute to 30 days. When the banner appears, choose **View**, snooze for 10 minutes or mark it done. Use **Reminders** to reschedule. A reminder that falls due while Haven is closed waits until you return. Do Not Disturb and Streamer Mode silence reminders.

Haven stores message references, collection names, optional notes and times in a local file for this account and server. Labels and notes are plain text. The file contains no automatic copy of the message body. Preview text comes from messages available to the client. Private conversations have no text previews here. Disappearing messages cannot be saved.

<img src="docs/inbox.png" width="760" alt="Inbox with an unread mention, a reply and a message that does both" />

## Chat and privacy

Open [Settings → Chat & privacy](docs/chat-privacy.png). **General** covers Streamer Mode, Undo send and Reduce motion. [Link previews](docs/link-settings.png) controls provider requests and saved images. **Screenshots** covers capture shortcuts. These preferences apply across servers on this device.

**Undo send** starts off. Choose 3, 5, 10 or 15 seconds to hold chat messages and attachments locally before uploading or sending. **Undo** restores the draft, including its reply and attachment. If you’ve started typing again, the cancelled message waits for you to choose **Restore**. The paper plane sends immediately. Leaving the conversation or losing your connection pauses queued sends for review. Closing Haven discards them. Commands run immediately.

<img src="docs/undo-send.png" width="390" alt="Undo countdown and Send now button above the composer in a compact window" />

**Streamer Mode** hides DMs, private channels, server details, profiles, the inbox and caller names. It silences notifications and spoken messages across servers. Use **Ctrl+Shift+Y** (**⌘+Shift+Y** on macOS) from chat to toggle it. **Public messages, author names and public drafts stay visible.** It does not hide other applications or stop an existing screen share.

## Interactive link previews

Haven Native recognises links from eleven services. The title bar lets you refresh the preview, copy the original link, open it in your browser or collapse the card. Ordinary websites use the same controls. Put angle brackets around a link to suppress its preview, for example `<https://github.com/rust-lang/rust>`.

[![A native Steam preview with screenshots, price, discount and review score](docs/link-previews/steam.png)](docs/link-previews.md)

[Browse screenshot examples and controls for every provider](docs/link-previews.md)

| Shared link | What you can do in the message |
| --- | --- |
| **Steam** store game | Check the regional price, discount and [review summary](https://partner.steamgames.com/doc/webapi/IUserReviewsService#GetAppReviews). Browse screenshots with arrows or thumbnails and click a screenshot to enlarge it. |
| **Steam** [tag page](docs/link-previews/steam-tags.png) | Browse up to 12 games in groups of three. Compare prices, discounts and ratings where available. Select a game to visit its store page. |
| **Google Maps** | Pan and zoom a shared point, copy coordinates, choose a travel mode and [open directions](https://developers.google.com/maps/documentation/urls/get-started). A place name alone gives you a search destination. |
| **GitHub** repository | See project statistics, explore topics, read a README excerpt or copy the HTTPS clone URL. |
| **GitHub** [issue](docs/link-previews/github-issue.png) or [pull request](docs/link-previews/github-pr.png) | Check the state, labels and comments. Choose **Details** to read the description, copy the reference or open the discussion. PRs can also show file and line counts and link to **Files changed**. |
| **YouTube** | Adjust the shared start time in ten-second steps. Click the time to return to the beginning, copy a timed link or play from that point on YouTube. |
| **TikTok** | Read the full caption, inspect the creator and available audio and engagement details, or open the post on TikTok. |
| **Urban Dictionary** | Flip through definitions, look up related words, switch to an example or copy the displayed text. |
| **Twitch** | Browse recent videos and see when a channel is live. Open channel chat or the schedule, or adjust a recording’s start time. |
| **Spotify** | Open albums, tracks, playlists and podcasts in Spotify. Copy the Spotify URI. On supported albums, choose **Browse tracks** to step through songs and find one on Spotify. |
| **X** | Read the post, check available counts, browse photos, copy the text or visit the author. |
| **Reddit** | Switch between a post and its gallery, visit the community, copy a short link or choose **Best**, **Top** or **New** before opening comments on Reddit. |
| **Steam Workshop** | Browse photos and see file size and subscriptions. Choose the requirements button to inspect dependencies. Subscriptions happen on Steam. |

**Freshness and storage**

Cards keep their results in a bounded session cache across scrolling and reconnects. There is no periodic refresh. Hover over **Refresh preview** to see when Haven loaded a card. Click it to update that link, for example to check a price or PR status. After using the arrows on a gallery or Steam tag page, use **←** and **→** to keep browsing while the controls have focus.

[Settings → Chat & privacy → Link previews](docs/link-settings.png) shows how much space public preview images use. **Clear cache** removes saved images for all servers on this device. Open cards stay visible. The disk cache holds up to 64 MiB and 512 images, split by server and account. Images can be reused for up to seven days. A new sign-in checks Haven’s permissions again. This cache excludes message text, provider responses, attachments and private conversations.

**Privacy**

Haven checks the public link first and proxies preview images. Extra details are optional. Choose **Load** or **Explore map** on an individual card, or enable **Settings → Chat & privacy → Link previews → Load extra details automatically**. The setting applies across servers on this device. Direct requests expose your IP address and the requested item to the provider. Google Maps, Spotify and TikTok short links may need a lookup. Maps with coordinates use map tiles [© OpenStreetMap contributors](https://www.openstreetmap.org/copyright), cached on your device.

Spotify album tracks are an extra step. Only **Browse tracks** sends a public album link to [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API). Albums without a matching release still open in Spotify. X and Reddit use the text and artwork available from Haven. The client makes no direct calls to their social APIs.

Extra lookups stay off in Streamer Mode. Private, encrypted and restricted conversations skip public cards. If Haven asks the client to slow down, it waits before retrying nearby cards. Server preview restrictions, region and provider availability can affect the details shown. Videos open on the original platform. Cards keep the same height as their data and images load.

## Browse shared media

Click the **photos** icon near Search or press **Ctrl+Shift+G** (**⌘+Shift+G** on macOS). The grid starts at the newest loaded photos. Search by sender or filename, or choose **Load earlier** to include an earlier page of messages. Tabs appear when there is more than one kind of media.

- **[Audio](docs/shared-audio.png)** lists voice notes and supported recordings. Play privately, pause, seek or save a copy. Opening the list never downloads a recording.
- **[Files](docs/shared-files.png)** lists the other uploads, including videos. Save a file to open it in a local app. On either list, the speech bubble jumps to the original message.

Open a photo from the grid or chat. Use **←** and **→** or the filmstrip to move between messages. Click to zoom, scroll to adjust and drag to pan. **Go to message** takes you to the original post. **Esc** returns to where you were reading. Use the photos icon to return to your filtered grid. Uploaded images have a save button. Linked images have a button to visit their source.

<a href="docs/shared-media.png"><img src="docs/shared-media.png" width="48%" alt="Photos in Shared media with a sender name under each thumbnail" /></a> <a href="docs/photo.png"><img src="docs/photo.png" width="48%" alt="Photo viewer with a filmstrip, zoom, save and Go to message" /></a>

*Sample posts with [Cosmic Cliffs](https://science.nasa.gov/asset/webb/cosmic-cliffs-in-the-carina-nebula-nircam-image/) by NASA, ESA, CSA and STScI, plus images credited in the [preview gallery](docs/link-previews.md).*

The browser skips stickers, spoilers, locked files and disappearing messages. Decrypted conversation attachments stay on the normal encrypted download path. Direct image links appear only in public conversations and load through Haven’s media proxy. Streamer Mode closes the browser.

## Reading longer conversations

Scroll up to load earlier messages. Haven Native keeps your place while images load, messages change or you switch channels. A new-message count takes you to the first arrival while you were reading. **Latest** jumps back from older history. Your position and drafts stay in memory for the current session.

Use **Alt+↑/↓** to change conversations in sidebar order or **Alt+Shift+↑/↓** to visit unread ones. On macOS use **Option**. When you aren’t typing, **Page Up**, **Page Down**, **Home** and **End** navigate the loaded history.

Haven draws only the visible rows in long channel, voice and member lists. Nearby GIFs can load ahead of scrolling and animate when they come into view. Inactive servers trim their image caches. See [performance measurements](docs/performance.md) for the test method and results.

## When a connection drops

Haven Native keeps your current view and unsent drafts in memory while it reconnects. You can keep typing or choose **Retry now**. The client checks the existing session and refreshes the channel list before sending is available. Calls and screen sharing stay stopped. A server sign-out, revoked session or ban clears the session and local work. Closing the app also discards drafts.

If a message was in flight when the network dropped, check the conversation before sending it again. **Delivery unconfirmed** offers **Restore draft** once your composer is clear, or **Dismiss**. Haven Native keeps a limited number of recent unconfirmed messages in memory. It checks matching replies from the server, including encrypted messages, without automatically resending anything.

## Voice notes

In an empty composer, choose the mic. With an existing caption, click **+** and choose **Record voice note**. Select **Start recording** or **Mute & record** in a call. A take can be up to 30 seconds long. Choose **Stop & trim**, drag the handles and preview the result. **Attach** puts the selected WAV in your draft. You can add text, reply or remove the note before you send. An encrypted DM uses its usual file encryption.

Press **Play** on an audio attachment to load it, pause or seek along the waveform. In-app playback supports recordings up to five minutes and 32 MiB. The download button is still available for other files.

[Trim a voice note](docs/voice-note.png) · [Play in chat](docs/audio-player.png)

## Edit an image before sending

Choose **+ → Take screenshot** or press **Ctrl+Shift+P** (**⌘+Shift+P** on macOS). Choose a window or display in the [system picker](#screen-sharing). A single frame opens in the [screenshot editor](docs/screenshot-editor.png). **Apply** attaches it to your current draft. Only **Send** posts it. **Cancel** leaves the draft alone.

To use the shortcut from a game, enable **Use this shortcut in other apps and games** in **Chat & privacy → Screenshots**. Select a chat that permits uploads and clear any existing attachment first. Capture is unavailable in Streamer Mode and while sharing a screen. Global shortcuts need X11 on Linux. If the soundboard uses the same key, it keeps priority.

Attach or drop a picture, or use **Ctrl+Shift+I** (**⌘+Shift+I** on macOS) to paste one. Click the thumbnail or **Edit**.

- **Crop** by dragging a frame. Move or resize it, or double-click to restore the whole picture.
- Drag **Cover** over details to remove them from the copy. **Arrow** points out a detail. Rotate, undo, redo or reset from the toolbar.
- Choose **Compact** to fit within 1920 × 1920. Opaque compact photos use JPEG. Full-size or transparent copies use PNG.
- **Apply** replaces only the draft. Check its dimensions and file size before **Send**. The original file is untouched. The edited copy has no embedded metadata and uses the normal encrypted attachment path in DMs.

Editing supports still PNG, JPEG, WebP and BMP images up to 23 megapixels, 12,288 pixels per side and 32 MiB. Animated images can be sent unchanged.

<img src="docs/edit-image.png" width="760" alt="Local image editor showing an arrow over the harbour artwork" />

## Screen sharing

Screen sharing works in direct WebRTC calls on servers that allow streams.

1. Join a call, choose **⋯ → Share screen** and pick a window or display in the system chooser. Check the private preview and the destination before choosing **Start sharing**. Everyone in the call, including people who join later, can see the share. The client sends video without system sound and leaves your microphone setting unchanged.
2. Choose **⋯ → Stop sharing** or press **Ctrl+Shift+S** (**⌘+Shift+S** on macOS) in Haven. Leaving voice, disconnecting or switching servers also stops capture.
3. Choose **Watch** or click **LIVE** next to the caller’s name to view their screen alongside chat. Haven adds your name to the viewer list. Double-click to expand the video and press **Esc** to return to chat. Closing the viewer takes you off the list and keeps you in voice.

If a browser shares game sound as a separate track, you hear it while watching. The caller’s local volume and mute apply to both tracks. Closing the viewer stops the game sound. The separate track stays out of voice clips and speaking indicators.

When you share a still desktop, Haven sends a refresh once a second. Movement resumes at the usual frame rate, and new viewers can request a fresh picture immediately. See [screen sharing measurements](docs/performance.md#sharing-a-desktop).

Haven retries when a share starts without a picture. Choose **Retry video** to request a fresh connection to the share without leaving the call. If someone is sharing a camera too, Haven waits for the screen’s stream ID before displaying an ambiguous feed.

The sender targets up to 720p at 15 frames per second. Select **High detail** for up to 1080p. Capture uses the Windows system picker, the macOS 14+ sharing picker or the Linux desktop portal with PipeWire. [See the viewer in a native call](docs/screen.png).

## Soundcheck

Open **Settings → Voice & audio → Devices**, select your microphone and choose **Soundcheck**. You can also search settings for **sound check**. Use headphones if you’re in a call. **Mute and start** keeps your call mic muted during the check and afterwards until you unmute.

1. Choose **Start Soundcheck**. Over 27 seconds, pause for room noise, read a line, type a few words, speak while typing, then speak softly and a little louder. Skip the typing if you don’t use a keyboard.
2. Check the room, voice and peak levels. If the mic clipped, lower its hardware gain or move back and choose **Try again**. The suggestions explain changes to input volume, noise suppression and the voice threshold. Push to talk keeps its key and threshold.
3. Play **Current** and **Suggested**. Both use the same five short excerpts through the call’s Opus codec with voice effects off. Listen for key taps and the start of quiet words.
4. Choose **Apply** to save the suggested settings for this microphone. With voice activity, this sets a measured, fixed threshold. **Cancel** leaves your tuning alone. **Forget** in Devices restores the settings you used before calibration.

<img src="docs/soundcheck-start.png" width="48%" alt="The private Soundcheck setup and Start button" /> <img src="docs/soundcheck-results.png" width="48%" alt="A Soundcheck result with mic levels, three suggestions, two playback buttons and Apply" />

The check runs locally. No recording is sent to a server or saved to disk. Closing Soundcheck or trying again discards the take. Haven recognises the microphone by the name your system reports, including when selected through **System default**. Two devices with the same name share a profile. If you only want a quick playback outside a call, choose **4 s mic test** in Devices.

## Voice changer

Right-click the mic beside your name to switch effects or choose **Off**. For a private preview, choose **Adjust and test** or go to **Settings → Voice & audio → Effects**. You can also search settings for a preset by name or click the active effect in a call.

<img src="docs/effects.png" width="655" alt="Voice changer with Neural Scouser selected, the pronunciation switch and private listening controls" />

| Group | What to try |
| --- | --- |
| Pitch | **Deep** and **Bright** move your voice down or up by 1–8 semitones. **Helium** raises it by 9–12 semitones. |
| Voices | **Girl** adds a higher, lighter tone. **Shrek** adds a low, rough ogre sound. **Scouser** opens a choice of **Classic** and **Neural**. **Monster** layers a growl under your voice. |
| Digital | **Robot** adds a metallic buzz, **Radio** narrows the frequency range, **Alien** sweeps the pitch and **8-bit** adds arcade crunch. |
| Space | **Chorus** doubles your voice, **Echo** adds two fading repeats, **Ghost** adds high reflections and **Underwater** muffles and wobbles your voice. |
| Neural | **Ember** sounds warm and low, **Iris** higher and clearer, **Titan** deep and steady, and **Pixie** bright and animated. |

**Scouser → Neural** adds a rising lilt. Leave **Change pronunciation** on and try **100% Strength** for a broader Liverpool sound. Record “Turn back at the first bus stop” and replay it at the default **90%** and at **100%**. Listen for the vowels in *first* and *bus*, the end of *back* and the rise on stressed syllables.

Pronunciation is experimental. It adds 30 ms of lookahead and can miss a sound or make two words sound alike. The result depends on your voice and starting accent. Turn the switch off to keep just the neural voice and lilt, or choose **Classic** for the original pitch effect.

Choose **Hear myself · 2 s** to listen privately as you change effects. You’ll hear what you said two seconds ago. Use headphones to avoid feedback. For a direct comparison, choose **Record 4 s**, try an effect and choose **Original** to replay the same take unfiltered. Use the trash button or leave the tab to discard it. Both tests mute your mic in a call and leave it muted until you unmute.

**Girl** and **Shrek** also have a pitch slider. The other character, digital and space effects have a strength slider. Each preset keeps its own adjustment until you reset all effects or quit. Restarting always starts with **Off**.

Neural voices use the bundled [FARGAN vocoder](https://jmvalin.ca/papers/valin_fargan.pdf) to synthesise speech locally. The [pronunciation model](tools/pronunciation/README.md) detects short speech sounds without generating a transcript. No model download, cloud voice service or server change is needed. Effects run after noise suppression and voice trigger detection, before soundboard mixing. Muting or releasing push-to-talk cuts off delayed audio immediately.

## Call quality

**Speaking while muted** · Under [Voice & audio → Input mode → Voice activity](docs/input-mode.png), turn on **Warn me when I speak while muted**. It starts off. While you’re muted in a call, this keeps the mic open for a local speech check. Muted audio stays out of the call, soundboard triggers and clips. You can dismiss the reminder or choose **Unmute**. On another server, choose **Back to call** first. The check pauses while deafened, using push-to-talk, sharing your screen, in Streamer Mode, testing your mic privately or recovering from a device loss. Other voices near your microphone can trigger it.

Open [Settings → Voice & audio → Call mix](docs/call-mix.png).

- **Lower soundboard volume during speech** is on by default. When you or someone you can hear speaks, clips you play fade to 25% amplitude (about −12 dB) in your headphones and in the call. They fade back up after speech. Haven cannot separate clips already mixed into another caller’s microphone stream.
- **Lower other apps when people speak** starts off. On Windows and Linux, set a reduction of 10–90%. Changing an app’s volume overrides the reduction. Linux needs `pactl` with PulseAudio or PipeWire’s PulseAudio service. On macOS 14 or newer, choose Light, Medium or Strong with a supported default output. If macOS voice ducking is unavailable, the call continues at normal volume.
- **Automatically balance voices** starts off. Enable it to soften loud incoming voices and lift quiet ones on your device. Your individual volume settings still apply.
- If your mic or output device disconnects, Haven shows an alert and mutes your microphone. **Also deafen on disconnect** is optional and starts off. Haven looks for the same device to return. To switch, open **Devices**, choose a replacement and use **Retry selected devices** if needed. Your mic stays muted until you unmute.

Right-click a caller in the channel list to change their volume or mute them just for you. Click the speaker again to restore their level, or use the reset arrow for 100%. Haven remembers these choices locally for your account on this server.

Open **Settings → Voice & audio → In call** to adjust everyone’s volume and check incoming audio for each participant. During a call, choose **⋯ → Call health** to open this tab directly. Choose a caller, then select **Latency**, **Packet loss** or **Jitter** to chart the last minute. Hover the chart to read an earlier value. Changing callers or closing the panel clears its history.

Each caller has a separate audio connection. If one stalls, Haven Native retries that connection up to three times while the rest of the call continues. **Call health** prioritises callers with an interrupted connection and [shows when Haven is reconnecting](docs/call-reconnecting.png). If the caller is still unavailable after three retries, try rejoining voice. Muting or staying quiet won’t trigger a retry.

![Call health showing latency, packet loss and jitter for a fictional caller](docs/call-health.png)

*Sample readings. [See what happens when packets go missing.](docs/call-loss.png)*

Latency is the latest round trip over the existing WebRTC connection. Blank readings mean there’s no recent sample. Hover a participant’s status for recent packet gaps, reordering and jitter. A gap counts even when Opus repairs it. The indicator updates as packets arrive and clears after a pause. It measures the sound coming to your device. It can’t tell you how others hear your microphone.

## Push to talk in games

Select **Settings → Voice & audio → Input mode → Push to talk** and enable **Use push to talk in other apps**. Choose an unused function key from **F1** to **F11**. Haven reserves it during a call on your active server. Push to talk takes priority over the same wheel shortcut. If another app already uses the key, choose a different one. On Linux, global shortcuts require X11.

Hold to speak and release to stop. A single press lasts up to 60 seconds. Muting, deafening, opening a dialog or switching servers stops transmission. Press again when ready. Leave the option off for a key that works only while Haven has focus.

[Input mode and noise suppression](docs/push-to-talk.png)

## Notification sounds

**Settings → Notifications** has a **Notification sounds** switch, volume control and nine categories. Pick any of the 24 cues and press Play to hear it locally, even when the category is off. Ordinary channel activity starts off. DMs, mentions, replies and calls are on. A send sound waits for the server to echo your message.

Incoming DM calls have **Answer**, **Decline** and a local dismiss button. Ringing never opens your microphone. Answering uses your existing voice settings. Do Not Disturb silences incoming alerts. Mutes and silent messages are respected, and bursts of activity are rate limited.

The sounds were made with [ElevenLabs](https://elevenlabs.io). They are embedded in the client, use the selected output device and never enter the soundboard or voice send path.

<img src="docs/notifications.png" width="760" alt="Local sound settings with a master switch, volume and individual previews" />

## Soundboard in calls and games

Open **Soundboard** from the call controls or press **Alt+Shift+S**. The [Sounds list](docs/soundboard.png) opens first. **My wheel** arranges slots, **In game** sets up the overlay and shortcut, and **Triggers** links words to clips. Use **Ctrl+F** (**⌘+F** on macOS) in Sounds to search. **Enter** opens a folder or selects a sound. Use **Play** to start it.

In **Sounds**, a name like `Games - Reactions - Laugh` puts **Laugh** inside **Games → Reactions**. Keep the spaces around the dash. **Air-horn** stays one title. Click a folder to browse, use the back arrow to go up or search across all folders.

Choose **New folder**, enter a name and select **Create folder**. In the empty folder, choose **Move sounds here**, select your clips, then choose **Move here**. Choose **Add sounds** to add more later.

Open **⋯** or right-click a sound and choose **Move to folder…** to move it, return it to **Server sounds** or restore its original folder. The same menu has wheel assignments. Remove an empty personal folder with the bin icon. These choices belong to your account on this device and server. They leave everyone's shared sound names, edits and triggers alone.

Pin a folder to any free or occupied slot and open it from **My wheel**. In a game, hold the shortcut and point at the folder briefly, then move to a sound and release. A number key opens a folder immediately. Inside, **8** returns, and **7** turns the page when labelled **Next page**. Releasing over a folder plays nothing. Existing saved wheels keep their assignments.

<a href="docs/folder-root.png"><img src="docs/folder-root.png" width="31%" alt="Local folders and sounds in the server library" /></a> <a href="docs/folder.png"><img src="docs/folder.png" width="31%" alt="Sounds and a nested folder inside Reactions" /></a> <a href="docs/folder-wheel.png"><img src="docs/folder-wheel.png" width="31%" alt="Reactions on the soundboard wheel with Back in slot 8" /></a>

Each sound has a **Play** button. Check the destination above the list. While you’re unmuted in a call that allows sounds, Play sends to the call and the headphones button previews privately. Outside a call or while muted, Play is private. WebM and Ogg recordings with Opus audio are supported. Only the first 30 seconds of longer recordings play.

On **My wheel**, **Play to voice** folds the wheel back into the soundboard button once playback starts. During playback, click the stop square in the call controls to cut the sound short, or right-click it to reopen the library. The ring shows how much time is left. With **Reduce motion** enabled, the stop square stays still.

Choose **Edit** (the pencil in a narrow window) to trim a sound and adjust its volume on **This device**. Reset and save to restore playback. With Manage Soundboard permission, **Server** changes the name or volume for everyone. To replace uploaded audio, trim it or choose another file, then confirm **Replace**. **New copy** preserves the original. Built-in recordings can be copied or adjusted in volume.

With **Manage Soundboard** permission, choose [Add sound](docs/add-sound.png) above the list. Choose **Record mic** to record a new clip. In a call, choose **Mute & record**. The recording uses your input settings and active voice effect. It captures up to 30 seconds from your microphone, with a live waveform. Choose **Stop & trim** or **Cancel**. Your mic stays muted in the call until you unmute.

Haven Native selects the audible part of the take. Drag either handle to bring back quiet edges. **Trim silence** also works on a selected section of an imported file. Give the clip a name and preview it before choosing **Upload sound**. The raw take stays in memory. Closing the recorder or switching servers during capture cancels it.

[One-click playback](docs/play.png) · [Edit a sound on this device](docs/edit-sound.png) · [Trim on a small screen](docs/record-trim.png)

In **Sounds**, select a clip and choose **Place on wheel** (**Add to wheel** in a small window). Use **Move on wheel** to change its slot. Haven saves the eight slots and playback volume separately for each server and account. You can rearrange them under [My wheel](docs/my-wheel-light.png). **Stop** ends playback.

![Haven Native showing a waveform with a selected region, start and end times, volume and a private preview](docs/editor.png)

For a file, choose **Add sound → Choose audio**. The file can be up to 5 minutes and 32 MiB. Drag the handles or type start and end times, set the clip volume and preview the selection. The editor fits the selection to the server’s file size limit and the client’s 30-second playback limit. **Upload sound** shares the selected audio with the server.

<img src="docs/my-wheel.png" width="720" alt="My wheel with a searchable sound library, pinned folders and numbered slots" />

Enable the optional overlay under **In game**. The wheel opens in the centre of the display under your pointer with a transparent background. Hold **Alt+Q** (**Option+Q** on macOS), point towards a sound and release. Return to the centre to cancel. If the game captures the pointer, press **1–8** while holding the shortcut, repeat a number to cancel or press **0** to stop. Keep the **In game** tab open to practise privately. Close the soundboard and join voice to share while unmuted. You can change the shortcut and wheel size.

Open **Settings → Shortcuts → Set wheel shortcut** or **Soundboard → In game**. Choose **Record shortcut**, hold any modifiers, press a key or mouse button, then choose **Use**. **Esc** cancels and **Reset** restores the default. The recorder accepts a single held combination, including [Ctrl + Mouse 4](docs/wheel-shortcut.png), either side button or modifiers alone. Operating systems reserve some keys. Mouse clicks also go to the game. Primary and secondary click bindings only activate outside Haven.

Use a windowed or borderless game. Exclusive fullscreen and some games can hide the overlay. On Linux, global shortcuts require X11. You can still use the soundboard inside Haven on Wayland.

### Voice triggers

Play a sound hands-free when you say a particular word or phrase. Triggers start off and work independently of the in-game wheel.

1. Open **Soundboard → Triggers → Add trigger** and choose a sound from this server. You can select a sound in **Sounds** first.
2. Choose **Match words** and type two or three distinct English words like “drum roll”. This works offline without training. For a nickname, a different language or a phrase that’s hard to catch, choose **Use recordings**, give it a name and record three examples. Use **Keep example** to teach up to two more variations.
3. Start with **Balanced** and **Test privately**. Try **More** for missed words or **Strict** for accidental plays. Choose **Save & enable**. Recording or testing in a call mutes you and leaves you muted. Unmute when you’re ready.

<img src="docs/voice-trigger-setup.png" width="390" alt="Matching the words Drum roll to a sound with Balanced sensitivity" /> <img src="docs/voice-triggers.png" width="390" alt="Three voice triggers with individual switches, Edit, Delete and Pause all" />

Only your live microphone in a soundboard-enabled call feeds the matcher. With push-to-talk, hold the key through the phrase. Matching happens before voice effects. The call hears your mic with the selected effect and the matched sound with its own trim and volume settings. Triggers wait at least 2.5 seconds between plays. Use **⋯ → Pause voice triggers** in the call or **Pause all** in the soundboard. Resume when you want them back.

Use the pencil to change a sound, test it again or retrain the phrase. Each account can keep up to eight triggers per server on this device. Haven stores the name or typed phrase, sound path and any learned voice patterns in the local profile. It discards the training audio and sends no samples to a speech service. Deleting a trigger removes its saved patterns.

Short words, similar phrases and speech embedded in sentences can miss or fire the wrong clip. The matcher doesn’t listen to the incoming call mix or verify a person’s identity. A nearby speaker, echo or recording picked up by your mic could trigger a sound. Headphones help.

## Saved sign-in

Each server gets a separate session in the system credential store (Windows Credential Manager, macOS Keychain or Linux Secret Service). Sign out or remove the server to forget the session. If the session expires or the credential store is unavailable, sign in manually. Haven Native saves neither your password nor an unlocked encryption key. After reopening, you may need to unlock **Encryption** in a private conversation.

## Direct messages

Choose **+** beside Direct Messages or open a profile to start a conversation. Signing in normally unlocks your password-protected key backup. If you use a separate passphrase or an older password, open **Encryption** in the conversation and unlock it there. New accounts must opt in to creating a key. No backup is replaced on a failed unlock.

Haven Native supports encrypted one-to-one messages, replies, edits, attachments and signed messages in existing groups. Open **Encryption** to set up group signing or share a new group key after membership changes. The client remembers key fingerprints per account and server. If a contact’s keys change, verify the displayed information with the person over a trusted channel before accepting it. Messages from before you joined, unavailable backups and messages with unverifiable keys can stay locked.

Private conversations use local search over loaded messages. Public links and remote images use Haven’s preview and media services, with [optional provider lookups](#interactive-link-previews). Private and encrypted conversations do not automatically send pasted links for previews. Server policies can disable these services.

## Updating

Open **Settings → Startup & updates** in alpha.8 and later, **Settings → Updates** in alpha.5 through alpha.7 or **Updates** in alpha.2 through alpha.4. Enable **Include pre-releases** and choose **Check for updates**. If automatic downloads are off, choose **Download update**. Automatic checks contact GitHub at startup and every six hours.

For older versions, [download the build for your system](#choose-a-build) and install it manually once. The updater skips builds with the same version number. If you have a development build of alpha.14, download the release directly.

**Install and restart** verifies the signed manifest, version, platform, size and SHA-256 digest, then tests the new executable before replacing the old one. Finish any calls and save drafts before restarting. Use a writable app folder on macOS, the per-user installation or portable executable on Windows, or a writable binary on Linux. For managed Linux installations, download and install the new package from Releases.

## Themes and plugins

**Plugin security update** · Alpha.12 and later include the patched QuickJS bindings for [RUSTSEC-2026-0709](https://rustsec.org/advisories/RUSTSEC-2026-0709.html). [Update Haven Native](#updating) before enabling new scripts.

Open **Settings → My account → Themes & plugins**. Choose **All**, **Dark**, **Light** or **Editor** to browse 18 built-in palettes. Each tile previews the chat, navigation and accent colours. Click a tile to apply it. The current theme has a checkmark. [Darcula and Dracula](docs/themes-darcula.png) are separate choices alongside Nord, Gruvbox and both Solarized themes.

<img src="docs/themes.png" width="720" alt="Theme picker with native chat previews and a checkmark on the active palette" />

The same dialog includes the server catalogue and local imports. The client reads Haven colour and size variables from `.theme.css` files and provides native versions of selected layouts. Styles that depend on web page selectors or CSS animations will look different.

To try a local script, import [ChannelNote.plugin.js](examples/ChannelNote.plugin.js), select **Review**, inspect the source and choose **Enable this version**. Use **Plugin actions → Draft a channel note** in a public channel. Review the draft before sending.

- Scripts run in separate QuickJS processes with execution and memory limits. Enable only scripts you trust. A changed script needs fresh approval. **Safe mode** or the `--safe-mode` launch flag disables extensions.
- The [compatibility API](src/extensions/api.js) exposes account ID and username, public channel metadata, up to 100 recent messages in the selected public channel, selected events, local plugin data, message badges and draft actions. The client keeps approvals and plugin data per server and account. Imported files stay on your device.
- Server-side bots continue to run on Haven. Plugins that require a full browser DOM, unrestricted socket writes, Node.js or direct access to the microphone need adaptation. No game store is included.

## Alpha coverage

Channel chat includes history, search, drafts, typing indicators, pins, a member list, uploads, downloads and image previews. The client caps attachment transfers at 32 MiB. The server can impose smaller limits.

Forums are read-only. Use another Haven client for creating and managing groups, recovery of lost keys, registration, SSO, webcams and SFU calls. This alpha has no acoustic echo cancellation. The encryption implementation has interoperability tests and has not undergone an independent audit.

Tests use a disposable Haven 4.32.0 server, native peers and headless Chrome. Browser cases include sharing in both directions, adding a share to a call, joining late, delaying Watch, a delayed stream ID, a lost offer and sharing a camera alongside a game. They check the decoded VP8 picture and distinguish Opus microphone audio from the game. The message tests also check compatibility with Haven 4.32.0’s direct and group message code. Hardware microphone quality, internet calls, TURN connectivity and overlay behaviour in individual games still need field testing.

See [feature ideas saved for later](docs/ideas.md) or use `$haven-ideas` in Codex to brainstorm from this checkout.

## Build and test

Start with the [contributor guide](CONTRIBUTING.md) for Windows, macOS and Ubuntu setup, including the verified speech library. You can [render Call health](CONTRIBUTING.md#preview-call-health) with simulated readings before connecting to a server.

The [feature guide](docs/adding-features.md) maps controls to Rust modules and focused tests. It includes a small first change you can try locally. For a fresh coding session, open the repository root and start with [AGENTS.md](AGENTS.md).

After setup, run the local checks with stable Rust.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
```

Launch the client with `cargo run --locked`. It uses your usual desktop profile.

Use [`$haven-dialogs`](.agents/skills/haven-dialogs/SKILL.md) in Codex for menus and modal forms. [Preview the dialogs](CONTRIBUTING.md#preview-dialogs) with fictional data at two window sizes. For new interactions, [`$haven-animations`](.agents/skills/haven-animations/SKILL.md) covers the shared native timings, accessibility and checks for stable message positions and idle rendering.

### Dependency checks

[OSV-Scanner](.github/workflows/osv.yml) runs before the Rust checks and again before any release or manual build. The workflow verifies the scanner’s SHA-256 digest and checks every external version in `Cargo.lock`, including indirect and platform-specific dependencies. Any reported advisory, including unmaintained packages, or a deprecation flag blocks the build. An unavailable scanner, a warning or incomplete coverage also blocks packaging, signing and publication. Check the **OSV-Scanner** job log for affected versions and advisory links.

To repeat the check locally, use Python 3.11 or newer and [OSV-Scanner 2.8.0](https://github.com/google/osv-scanner/releases/tag/v2.8.0) on your PATH. The scan needs network access.

```sh
python3 -B -m unittest discover -s tests -p 'test_osv_gate.py'
python3 -B packaging/osv_gate.py
```

This check covers reports available to OSV for the locked Rust packages. The separate [speech library download](packaging/speech-libs.py) uses a pinned version and a checksum for each platform.

### Integration tests

On macOS or Linux, the [browser call test](src/loopback/browser.rs) also needs Node.js and Google Chrome. With the disposable server described below running, use `cargo test --locked haven_browser_shares_after_native_joins -- --ignored`. Chrome uses a temporary profile, the test server’s own voice module and synthetic media. The test joins an existing voice call, starts sharing from the browser and checks the decoded game picture, voice continuity and viewer list as the native client starts and stops watching.

With the same setup and three test accounts, run `cargo test --locked mixed_call_recovers_a_missing_browser_answer -- --ignored` to drop one browser reply as a third person joins. The test checks that all three callers hear both other microphones without rejoining.

The [live tests](src/loopback.rs) are opt-in. Use only a disposable loopback Haven server with no external ICE servers, three disposable accounts in a shared voice-enabled channel, stock extensions, test images, custom emoji and soundboard clips. They create keys and a group, change presence, send and delete messages, upload files and join voice. The admin and composer cases require a full administrator as the first test account and `HAVEN_TEST_ADMIN=1`. They edit a server setting, roles, invites, custom emoji and stickers on the disposable server. Set `HAVEN_TEST_PORT`, `HAVEN_TEST_LOGIN`, `HAVEN_TEST_SECOND` and `HAVEN_TEST_THIRD`. The last three values are paths to private login JSON files outside this repository. Run `cargo test --locked loopback:: -- --ignored --test-threads=1` against an idle test server. The suite pauses between groups to respect Haven’s limit of 15 new connections per minute. To test the signed download separately, set `HAVEN_VERIFY_RELEASE` to a published version without its leading v and run `cargo test --locked live_signed_release -- --ignored`.

See the [Rust checks](.github/workflows/checks.yml) for the separate Chrome media, Haven message, private session bus, credential store and audio mixer tests. For the message test, install Node.js, set `HAVEN_E2E_JS` to a trusted absolute path to Haven’s `public/js/e2e.js` beside `e2e-group.js` and run `cargo test --locked webcrypto_interop -- --ignored`. Chrome and Node.js are test tools only.

To check picture shapes on the disposable server, allow full member visibility and run `cargo test --locked people::avatar::tests::avatar_shape_round_trip -- --exact --ignored`. Two native clients verify that the second account’s change reaches the first. The test restores the original shape on success.

### Releasing

Update the stories in `src/desktop/news.rs`, their local screenshots and the reviewed version in `src/desktop/news/tests.rs` alongside the package version. Check the guide at both window sizes and use only sample data in screenshots.

Pushing a `v` tag matching the package version builds and tests four targets. The workflow publishes eight packages, checksums, third-party notices, `updates.json` and its Ed25519 signature together on GitHub Releases. Only the signing step receives the repository secret `HAVEN_RELEASE_SIGNING_KEY`. Forks need their own signing key and public key, and their own release URLs in `src/updates/release.rs`. Prerelease versions are marked as such. A manual workflow run only creates build artifacts.

[AGPL-3.0-only](LICENSE) · [Artwork and font credits](assets/CREDITS.md) · [Third-party notices](THIRD-PARTY-NOTICES.txt)
