# Soundcheck

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

Open **Settings → Voice & audio → Devices**, select your microphone and choose **Soundcheck**. You can also search settings for **sound check**. Use headphones if you’re in a call. **Mute and start** keeps your call mic muted during the check and afterwards until you unmute.

1. Choose **Start Soundcheck**. Over 27 seconds, pause for room noise, read a line, type a few words, speak while typing, then speak softly and a little louder. Skip the typing if you don’t use a keyboard.
2. Check the room, voice and peak levels. If the mic clipped, lower its hardware gain or move back and choose **Try again**. The suggestions explain changes to input volume, noise suppression and the voice threshold. Push to talk keeps its key and threshold.
3. Play **Current** and **Suggested**. Both use the same five short excerpts through the call’s Opus codec with voice effects off. Listen for key taps and the start of quiet words.
4. Choose **Apply** to save the suggested settings for this microphone. With voice activity, this sets a measured, fixed threshold. **Cancel** leaves your tuning alone. **Forget** in Devices restores the settings you used before calibration.

<img src="soundcheck-start.png" width="48%" alt="The private Soundcheck setup and Start button" /> <img src="soundcheck-results.png" width="48%" alt="A Soundcheck result with mic levels, three suggestions, two playback buttons and Apply" />

The check runs locally. No recording is sent to a server or saved to disk. Closing Soundcheck or trying again discards the take. Haven recognises the microphone by the name your system reports, including when selected through **System default**. Two devices with the same name share a profile. If you only want a quick playback outside a call, choose **4 s mic test** in Devices.
