# Shared media and image editing

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Send several files together

Drop files on a chat or use **+** to pick more than one. Use the arrows to select an attachment. Move it earlier or later, edit a photo, remove an item or set **Spoiler** on an eligible image. Where available, open **Tags** and separate the names with commas. Tags are searchable on the server and unavailable for encrypted messages. Send voice notes separately.

Haven checks the server’s count and upload limits before posting. The client accepts at most 50 attachments, 32 MiB each, with a 64 MiB limit on draft data held in memory. A server can set smaller limits. The files upload in order. One message goes out after all succeed. On failure, review the draft before retrying. The server may still hold individual files that uploaded earlier.

Photos and uploaded videos share one grid in the order they were sent. **Reveal** opens a covered attachment in place. After three rows choose **Show more** to expand the rest. A movie waits for you to press Play.

## Browse shared media

Click the **photos** icon near Search or press **Ctrl+Shift+G** (**⌘+Shift+G** on macOS). The grid starts at the newest loaded photos. Search by sender or filename, or choose **Load earlier** to include an earlier page of messages. Tabs appear when there is more than one kind of media. **Loaded messages** uses the history already on this device.

- **[Audio](shared-audio.png)** lists voice notes and supported recordings. Play privately, pause, seek or save a copy. Opening the list never downloads a recording.
- **Videos** includes supported uploaded videos. Select **Play video** or save a copy.
- **[Files](shared-files.png)** lists other uploads. Save a file to open it in a local app. Use the speech bubble to jump to the original message.

In an eligible public room, select **Whole channel** to query Haven’s index of photos, videos, audio, files and links. Search by name, author or `#tag`. This index omits some sensitivity flags. Haven Native shows a list without downloading the media. Open the original message to view it. The index is bounded to 10,000 entries. Use **Refresh channel index** after changes.

With permission to manage tags, open **Edit attachment tags** for the selected item. **Add tags** keeps the current set. **Replace tags** asks you to confirm before replacing or clearing it. Your server may accept only existing tags.

Open a photo from the grid or chat. Use **←** and **→** or the filmstrip to move between messages. Click to zoom, scroll to adjust and drag to pan. **Go to message** takes you to the original post. **Esc** returns to where you were reading. Use the photos icon to return to your filtered grid. Uploaded images have a save button. Linked images have a button to visit their source.

<a href="shared-media.png"><img src="shared-media.png" width="48%" alt="Photos in Shared media with a sender name under each thumbnail" /></a> <a href="photo.png"><img src="photo.png" width="48%" alt="Photo viewer with a filmstrip, zoom, save and Go to message" /></a>

*Sample posts with [Cosmic Cliffs](https://science.nasa.gov/asset/webb/cosmic-cliffs-in-the-carina-nebula-nircam-image/) by NASA, ESA, CSA and STScI, plus images credited in the [preview gallery](link-previews.md).*

The browser skips stickers, spoilers, locked files and disappearing messages. Decrypted conversation attachments stay on the normal encrypted download path. Direct image links appear only in public conversations and load through Haven’s media proxy. Streamer Mode closes the browser.

## Play an uploaded video

Choose **Play video** on a post or in Shared media. **Space** pauses or resumes. **←** and **→** move five seconds. Mute, deafen or close the viewer to silence playback. The viewer uses the normal attachment download, including decryption when required. A link preview such as YouTube opens the provider separately.

Playback is limited to self-contained files up to five minutes and 32 MiB. The viewer scales output to fit 1280 × 720. MP4 uses the system decoder on macOS and Windows. Linux playback and additional formats such as WebM need a local installation of FFmpeg and ffprobe. Haven looks in `/usr/bin`, `/usr/local/bin` and `/opt/homebrew/bin` on Unix, or `%ProgramFiles%\ffmpeg\bin` on Windows. Codec support varies, including audio support. **Save** remains available if playback fails.

## Edit an image before sending

Choose **+ → Take screenshot** or press **Ctrl+Shift+P** (**⌘+Shift+P** on macOS). Choose a window or display in the [system picker](screen-sharing.md). A single frame opens in the [screenshot editor](screenshot-editor.png). **Apply** attaches it to your current draft. Only **Send** posts it. **Cancel** leaves the draft alone.

To use the shortcut from a game, enable **Use this shortcut in other apps and games** in **Chat & privacy → Screenshots**. Select a chat that permits uploads and clear any existing attachment first. Capture is unavailable in Streamer Mode and while sharing a screen. Global shortcuts need X11 on Linux. If the soundboard uses the same key, it keeps priority.

Attach or drop a picture, or use **Ctrl+Shift+I** (**⌘+Shift+I** on macOS) to paste one. Click the thumbnail or **Edit**.

- **Crop** by dragging a frame. Move or resize it, or double-click to restore the whole picture.
- Drag **Cover** over details to remove them from the copy. **Arrow** points out a detail. Rotate, undo, redo or reset from the toolbar.
- Choose **Compact** to fit within 1920 × 1920. Opaque compact photos use JPEG. Full-size or transparent copies use PNG.
- **Apply** replaces only the draft. Check its dimensions and file size before **Send**. The original file is untouched. The edited copy has no embedded metadata and uses the normal encrypted attachment path in DMs.

Editing supports still PNG, JPEG, WebP and BMP images up to 23 megapixels, 12,288 pixels per side and 32 MiB. Animated images can be sent unchanged.

<img src="edit-image.png" width="760" alt="Local image editor showing an arrow over the harbour artwork" />
