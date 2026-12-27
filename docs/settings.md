# Settings and profiles

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Settings

Open the gear beside your name or press **Ctrl+,** (**⌘+,** on macOS). The left column stays in place as you scroll. In a small window, choose a page by its icon or open **☰** to see the labels. **Ctrl+F** (**⌘+F** on macOS) focuses search. Try “picture shape”, “Darcula”, “noise suppression” or “clear cache”. Press **Enter** to open the first match.

<img src="settings.png" width="760" alt="Settings with a searchable left column, profile, current theme and account controls" />

- **Personal** contains My account, Chat & privacy and Notifications. **Calls** covers Voice & audio and Call overlays. **This device** contains Shortcuts, Startup & updates and [Local hosting](hosting.md).
- Search for **Game Mode** or open **Call overlays** to enable [Haven Game Mode](calls.md#haven-game-mode). It pauses chat rendering and previews while you’re in a call and using another window.
- The group named after your server follows your current permissions. Someone who can only invite people sees **Invite links**. Moderators and administrators may also see [members](server-members.png), roles, media, AutoMod, integrations, audit logs and other server controls. Access and security, connectivity and server policies require the server’s administrator flag. Haven checks requests on the server.
- Review pending settings before saving. If your permissions change, the client clears the affected controls and reloads your access. See [server administration](administration.md) for roles, channel management, moderation and integrations.

The Haven icon in the system tray, or menu bar on macOS, restores a minimised window. In a call, its menu also offers mute, deafen, stop sharing and leave. Check the icon’s status under **Startup & updates**. Linux needs a desktop that displays StatusNotifier items.

Under **Startup & updates**, **Close to system tray** or **Keep running in the menu bar on close** keeps calls and a local server running after you close the window. Enable **Show unread indicator** for a combined count across servers. Streamer Mode hides the count. To exit completely, choose **Quit Haven Native** from the icon.

## Profile

Go to **My account → Edit profile & status**. Profile changes apply to this server. Open [Account security](account.md) separately for sessions, sign-in methods and recovery.

- **About** contains the profile text and status. On a member’s card, look for any badges, birthday and previous names the server makes available.
- **Pictures** lets you choose a photo, border or banner. Drag to position a crop, adjust zoom or remove the picture on save. **Adjust fit** changes the border’s placement. An unchanged animated original can include embedded metadata. Check the warning before uploading.
- **Colours** sets the banner colour and card tint. An uploaded banner covers its background colour.
- **Links** takes up to five labelled HTTPS links. Visitors can see each website’s address.
- **Activity** controls what others see for games and music. Save your sharing choices before adding a title. You can explicitly share a **Playing** or **Listening to** title until you stop or disconnect. When sharing app audio, choose **Use the app I’m sharing** to fill the title. While listening to your matched file, choose **Use this Listen Together track**. Review the title, enable sharing on save and save the profile. That title clears when the share ends or the track stops, pauses or changes. A new activity needs your permission again. Haven doesn’t scan other apps for your status.
- **Manage linked accounts** lists supported Steam, Spotify and Last.fm connections. Check the server and provider before opening a short-lived approval link in your browser. Last.fm uses a username. Wait for Haven to confirm the change. **Unlink…** removes a connection.

For a different identity on a channel post, choose **+ → Post as a persona** in the composer. Create or edit a persona, then select it for the post. Members can still see the underlying account. Select **Use my profile** to return to it. Deleting a persona requires confirmation.

### Profile picture shape

Open **Settings → My account → Edit profile & status** (or [Edit profile in a small window](profile-shapes-compact.png)). Choose **Circle**, **Rounded**, **Squircle**, **Hexagon** or **Diamond** under [Picture shape](profile-shapes.png). Check your photo in the preview and choose **Save changes**. **Cancel** leaves the previous shape in place. The shape also applies to initials, messages, member lists, call rosters and the speaker outline in the overlay.

## Reading

Choose **Chat & privacy → Reading**. Preview message text size, regular, semibold or monospace text, line spacing and letter spacing. High contrast, underlined links and larger buttons help with visibility and targeting. **Reset reading settings** restores the defaults. Your language choice is independent of these settings.

The **Interface language** preview covers sign-in, navigation, common chat and call actions, and parts of Settings. Choose **English**, **Español**, **Français** or **Deutsch**. You can search Settings for the name of any of these languages to switch back. Some dialogs, help and error messages remain in English. Haven keeps this choice on the device. Channel names, messages, commands and content supplied by the server keep their original text.

### Interaction animations

Reactions animate when Haven confirms your change. Try a laughing face, a heart or a flame. Pinning a message sends a small pin to the channel header. Profiles open from the avatar you clicked, and photos expand from their thumbnails and return there on close. The microphone slash follows your mute state.

Choose **Settings → Chat & privacy → General → Reduce motion** to skip these transitions on this device. Haven also follows your desktop’s reduced motion preference when available. The controls still work immediately.

## Desktop alerts

In **Notifications**, enable **Desktop alerts** to get a silent system banner for calls, DMs, mentions and replies when Haven is in the background. **Include other channel messages** is optional. Names and message bodies stay out of banners. Click one to return to Haven. Clicking a call alert never answers it. Reading a conversation clears its pending alerts. Do Not Disturb, Streamer Mode, screen sharing and notification mutes can suppress them.

Use the installed app on Windows or the app bundle on macOS and allow notifications if prompted. On Linux the notification service decides whether clicks are available. Sound settings are separate.

## Notification sounds

**Settings → Notifications** has a **Notification sounds** switch, volume control and nine categories. Pick any of the 24 cues and press Play to hear it locally, even when the category is off. Ordinary channel activity starts off. DMs, mentions, replies and calls are on. A send sound waits for the server to echo your message.

Incoming DM calls have **Answer**, **Decline** and a local dismiss button. Ringing never opens your microphone. Answering uses your existing voice settings. Do Not Disturb silences incoming alerts. Mutes and silent messages are respected, and bursts of activity are rate limited.

The sounds were made with [ElevenLabs](https://elevenlabs.io). They are embedded in the client, use the selected output device and never enter the soundboard or voice send path.

<img src="notifications.png" width="760" alt="Local sound settings with a master switch, volume and individual previews" />
