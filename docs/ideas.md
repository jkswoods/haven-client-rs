# Haven Native ideas

Unless marked as shipped, these ideas are parked for later and have no release date.

In Codex, use [`$haven-ideas`](../.agents/skills/haven-ideas/SKILL.md) in this repository for one pitch at a time. Say “next” to skip or “note that down, next idea” to save it and keep going.

## Haven Peek

See a teammate’s live perspective while playing on one monitor. Start from a screen share you’re already watching in Haven. Select the whole stream or draw a rectangle around something useful, such as a map, and show that area live in a small overlay.

- Hold a configurable shortcut to peek. Release to hide it. Double-tap to pin or unpin.
- Keep the overlay click-through during play. In adjustment mode, drag to reposition, scroll to resize, change opacity or reset the crop.
- Render from the existing decoded stream. No new peer connection, game detection, recording, library scan or server change. Close the overlay when watching ends or the stream disappears.
- Test with a browser sender and a single-monitor, borderless game. Check that peeking leaves the game focused and that a change in stream resolution preserves the selected region.

Explore a spectator grid for multiple streams after the single-stream interaction feels right.

## Haven Soundstage

Make overlapping voices easier to follow on headphones. Give each caller a stable place in a stereo mix on the listener’s device. Use the separate incoming voice streams before Haven mixes them together. Everyone else hears their own mix as usual.

- Start with automatic seating. Let the listener drag avatars around a small seating diagram, optionally remember positions and reset to the centred mix.
- Keep existing callers in place as people join or leave. Hold to focus on one caller, bringing them to the centre and gently lowering the others. Release to restore the mix.
- Offer a narrower spread for games. Leave game audio, soundboard playback, shared media and outgoing audio alone. Keep mono output centred.
- Compare the current mix, stereo seating and single-speaker focus using the same overlapping dialogue. Check that position changes are smooth, mute and volume controls still work and playback adds no extra buffering.

Keep it optional and local. No recording, tracking, extra peer connections or server changes. Explore binaural rendering with head-related transfer functions (HRTFs) later.

## Haven Rally

**Park until Haven has a mobile app with reliable notifications.** The point is to hear when friends are ready while away from the computer. A desktop-only alert would miss that use case.

- Choose **Notify me when…** on a voice channel. Ask for a headcount, a particular friend joining, a stream starting or the first person entering an empty room. Allow combinations such as “After 7 pm, when at least three people are in Gaming and James is there.”
- Set an expiry such as one hour or this evening. Send one alert with **Join call**, **Remind me in 15 min** and **Dismiss**. Never join automatically.
- Respect channel access and notification privacy. Avoid keeping an activity history. Verify how alerts would reach a backgrounded phone before deciding whether server support is needed.

## Haven Voice Lock

Help people who share a room keep other voices out of their microphone feed. Use an optional on-device speaker isolation model to favour the person who set it up. Let them use the same profile to reduce accidental soundboard triggers from nearby speech.

- Start with a short reading of about 15 seconds. Keep the profile on this device, offer a session-only profile that clears on exit and make deletion easy. Discard the setup recording after creating the profile.
- Offer a private **Hear what's being removed** test with sensitivity adjustment. Keep the preview out of calls, clips and soundboard triggers.
- Respect mute and push-to-talk. Keep processing local with no server changes or cloud uploads.
- Test overlapping speakers, similar voices, TV dialogue and speaker bleed. Measure missed words, unwanted activations, added delay and CPU use. Explain that the filter can make mistakes and cannot verify identity.

## Haven Cutouts

Turn a funny picture into a reusable sticker in a few seconds. Choose **Make sticker** on an eligible image or a selected video frame, remove the background on the device and preview the result. Offer an optional outline, shadow and caption.

- Drag the result into a draft or save it to a personal library on this device. Support folders, shortcuts and sticker pack import and export.
- Make the library available across servers. Send a transparent image through the normal attachment flow so standard Haven clients can display it. Respect upload permissions and size limits without requiring server sticker management rights.
- Keep creation and storage local. Exclude disappearing media and let the user review the destination before sending.

## Haven Anywhere

Open a compact native composer over the current app with a configurable shortcut. Search for a person or channel, see the destination and server clearly, then send or dismiss to return focus to the previous app.

- Use the shortcut while a notification is visible to reply directly. Keep the normal Haven window and its drafts undisturbed.
- Offer a desktop edge drop target for files and favourite conversations. Reuse the screenshot editor for region capture and annotation. Hold a shortcut to record a voice note, then release to preview.
- Let the user confirm the recipient and attachment before sending. Respect Streamer Mode, channel permissions and the usual encrypted DM path.
- Keep the overlay temporary and avoid clipboard monitoring. Use the existing Haven messaging protocol without server changes.

## Haven Studio

Design a theme directly on the running client. In **Design Mode**, click a panel or message to edit its appearance, drag panels to rearrange them and preview changes immediately. Allow undo and a full reset.

- Customise colours, gradients, backgrounds, transparency, blur, shadows, corner radius, fonts, icons, spacing, sidebar position and message bubbles. Offer performance controls for animated backgrounds and optional per-server themes.
- **Generate from wallpaper** creates a coordinated palette locally from a chosen image. Check text contrast against the resulting backgrounds and let the user adjust the accents.
- Share a portable, data-only theme as a normal chat attachment. A native preview card lets the recipient hold to try it across their client. Releasing restores the previous appearance. Only an explicit **Install theme** keeps it.
- Keep theme files separate from executable plugins. Support the existing Haven theme format where possible and require no server changes.

## Haven Workspaces

Let people drag a channel or control out of Haven into an independent native window. Snap panels together into a dashboard, move them between monitors and dock them back into the main window.

- Start with a gaming layout for a second monitor that combines a watched stream, chat, callers, individual volume controls and soundboard buttons. Explore DMs, pinned messages, the music queue, activity, notifications and plugin widgets.
- Save named layouts such as Gaming, Development, Streamer and Minimal. Restore each panel’s monitor, position, size and opacity. Bring panels back on-screen if a monitor is disconnected.
- Keep the layout local and independent of the visual theme. Apply Haven Studio styling across panels and respect Streamer Mode in every window.

## Stream Deck and other action button boards

Control Haven from physical buttons and dials while another app has focus. Support Elgato Stream Deck and explore other programmable button boards, including devices that send keyboard shortcuts. Make this usable independently of Workspaces.

- Map mute, deafen, push-to-talk, call volume, voice presets and workspace switching to controls. Support press, hold and release where available.
- Map individual sounds and soundboard folders to keys. Include a dedicated stop button and soundboard volume control. Respect mute, permissions and the active server when a binding is used.
- On devices with displays or lights, show actual call state, sound labels and playback activity. Keep these in sync when settings change in Haven.
- Keep bindings local. Test reconnects and unplugging a board while holding push-to-talk so the microphone cannot get stuck open.

## Haven Virtual Microphone

Offer **Haven Virtual Microphone** as an optional input in compatible games, streaming tools and other desktop apps, even outside a Haven call. For example, friends in Haven could hear the normal microphone while in-game proximity chat gets Neural Scouser on Mouse 5.

- Configure the Haven call and virtual output independently. Choose a voice effect, noise suppression, equalisation, local soundboard clips, voice triggers and push-to-talk for each destination.
- Show which outputs are live and offer a master mute. Let Stream Deck and other button boards control each route explicitly. Keep incoming callers, private previews and desktop playback out of the virtual microphone.
- Test simultaneous use, device changes, disconnects and restarts to prevent sending audio to an unintended output.
- Investigate virtual audio device support on each operating system, including Windows driver requirements. Keep processing local without requiring changes to Haven servers.

## Haven Automations

Build local rules with a visual **When → If → Then** editor. Pick an event, add optional conditions and choose one or more built-in Haven actions. For example, joining a busy voice channel could turn on Soundstage, open the Gaming workspace and lower notification volume.

- Offer temporary rules that restore previous settings when their conditions end. For example, enable Streamer Mode during a screen share. Respect manual changes made during the share and other rules that still need the same setting.
- Explore headset changes, friends joining voice, keywords in incoming messages and Steam links as triggers. Useful actions include switching devices, playing a local cue, showing a notification and saving a message to a collection.
- Include templates, import and export, and a local history explaining which rules ran and why. Let people review imported rules before enabling them.
- Use predefined actions without arbitrary scripts, new network connections or Haven server changes. Keep message contents out of the rule history.

## Haven Workshop

Browse, preview and install community creations from a catalogue inside Haven Native. Start with a public GitHub-hosted catalogue and review submissions through pull requests. Keep it independent of individual Haven servers.

- Include themes, client plugins, soundboard and notification packs, voice presets, sticker collections, workspaces, automations and Stream Deck profiles.
- Let creators publish collections that bring several components together. Show what will change, allow selective installation and let users restore their previous setup.
- Keep executable plugins separate from passive assets. Review plugin code separately and require explicit approval before enabling a version, including when it comes in a collection. Never enable code by installing a theme or sound pack.

## Haven Sampler

Capture a short sound from a chosen game or application and turn it into a personal soundboard clip. Enable capture explicitly for that app, show a visible indicator and keep only a short rolling buffer in memory. A shortcut opens the recent audio in a compact editor.

- Trim silence, preview privately and adjust speed, pitch, volume and effects. Explore optional speech isolation for clips with background music.
- Save clips in a local library alongside server soundboards. Organise folders, export packs and assign clips directly to the soundboard wheel.
- Allow playback in permitted calls without uploading the library to each server. Respect mute and soundboard permissions. Explore a separate route to Haven Virtual Microphone.
- Clear the buffer when capture stops or the selected app closes. If the platform cannot isolate that app, never fall back to recording the whole desktop.

## Haven Soundcheck

**Shipped in alpha.10** · [Setup, privacy and screenshots](soundcheck.md)

Offer a short, guided microphone setup for each input device. Aim for about 30 seconds. Measure room noise during a quiet pause, then ask for normal speech, typing while speaking and a change from quiet to loud speech.

- Check for clipping, keyboard interference and quiet words getting cut off. Recommend input gain, noise suppression and voice activation sensitivity, with a short explanation of each change.
- Let the user compare the same take with current and proposed settings through the call’s Opus codec. Keep the test private, process it locally and discard the recording afterwards.
- Change settings only on **Apply**. Remember the approved profile for that microphone and restore it when the user switches back to the device.

## Haven Game Mode

**First version in alpha.16** — [Haven Game Mode](calls.md#haven-game-mode) pauses the main chat view on focus loss during calls and releases media and plugin resources after a short delay. A separate voice process and hardware performance targets remain open.

Stay in voice while playing a game with a smaller CPU, memory and GPU footprint. Keep call quality, mute, push-to-talk, selected overlays, the soundboard wheel and active voice processing available. Keep controls accessible from the tray or a connected button board.

- Suspend chat rendering, animated media, background rich previews and unused plugins. Release image caches and restore the interface on demand without dropping the call.
- Investigate a separate voice process so a UI restart or crash need not disconnect a call. Keep the live mic state visible and give **Leave** and **Quit** unambiguous behaviour.
- Benchmark against the normal client on representative gaming hardware. For a basic voice-only session, explore targets of under 50 MB total RAM, under 1% CPU and near-zero idle GPU use with overlays off. These are goals to test. Measure all Haven processes together and check audio quality, hotkeys and recovery under load.

## Haven Passport

Move a personalised Haven setup to a new PC or restore it after a reinstall. Export selected settings to a single portable `.haven` file and preview the changes before applying them.

- Include themes, layouts, soundboard folders, favourites, wheel assignments, voice settings and effects, keybinds, notification preferences and supported plugin settings.
- Flag missing microphones, headphones and unavailable shortcuts during import. Let the user remap them or skip those settings.
- Offer automatic local snapshots before major configuration changes and a **Restore previous setup** action.
- Exclude passwords, authentication tokens and private message keys from exports and snapshots. Only include plugin settings explicitly identified as safe to export. Keep everything local, with no cloud account or server changes.

## Haven Dual Comms

Stop friends hearing the same voice twice when a game has proximity chat. Bind the game’s push-to-talk key or mouse button in Haven and save a different binding for each game.

- While held, pause outgoing microphone audio in Haven and show **Talking in-game** on the overlay. Optionally lower incoming call volume so game chat is easier to hear.
- On release, remove only the temporary changes. Respect Haven’s current push-to-talk state, mute, deafen and any manual volume adjustments. A key release must never undo a manual mute.
- Check that the game still receives the original input. Test lost key releases, focus changes and device disconnects. Keep this local without game injection, a virtual audio driver or server changes.

## Haven Clutch Mode

Hear footsteps and other game cues during a tense round without leaving the call. Press a configurable shortcut to quiet Haven for 30 seconds. Press again to end it early.

- Lower incoming call volume to 15% by default and temporarily stop Haven from lowering game audio. Let the user choose a teammate whose voice stays at its usual level.
- Silence notification sounds and hide pop-ups. Fade the call overlay down to a small countdown while keeping essential microphone and screen-sharing indicators visible. Leave the microphone state unchanged.
- Let the user adjust the duration and volume. Fade back to the previous mix when the timer ends, respecting any manual changes made in the meantime. Keep the effect local to the listener.

## Haven Quick Join

Join a friend’s game without switching away from the lobby. Recognise a clearly labelled lobby code in chat and show a temporary in-game card with the sender, code and a configurable copy shortcut.

- Use large, unambiguous characters so players can type the code if the game blocks pasting. Copy only on request and never monitor the clipboard.
- Offer **Join game** for recognised, supported invite links. Open the game only after an explicit choice. Expire old cards and hide them during screen sharing and in Streamer Mode.
- Add **Share lobby code** to the composer. Send an ordinary readable message so friends on other Haven clients can use it without server changes.

## Haven LogLens

Find the cause of a crash together in chat. Open an attached log or crash report in a native viewer, jump to the first exception and share the relevant lines without copying the entire file into a message.

- Colour-code errors, warnings and timestamps. Collapse repeated messages and stack traces, with an option to expand them. Let readers select lines and quote them in a reply to the original attachment.
- Before upload, flag potentially sensitive details such as access tokens and personal file paths. Let the sender review, redact and preview the exact copy to send. Leave the original untouched and explain that detection can miss details.
- Process files locally and send an ordinary attachment that other Haven clients can open. Extend the viewer to source code, configuration files and JSON.

## Haven Last One Out

Avoid leaving a live microphone or screen share in an empty voice channel. When the last other participant leaves, mute the microphone, stop screen sharing and play a quiet notification.

- Offer a configurable delay before disconnecting from an empty call. Cancel the countdown if someone returns. Distinguish a confirmed departure from a temporary loss of connection.
- If someone rejoins, offer **Resume conversation** and **Stay muted**. Never unmute automatically or override an earlier manual mute. Starting a new screen share always requires a separate action.
- Offer an optional **Away mode** that mutes the microphone and stops sharing when the computer locks. Keep both off after unlocking until the user chooses to resume.
