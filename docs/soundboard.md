# Soundboard

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Soundboard in calls and games

Open **Soundboard** from the call controls or press **Alt+Shift+S**. The [Sounds list](soundboard.png) opens first. **My wheel** arranges slots, **In game** sets up the overlay and shortcut, and **Triggers** links words to clips. Use **Ctrl+F** (**⌘+F** on macOS) in Sounds to search. **Enter** opens a folder or selects a sound. Use **Play** to start it.

In **Sounds**, a name like `Games - Reactions - Laugh` puts **Laugh** inside **Games → Reactions**. Keep the spaces around the dash. **Air-horn** stays one title. Click a folder to browse, use the back arrow to go up or search across all folders.

Choose **New folder**, enter a name and select **Create folder**. In the empty folder, choose **Move sounds here**, select your clips, then choose **Move here**. Choose **Add sounds** to add more later.

Open **⋯** or right-click a sound and choose **Move to folder…** to move it, return it to **Server sounds** or restore its original folder. The same menu has wheel assignments. Remove an empty personal folder with the bin icon. These choices belong to your account on this device and server. They leave everyone's shared sound names, edits and triggers alone.

Pin a folder to any free or occupied slot and open it from **My wheel**. In a game, hold the shortcut and point at the folder briefly, then move to a sound and release. A number key opens a folder immediately. Inside, **8** returns, and **7** turns the page when labelled **Next page**. Releasing over a folder plays nothing. Existing saved wheels keep their assignments.

<a href="folder-root.png"><img src="folder-root.png" width="31%" alt="Local folders and sounds in the server library" /></a> <a href="folder.png"><img src="folder.png" width="31%" alt="Sounds and a nested folder inside Reactions" /></a> <a href="folder-wheel.png"><img src="folder-wheel.png" width="31%" alt="Reactions on the soundboard wheel with Back in slot 8" /></a>

Each sound has a **Play** button. Check the destination above the list. While you’re unmuted in a call that allows sounds, Play sends to the call and the headphones button previews privately. Outside a call or while muted, Play is private. WebM and Ogg recordings with Opus audio are supported. Only the first 30 seconds of longer recordings play.

On **My wheel**, **Play to voice** folds the wheel back into the soundboard button once playback starts. During playback, click the stop square in the call controls to cut the sound short, or right-click it to reopen the library. The ring shows how much time is left. With **Reduce motion** enabled, the stop square stays still.

Choose **Edit** (the pencil in a narrow window) to trim a sound and adjust its volume on **This device**. Reset and save to restore playback. With Manage Soundboard permission, **Server** changes the name or volume for everyone. To replace uploaded audio, trim it or choose another file, then confirm **Replace**. **New copy** preserves the original. Built-in recordings can be copied or adjusted in volume.

With **Manage Soundboard** permission, choose [Add sound](add-sound.png) above the list. Choose **Record mic** to record a new clip. In a call, choose **Mute & record**. The recording uses your input settings and active voice effect. It captures up to 30 seconds from your microphone, with a live waveform. Choose **Stop & trim** or **Cancel**. Your mic stays muted in the call until you unmute.

Haven Native selects the audible part of the take. Drag either handle to bring back quiet edges. **Trim silence** also works on a selected section of an imported file. Give the clip a name and preview it before choosing **Upload sound**. The raw take stays in memory. Closing the recorder or switching servers during capture cancels it.

[One-click playback](play.png) · [Edit a sound on this device](edit-sound.png) · [Trim on a small screen](record-trim.png)

In **Sounds**, select a clip and choose **Place on wheel** (**Add to wheel** in a small window). Use **Move on wheel** to change its slot. Haven saves the eight slots and playback volume separately for each server and account. You can rearrange them under [My wheel](my-wheel-light.png). **Stop** ends playback.

![Haven Native showing a waveform with a selected region, start and end times, volume and a private preview](editor.png)

For a file, choose **Add sound → Choose audio**. The file can be up to 5 minutes and 32 MiB. Drag the handles or type start and end times, set the clip volume and preview the selection. The editor fits the selection to the server’s file size limit and the client’s 30-second playback limit. **Upload sound** shares the selected audio with the server.

<img src="my-wheel.png" width="720" alt="My wheel with a searchable sound library, pinned folders and numbered slots" />

### Use the wheel in a game

Open **Soundboard → In game** and turn on **Enable in-game wheel**. Leave that tab open to practise privately. Hold **Alt+Q** (**Option+Q** on macOS), point towards a sound and release. Return to the centre to cancel. Close the soundboard and join voice to share while unmuted.

On Windows, **Give the wheel focus in games** is on by default. When the foreground window covers its whole display, as in a borderless fullscreen game, the wheel opens there and asks Windows for focus while you hold the shortcut. If the cursor stays pinned, the focused wheel can still use mouse movement it receives. Release to return control to the game. Switching to another app cancels the selection. In a regular window, the wheel opens on the display under your pointer and leaves focus alone.

If the wheel says **Game has the mouse**, keep the shortcut held and press **1–8** to choose a slot. Repeat a number to cancel or press **0** to stop. If your game minimises or continues to move the camera in the background, turn off **Give the wheel focus in games** and keep **Use number keys on the wheel** enabled. Try a keyboard shortcut if the game uses your mouse button.

Open **Settings → Shortcuts → Set wheel shortcut** or **Soundboard → In game**. Choose **Record shortcut**, hold any modifiers, press a key or mouse button, then choose **Use**. **Esc** cancels and **Reset** restores the default. The recorder accepts a single held combination, including [Ctrl + Mouse 4](wheel-shortcut.png), either side button or modifiers alone. Operating systems reserve some keys. Mouse clicks also go to the game. Primary and secondary click bindings only activate outside Haven.

Use a windowed or borderless game. Exclusive fullscreen and some games can hide the overlay. On Linux, global shortcuts require X11. You can still use the soundboard inside Haven on Wayland.

## Voice triggers

Play a sound hands-free when you say a particular word or phrase. Triggers start off and work independently of the in-game wheel.

1. Open **Soundboard → Triggers → Add trigger** and choose a sound from this server. You can select a sound in **Sounds** first.
2. Choose **Match words** and type two or three distinct English words like “drum roll”. This works offline without training. For a nickname, a different language or a phrase that’s hard to catch, choose **Use recordings**, give it a name and record three examples. Use **Keep example** to teach up to two more variations.
3. Start with **Balanced** and **Test privately**. Try **More** for missed words or **Strict** for accidental plays. Choose **Save & enable**. Recording or testing in a call mutes you and leaves you muted. Unmute when you’re ready.

<img src="voice-trigger-setup.png" width="390" alt="Matching the words Drum roll to a sound with Balanced sensitivity" /> <img src="voice-triggers.png" width="390" alt="Three voice triggers with individual switches, Edit, Delete and Pause all" />

Only your live microphone in a soundboard-enabled call feeds the matcher. With push-to-talk, hold the key through the phrase. Matching happens before voice effects. The call hears your mic with the selected effect and the matched sound with its own trim and volume settings. Triggers wait at least 2.5 seconds between plays. Use **⋯ → Pause voice triggers** in the call or **Pause all** in the soundboard. Resume when you want them back.

Use the pencil to change a sound, test it again or retrain the phrase. Each account can keep up to eight triggers per server on this device. Haven stores the name or typed phrase, sound path and any learned voice patterns in the local profile. It discards the training audio and sends no samples to a speech service. Deleting a trigger removes its saved patterns.

Short words, similar phrases and speech embedded in sentences can miss or fire the wrong clip. The matcher doesn’t listen to the incoming call mix or verify a person’s identity. A nearby speaker, echo or recording picked up by your mic could trigger a sound. Headphones help.
