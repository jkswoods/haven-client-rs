# Getting started and updates

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

On Windows, run **Setup** to add Haven Native to the Start menu and create an optional desktop shortcut. The portable EXE runs directly from a writable folder. On macOS, drag the app out of the disk image before opening it.

## Get started

1. Enter your Haven server’s HTTPS address or an invitation link. Sign in or check the [joining options](account.md). Enter your authenticator code if prompted. The **+** in the left rail adds another server. Click a server icon to switch. Leave **Keep me signed in on this device** checked to restore your session after restarting.
2. Open a channel and use **Enter** to send or **Shift+Enter** for a new line. Use the **+** beside the composer to attach a file, or drop a file into the chat. Click a photo to enlarge it. Hover a message to reply or react. Photos and link cards reserve space as they load. Click an avatar to open a profile beside it.
3. In **Settings → Voice & audio**, choose devices, test your mic and speakers, adjust gain and sensitivity, or set up push-to-talk. **Input mode** includes on-device noise suppression. Try **Balanced** first, **Strong** for more noise reduction or **Off** for the original signal. Choose **Join voice** and allow microphone access when prompted. Headphones help reduce echo. Direct calls can reveal your IP address to participants. Haven Native honours the server’s relay policy.
4. In a call, use the **waveform** icon to open the [soundboard](soundboard.md#soundboard-in-calls-and-games). Use **⋯** beside it to [share your screen](screen-sharing.md) or [enable call clips](calls.md#save-a-moment-to-the-soundboard).

Use **Ctrl** on Windows and Linux or **⌘** on macOS with **K** to jump, **F** to search, **E** for emoji and **Shift+I** to attach an image from the clipboard. Type `:` for emoji suggestions or `@` for mentions.

## Saved sign-in

Haven Native starts reconnecting to the last selected server as the window opens. The three steps show when it reads your saved sign-in, connects to Haven and loads your channels. Choose **Cancel** or press **Esc** to stop without forgetting the sign-in. If the connection stalls, choose **Reconnect** to try again.

Each server gets a separate session in the system credential store (Windows Credential Manager, macOS Keychain or Linux Secret Service). Sign out or remove the server to forget the session. If the session expires or the credential store is unavailable, sign in manually. Haven Native saves neither your password nor an unlocked encryption key. After reopening, you may need to unlock **Encryption** in a private conversation.

## What’s new

Haven opens **What’s new** once when you launch a newer version. Use **Next** or the left and right arrow keys to browse. Select a screenshot to enlarge it. **Esc** returns to the guide or closes it. This release covers [speaking indicators, audio recovery and joining calls](calls.md). Choose **Open overlays** to preview the speaker list. During a call on the current server, **Open devices** and **Call health** lead to the matching controls. Streamer Mode hides these shortcuts. Opening the guide never joins a call or starts capture.

On a fresh install, or to revisit the guide, choose **Settings → Startup & updates → What’s new**. The screenshots and instructions are built into the app and work offline.

<img src="whats-new.png" width="760" alt="The alpha.19 guide showing the speaking indicator in the call overlay" />

## Start at login

Turn on **Settings → Startup & updates → Start at login** to open the normal Haven window when you sign in to your computer. The option is off by default. It applies to your computer account across all Haven servers, works before you connect and leaves **Keep me signed in** unchanged. Turn it off in the same place to remove the login item.

- **Windows** also offers the option on a fresh installation. If Windows pauses startup, check **Settings → Apps → Startup**. Reinstalling respects your choice.
- **macOS 13 or later** uses Apple’s Login Items. Move Haven Native.app to Applications first. If macOS asks for approval, use **Open Login Items** in Haven.
- **Linux** uses your desktop’s XDG autostart folder. For a portable Windows or Linux build, keep it in a permanent folder. If you move it, enable the option from the new location to switch copies.

[View startup and update settings](start-at-login.png)

## Updating

Open **Settings → Startup & updates** in alpha.8 and later, **Settings → Updates** in alpha.5 through alpha.7 or **Updates** in alpha.2 through alpha.4. Enable **Include pre-releases** and choose **Check for updates**. If automatic downloads are off, choose **Download update**. Automatic checks contact GitHub at startup and every six hours.

For older versions, [download the build for your system](../README.md#choose-a-build) and install it manually once. The updater skips builds with the same version number. If you have a development build of alpha.19, download the release directly.

**Install and restart** verifies the signed manifest, version, platform, size and SHA-256 digest, then tests the new executable before replacing the old one. Finish any calls and save drafts before restarting. Use a writable app folder on macOS, the per-user installation or portable executable on Windows, or a writable binary on Linux. For managed Linux installations, download and install the new package from Releases.
