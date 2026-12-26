# Screen sharing and cameras

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Share a game

1. [Join voice](calls.md), then choose **⋯ → Share screen**. Haven starts with video only. Your mic keeps its current setting.
2. Choose a **Quality** setting. The default is 720p at 15 fps. Try 30 fps for movement, or 1080p for small text. You can go up to 1440p and 60 fps. **Auto** sets the bitrate from the video size and frame rate. Fixed targets range from 0.5 to 10 Mbps.
3. For game sound, enable **Include sound from one app**. Choose the app that is playing audio. **This is a separate choice from the window you show.** Check both names. If you only want video, leave sound off.
4. Select **Choose screen…**. Pick a window or display in the system picker. Review the private preview, destination and audio source before choosing **Start sharing**. People joining the call later can also see and hear the share.
5. Choose **⋯ → Stop sharing** or press **Ctrl+Shift+S** (**⌘+Shift+S** on macOS) in Haven. To switch windows, displays or sound sources, stop and start a new share. Leaving voice, disconnecting or switching servers stops capture.

### Adjust a live share

Use the **sliders** beside **Stop sharing** to open **Stream quality**. Change resolution, bitrate or frame rate without leaving the call. Your starting frame rate sets the highest capture rate for that share. For example, after starting at 30 fps you can drop to 15 fps and return to 30 fps. Restart the share for 60 fps.

When sending video, the panel shows output dimensions, frames per second, encoded video bitrate per connection and time per frame. If there’s more than one connection, it also estimates total video upload. A direct connection counts once per peer and a relay counts once for everyone it serves. Both figures exclude sound, retransmissions and network overhead. Try a lower bitrate if the send queue is busy. Lower the resolution if encoding takes too long.

The encoder uses software VP8. These settings are ceilings. A large window, a busy game or multiple viewers can reduce the actual frame rate. Direct calls send a copy to each peer. A still screen refreshes once a second and new viewers can request a fresh picture. See the [desktop measurements](performance.md#sharing-a-desktop).

![Share settings with video quality and one game selected for sound](share-settings.png)

### Which audio is shared?

Haven shares the selected source as a separate mono track. Muting your microphone leaves the game audible. Stop sharing to end both the game picture and its sound. If an app is missing, start playback and choose **Refresh applications**. Haven never switches to recording the whole desktop if that source is unavailable.

| Platform | Screen | App sound |
| --- | --- | --- |
| Windows | System picker | Process loopback on supported Windows builds. Audio from child processes can be included. |
| macOS 14 or later | System sharing picker | ScreenCaptureKit. Other windows of the chosen application can be audible. Allow screen and system audio recording when prompted. |
| Linux | Desktop portal and PipeWire | Choose a playback stream on a local PulseAudio or compatible PipeWire Pulse server. Install `pactl` and `parec`. Unidentifiable streams are excluded. |

For example, selecting a browser can include sound from several tabs. Close other tabs or choose video only if that would share something private.

## Use your camera

1. In a call, choose **⋯ → Camera…**. Pick your device. **Refresh** looks for cameras you’ve just connected.
2. Choose **Preview camera**. Allow camera access if prompted. You can check the picture privately or choose **Cancel** to turn the camera off.
3. Choose **Start camera** to share with the call. Your microphone setting stays the same. Use **Stop camera** in the call or tray to stop just the video.

**Already sharing your screen?** The picker numbers the cameras so device names stay private. **Show camera names** reveals them on your screen. Choose **Open camera** to check the device, then **Start camera**. The preview stays hidden in case you’re sharing the entire display. If you want to check the picture first, stop sharing or start the camera before the screen.

The camera targets 640 × 480 at 15 fps. On Linux, choose a V4L2 device that supports YUYV video. If a camera disappears, Haven stops its feed. Select another device yourself. An idle camera preview times out after 90 seconds. Camera identifiers stay on your device and last only for setup.


## Watch with friends

Choose **Watch** or click **LIVE** beside a caller. Pick up to four videos, including someone's game and camera at the same time. Watching a screen adds you to the viewer list. Select a tile to hear its shared audio. Use the speaker beside the video controls to turn the game down or choose **Mute stream** without muting the caller. Each open video remembers your choice when you switch tiles. Closing the video resets its volume. The caller’s local volume and mute still apply. Other microphones stay in the call, and game audio stays out of voice clips and speaking indicators.

- Select a tile and choose **Focus selected video** to enlarge it. Haven arranges the other pictures below it or to one side, depending on the shape of the video and window. **Return to grid** restores the tiles.
- Use the window button to watch separately from chat. You can keep it on top or return it to chat. **Esc** exits the expanded view.
- Close one video or all of them to stop watching without leaving voice. If a picture is slow to appear, use **Retry video**. When a browser shares two feeds, Haven waits for enough information to tell them apart.

![A wide screen in focus with a second share and a camera below it. The example uses test images.](video-viewer.png)

[See video beside chat](screen.png) · [Call health and server relay](calls.md) · [Platform limits](compatibility.md)
