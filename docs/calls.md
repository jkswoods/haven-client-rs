# Voice calls

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## In a call

Look under a channel in the sidebar to see who is in voice before you join. Haven Native shows names and mute or deafen indicators when the server supplies them. If the server only shares a count, you’ll see that number. Viewing the list never opens your microphone.

After you join, five green bars beside a name in the sidebar and the game overlay follow that person's voice. The bars get taller with louder speech. Muted and deafened callers keep their status icons. With [**Reduce motion**](settings.md) enabled, the bars stay still while someone speaks.

The **soundboard button** in the call controls opens your sounds. **⋯** beside it opens **More call actions**. The same two icons appear in the compact header and the floating panel. Choose [**Share screen** or **Camera…**](screen-sharing.md), **Listen Together** or **Clip last 30s** when available. The menu also lets you stop sharing, buffering or playback. Hover an icon for its name.

<img src="floating-call.png" alt="Floating controls with microphone, headphones, soundboard, more and leave icons" /> <img src="floating-more.png" alt="More call actions showing Share screen, Clip last 30s and Stop buffering" />

Use the pop-out button beside **Leave call** to pin the floating controls. Drag the top of the panel to move it. By default the panel appears when you switch apps and stays out of full-screen games unless pinned. Closing the panel leaves you connected.

**Settings → Call overlays** previews a translucent list of callers. Outside a call, a short animation shows how speech looks. During a call, the preview uses your current participants. Choose a corner, size, opacity and whether to show only speakers. **Full screen** uses window dimensions, so it can also appear over a full-screen video. Choose **Other apps** for windowed games. The list hides during screen sharing in Haven. Exclusive full-screen games can block overlays. The in-game list requires X11 on Linux.

**Show messages from the call channel** is off by default. Turn on names and enable messages to see up to two short previews for seven seconds. Only eligible messages from the public channel you joined are shown. Private messages, disappearing posts and muted activity stay out. Sharing your screen or turning on Streamer Mode hides these previews.

[Call menu](call-menu.png) · [Compact window](call-compact.png) · [Overlay settings](call-overlays.png) · [Speaking animation](speaking-wave.gif)

### Save a moment to the soundboard

1. With **Manage Soundboard** permission, ask everyone in the call first. Other participants do not get an indicator. Select **⋯ → Clip last 30s → Enable for this call**. Buffering starts now. Earlier audio is unavailable.
2. A dot on **⋯** shows buffering is on. Select **Clip last 30s** again to open the [trim editor](call-clip.png). Adjust the selection and volume, listen privately and name your sound. Only **Upload sound** sends the selection to the server.
3. **Stop buffering** clears the rolling buffer. Deafening, leaving, losing access or someone joining also stops buffering. Discard a clip already open in the editor separately.

The buffer holds at most 30 seconds of incoming call audio in memory on this device. It respects local participant volumes and mutes. It excludes your microphone, desktop audio and local sound previews.

## Haven Game Mode

Turn on **Settings → Call overlays → Haven Game Mode**. It’s off by default. During a call, switch to a game or any other window, minimise Haven or send it to the tray. The main window stops drawing chat and loading previews as soon as it loses focus. You can still see your microphone, camera and screen sharing status if the window is visible.

![Game Mode with the microphone muted and a Return to Haven button](game-mode.png)

Your call, microphone effects, push-to-talk, [soundboard wheel](soundboard.md), selected overlays and tray controls keep working. Active screen sharing and camera capture continue. Messages still arrive and your existing notification settings apply. Game Mode uses window focus and call state, so it works without checking which games are running.

After two seconds away, Haven releases chat images from memory, stops the chat video player and closes client plugin workers. Caller photos in the overlay can switch to initials. Switch back to Haven or leave the call to resume. Your draft stays in place. Approved scripts start again and may lose temporary state. You may need to reopen a video. The [preview cache on disk](links.md#interactive-link-previews) stays intact.

## Join a large call

Right-click **Join voice** and choose **Join with server relay** for this call. A supported Haven server can forward your mic and any video or game sound you share. This saves upstream bandwidth when several people are watching. Use a server you trust with these streams.

An ordinary click uses the usual direct call path. Older participants and rooms without relay support can still use direct connections. The relay supports Opus and VP8. **Call health** can show loss and jitter on forwarded audio. A round trip to the relay would not measure the connection to another caller, so no peer latency is shown for those streams.

## Listen Together

Open **⋯ → Listen Together** to see the current track and queue. Use `/play` in the call’s chat to request a track. Move, shuffle, skip or remove entries where your server allows it. **Pause for all**, **Resume for all**, seeking and clearing the queue affect the room.

### Listen to a channel upload

In the public channel where you joined the call, post an audio file as a regular attachment. Use MP3, WAV, FLAC, M4A, OGG, Opus or AAC, up to five minutes and 20 MiB. Open **Listen Together → Add from chat…**, choose from your 24 most recent eligible uploads in the loaded chat and review the name. **Add to room queue** shares its name and existing attachment reference with the call. Some other clients can start playing it automatically.

When this entry reaches the front, choose **Play chat file** to download that one upload from Haven and listen in sync. Each person chooses for themselves. Haven Native checks the post and author in the open channel. Load the original post if it is missing. Voice notes, private channels, threads, spoilers, disappearing posts and sensitive messages stay out of the picker. Opening a different channel or removing or covering the original stops this playback.

### Listen with your own copy

Choose **Sync my file…** to follow along with your own copy, up to five minutes and 20 MiB. **My volume** affects only you. **Up next → My files** lets you match up to 12 upcoming entries. Each file plays locally once its entry starts, even if someone shuffles the queue.

- Use **Choose…** beside a track for a single file.
- For a playlist, choose **Match several…**, select your files and review the proposed tracks. Haven matches the filename without its extension to a unique title, ignoring letter case. Uncheck any tracks you want to skip, then choose **Use selected**. Duplicate names and different spellings need a manual choice.
- Use **Forget** to remove a match or **Forget upcoming** to clear the list.

If you queued a track and matched your copy, **Advance my tracks in this call** lets Haven move the room on when your file finishes. It starts off. With it on, a different file length from the one supplied by the room still requires **Skip for all**. The option affects your own tracks for the current session and sends a finish notice to the room.

**Stop listening** clears all your choices, including automatic advance. Deafening, losing your playback device, enabling Streamer Mode and leaving the call also clear them. Matching a local copy keeps its name and contents on your device. Haven Native never downloads a track from a streaming service.

<img src="listen-together.png" alt="Listen Together with the local volume, room controls and three queue entries" width="680" />

If you control the track, you can turn on **Use media keys for this track**. Play/Pause and Next will then control the whole room, including while you’re in a game. They apply while the call’s server is active. A desktop shortcut conflict or missing OS permission can prevent registration. On Linux use X11.

## Call quality

### If a headset goes silent

In the call, open [**Settings → Voice & audio → Devices**](call-devices.png). Check **Microphone** and **Speakers or headphones**, then choose **Restart audio** (the circular arrow in a narrow window). Haven reopens the selected devices without leaving the call or unmuting you. If a disconnect deafened you, undeafen first. Choose **Play test sound** to check playback and unmute when you’re ready.

On Windows 11, opening a Bluetooth Classic headset’s mic can [switch the headset into hands-free mode](https://learn.microsoft.com/en-us/windows-hardware/drivers/bluetooth/bluetooth-classic-audio). Sound quality can change, but other apps should keep playing. If everything goes silent, leave the call and reconnect the headset. To isolate the issue, keep the headphones selected for playback and try a laptop or USB mic for the next call.

### Microphone and playback

**Echo cancellation** · If other callers hear themselves through your speakers, try **Settings → Voice & audio → Input mode → Cancel echo from call speakers**. This optional filter uses recent audio played by Haven to reduce its return through the mic. It runs on your device. It cannot remove sounds from other applications. Headphones can help in a very reflective room.

**Speaking while muted** · Under [Voice & audio → Input mode → Voice activity](input-mode.png), turn on **Warn me when I speak while muted**. It starts off. While you’re muted in a call, this keeps the mic open for a local speech check. Muted audio stays out of the call, soundboard triggers and clips. You can dismiss the reminder or choose **Unmute**. On another server, choose **Back to call** first. The check pauses while deafened, using push-to-talk, sharing your screen, in Streamer Mode, testing your mic privately or recovering from a device loss. Other voices near your microphone can trigger it.

Open [Settings → Voice & audio → Call mix](call-mix.png).

- **Lower soundboard volume during speech** is on by default. When you or someone you can hear speaks, clips you play fade to 25% amplitude (about −12 dB) in your headphones and in the call. They fade back up after speech. Haven cannot separate clips already mixed into another caller’s microphone stream.
- **Lower other apps when people speak** starts off. On Windows and Linux, set a reduction of 10–90%. Changing an app’s volume overrides the reduction. Linux needs `pactl` with PulseAudio or PipeWire’s PulseAudio service. On macOS 14 or newer, choose Light, Medium or Strong with a supported default output. If macOS voice ducking is unavailable, the call continues at normal volume.
- **Automatically balance voices** starts off. Enable it to soften loud incoming voices and lift quiet ones on your device. Your individual volume settings still apply.
- If your mic or output device disconnects, Haven shows an alert and mutes your microphone. **Also deafen on disconnect** is optional and starts off. Haven looks for the same device to return. To switch, open **Devices**, choose a replacement and use **Retry selected devices** if needed. Your mic stays muted until you unmute.

Right-click a caller in the channel list to change their volume or mute them just for you. Click the speaker again to restore their level, or use the reset arrow for 100%. Haven remembers these choices locally for your account on this server.

Open **Settings → Voice & audio → In call** to adjust everyone’s volume and check incoming audio for each participant. During a call, choose **⋯ → Call health** to open this tab directly. Choose a caller, then select **Latency**, **Packet loss** or **Jitter** to chart the last minute. Hover the chart to read an earlier value. Changing callers or closing the panel clears its history.

In direct calls, each caller has a separate audio connection. If one stalls, Haven Native retries that connection up to three times while the rest of the call continues. **Call health** prioritises callers with an interrupted connection and [shows when Haven is reconnecting](call-reconnecting.png). If the caller is still unavailable after three retries, try rejoining voice. Muting or staying quiet won’t trigger a retry.

![Call health showing latency, packet loss and jitter for a fictional caller](call-health.png)

*Sample readings. [See what happens when packets go missing.](call-loss.png)*

Latency is the latest round trip over the existing WebRTC connection. Blank readings mean there’s no recent sample. Hover a participant’s status for recent packet gaps, reordering and jitter. A gap counts even when Opus repairs it. The indicator updates as packets arrive and clears after a pause. It measures the sound coming to your device. It can’t tell you how others hear your microphone.

## Shortcuts in games

Open **Settings → Shortcuts → Global call shortcuts**. Choose **Record** beside microphone or deafen and press a key combination. Pick one that does not conflict with the soundboard, screenshots or another app. These shortcuts are active during calls. On Linux, global controls require X11.

### Push to mute

Under **Settings → Voice & audio → Input mode → Voice activity**, choose **Push to mute → Set key**. Press a letter, digit, function key, Space or a supported mouse button, test it, then choose **Use**. Try your game’s team chat key. Holding it temporarily silences your mic in Haven. Releasing it leaves a manual mute or deafen in place.

### Push to talk

Select **Settings → Voice & audio → Input mode → Push to talk** and enable **Use push to talk in other apps**. Choose an unused function key from **F1** to **F11**. Haven reserves it during a call on your active server. Push to talk takes priority over the same wheel shortcut. If another app already uses the key, choose a different one. On Linux, global shortcuts require X11.

Hold to speak and release to stop. A single press lasts up to 60 seconds. Muting, deafening, opening a dialog or switching servers stops transmission. Press again when ready. Leave the option off for a key that works only while Haven has focus.

[Input mode and noise suppression](push-to-talk.png)
