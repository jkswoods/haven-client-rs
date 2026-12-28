# Screen sharing and cameras

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Share a game

1. [Join voice](calls.md) and choose **⋯ → Share screen**. Pick a window or display in the system picker. The moving preview is private. Check the call name at the top and use **Change source** if the picture is wrong.
2. For game sound, choose **Add app audio**. Start playback, choose the app making the sound, then select **Use app**. **The picture and sound are separate choices.** Leave audio off for video only.
3. Use **Check sound** while the game makes noise. The eight-second meter runs locally. **Stop test** ends it early. Nothing from the test goes to the call or a recording. If the app was silent, play something and retest or choose **Share anyway** to let sound start later. If the app failed to open, retest, change apps or remove app audio before starting.
4. Choose **Start sharing**. Haven waits for the server to accept the share. People already in the call and people joining later can watch it. Your microphone keeps its current setting.

![A private preview of the selected window, destination, quality and app sound](share-settings.png)

**Cancel** or **Esc** closes the preview. A child page returns to the preview first. An unconfirmed preview closes after 90 seconds. **Stop sharing** or **Ctrl+Shift+S** (**⌘+Shift+S** on macOS) in Haven ends both the video and its app audio. Leaving voice, disconnecting or switching servers also stops capture.

### Adjust a live share

The live bar shows where you’re sharing. The eye counts viewers when the server supplies a viewer list. A moving level meter means Haven is receiving sound from the app. It cannot confirm a viewer’s device or volume.

- **Pause** shows a pause image and silences the app. Your microphone and camera keep their own settings. Choose **Resume** when you’re ready.
- **Switch window** pauses the share while you pick a new window or display. Review the new picture, then choose **Switch and resume**. Viewers stay connected. The original app audio selection stays in place. Cancelling keeps the original share paused.
- **Mute app** silences the game while leaving the picture and your microphone alone. Choose **Unmute app** to restore it.
- **App audio → Change app…** pauses the share before listing applications. Choose **Switch audio**, then **Resume**. If you started with video only, start a new share to include sound.

**Stream quality** defaults to **Smooth** at 720p and 30 fps. Try **Detail** at 1080p for small text or **Save data** at 15 fps. The quality menu in the live bar changes resolution, frame rate and bitrate without interrupting the call. **Auto** chooses a target for the frame size and rate. Fixed targets range from 0.5 to 10 Mbps. Select 60 fps during setup and confirm the faster capture in the picker. A share opened at 30 fps can drop to 15 and return to 30. The maximum resolution is 1440p.

When sending video, the panel shows output dimensions, frames per second, encoded video bitrate per connection and time per frame. If there’s more than one connection, it also estimates total video upload. A direct connection counts once per peer and a relay counts once for everyone it serves. Both figures exclude sound, retransmissions and network overhead. Try a lower bitrate if the send queue is busy. Lower the resolution if encoding takes too long.

The encoder uses software VP8. These settings are ceilings. A large window, a busy game or multiple viewers can reduce the actual frame rate. Direct calls send a copy to each peer. A still screen refreshes once a second and new viewers can request a fresh picture. See the [desktop measurements](performance.md#sharing-a-desktop).

### Which audio is shared?

Haven sends one app as a separate mono track. Muting your microphone leaves the game audible. A browser can play several tabs through the same process. Close other tabs or choose video only if that would share something private.

**If viewers can see the game but hear nothing**

1. Play audio in the game. On Windows 11, open the [app picker](share-audio.png) and look for **Active audio session**. Some games use a different process from their launcher or window. Use **Refresh applications** if you started playback after opening the list. An active session can still be silent.
2. Look for **Sound detected** during the private check, or open the live audio control. **No signal** means Haven hasn’t detected sound for a few seconds. **Audio lost** means capture failed or the app closed. Choose **Retry audio** or **Change app…**. The video keeps going if audio fails. Haven never falls back to capturing the whole desktop.
3. If the meter moves, have the viewer open the stream and check the stream speaker, volume, deafen setting and browser tab’s sound. The microphone and screen have separate volume controls.

| Platform | Screen | App sound |
| --- | --- | --- |
| Windows | System picker | [Process loopback](https://learn.microsoft.com/en-us/samples/microsoft/windows-classic-samples/applicationloopbackaudio-sample/) on supported builds. This can include child processes. Haven lists active playback sessions across output devices before visible window owners. |
| macOS 14 or later | System sharing picker | ScreenCaptureKit. Other windows of the chosen application can be audible. Allow screen and system audio recording when prompted. |
| Linux | Desktop portal and PipeWire | Choose a playback stream on a local PulseAudio or compatible PipeWire Pulse server. Install `pactl` and `parec`. Unidentifiable streams are excluded. |

## Use your camera

1. In a call, choose **⋯ → Camera…**. Pick your device. **Refresh** looks for cameras you’ve just connected.
2. Choose **Preview camera**. Allow camera access if prompted. You can check the picture privately or choose **Cancel** to turn the camera off.
3. Choose **Start camera** to share with the call. Your microphone setting stays the same. Use **Stop camera** in the call or tray to stop just the video.

**Already sharing your screen?** The picker numbers the cameras so device names stay private. **Show camera names** reveals them on your screen. Choose **Open camera** to check the device, then **Start camera**. The preview stays hidden in case you’re sharing the entire display. If you want to check the picture first, stop sharing or start the camera before the screen.

The camera targets 640 × 480 at 15 fps. On Linux, choose a V4L2 device that supports YUYV video. If a camera disappears, Haven stops its feed. Select another device yourself. An idle camera preview times out after 90 seconds. Camera identifiers stay on your device and last only for setup.

## Watch with friends

Choose **Watch** or click **LIVE** beside a caller. If more than one feed is available, **Watch…** opens a list. You enter the viewer list only when you choose a screen. Your first screen opens in **picture-in-picture** over Haven.

![A movable picture-in-picture stream above chat](picture-in-picture.png)

- Drag the picture or title to move the player. With the picture or title focused, use the arrow keys for smaller adjustments. Drag the marked corner to resize it. Double-click that corner to reset the size. The player stays above the message box.
- **Expand video** or double-click the picture for the larger view. **Esc** or **Picture-in-picture** returns to the floating player. Use the chevron to hide the picture and keep listening. Show it again to request a fresh frame.
- **Dock above chat** puts the player in the conversation. Drag the divider underneath or focus it and use the arrow keys to resize. Double-click the divider to reset.
- In the larger player or separate window, **scroll over the selected picture** to zoom up to 4×. The magnifier jumps to 2×. Drag to pan or focus the picture and use the arrow keys. A small overview marks the visible area while you move. Double-click the zoomed picture to fit it again. Only your view changes.
- Use **Open video in a separate window** in the larger player or dock to watch outside Haven. Pin it to keep it on top. Double-click the title bar or a single fitted video to maximise or restore the window. Minimise it to return to picture-in-picture, or dock it above chat.
- Use the speaker to change game volume or **Mute stream** without muting the caller. Each open video remembers its volume when you change views. The caller’s local volume and mute still apply. Game audio stays out of voice clips and speaking indicators.

When other feeds are available, click the player title to open the video list. Choose up to four feeds together. Opening a second feed from picture-in-picture brings both into the dock. Select a tile to hear its shared audio. **Focus selected video** enlarges it. **Return to grid** restores equal tiles. Close one tile or stop watching all of them without leaving voice. If a viewer joins mid-share, Haven Native automatically retries an unanswered offer for the video and sound without restarting the microphone connection. **Retry video** requests a new picture if one is slow to arrive.

![A wide screen in focus with a second share and a camera below it. The example uses test images.](video-viewer.png)

[See video beside chat](screen.png) · [Call health and server relay](calls.md) · [Platform limits](compatibility.md)
