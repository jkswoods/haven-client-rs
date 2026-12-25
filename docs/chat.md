# Chat and the inbox

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Message tools

Click **+** beside the draft to open the [message menu](message-menu.png). The options depend on the conversation and your permissions.

- Attach a file, paste an image, record a voice note, find emoji, GIFs and stickers, start a poll, format text or insert a timestamp. GIF searches go through your server and its provider, including in a DM.
- **Disappearing message** sets a channel timer of 1 second to 24 hours from sending. In DMs, **Burn after reading** starts a 1–300 second timer when a recipient reveals the message. Recipients can still copy content. The native client excludes timed messages from local plugin history and speech.
- Choose **Send silently** or, where permitted, **Official message**. **Schedule message** opens Haven’s server queue. Schedule an eligible channel post 15 seconds to 30 days ahead, then edit or cancel it there. The app can be closed when it sends.

Choose a sticker to send it on its own. Your draft and any queued attachment stay in place. Stickers appear as images in chat.

Right-click a text field to cut, copy, paste, select all or undo an edit. Password fields hide cut and copy. The composer also offers **Paste image** when available.

Type `/` at the start of a draft to [browse commands](commands.png). Use **↑** and **↓** to move, **Tab** to complete, **Esc** to dismiss and **Enter** to send a complete command. The list includes built-ins like `/roll`, `/me`, `/spoiler`, `/poll`, `/time` and `/schedule`, plus bot commands that Haven advertises for that channel. `/play` submits to Haven’s music queue. Open [Listen Together](calls.md#listen-together) from the call menu to view or manage it.

Enable spoken `/tts` posts under **Settings → Notifications**. Playback uses the device’s speech engine for new messages in the channel you’re reading. It skips DMs, spoilers and silent posts. Type `/tts:stop` to stop playback locally. Linux needs `espeak-ng` or `espeak`.

## Write and reply

- Type `#` and part of a public channel name to see completions. In a bulleted or numbered list, use **Shift+Enter** to continue, **Tab** or **Shift+Tab** to change the indent and **Shift+Enter** on an empty item to end the list.
- Right-click a post. **Reply** keeps a reference to the original. Use the bell on the reply strip to turn off the author notification for that reply. **Quote** appends the text to your current draft. Quoted mentions do not ping again.
- For an eligible public post, choose **Copy message link**. Links to available messages and channels on the same server open inside Haven. Private and disappearing posts have fewer actions.
- Choose **Start thread** or **Open thread** to reply separately. See [threads, forums and calendars](discussions.md) for the other channel types.
- Interactive bot replies can include buttons, menus, choices, progress and forms. Review the action before submitting a form. A bot can receive the information you give it. Use [Encryption](direct-messages.md) to resolve a locked bot conversation.

## Content warnings

Choose **Mark as sensitive** on your post, or where your moderation role permits it. Other people see a cover until they choose **Show**. **Hide sensitive content** covers it again just for you. **Remove warning** asks the server to change the mark for everyone. A moderator’s mark may require a moderator to remove it.

Some versions of Haven omit the warning from searches, pins and reply excerpts. If the client cannot check the original, it withholds the text. **Preview text** is a deliberate peek at an unchecked excerpt. It can include sensitive words. To see media and the original warning, open the post.

## Find a message

Open Search and choose **Search filters and sort**. Narrow the results by author, date, pinned state, attachment type, tag or channel, or look for mentions of you. Choose **All channels** to search public channels together. Use **Choose channel…** for another room or **This channel** to return to the room you’re in. Switching between them keeps the other filters. Sort by relevance, newest or oldest. Use **Previous** and **Next** to page through results. Selecting a result takes you to the post. Direct messages use only loaded history.

Open **Pinned messages** and choose **Pop out pins** to keep one public list above another channel. Choose **Refresh** to check for changes. Use **Back** and **Forward**, your mouse’s side buttons or **Alt+←/→** outside the editor to revisit recent channels, forum topics and threads. A mouse button assigned to push to mute or the soundboard wheel keeps its call action. History stays in memory and skips rooms you can no longer access.

## Organise the sidebar

Right-click a channel or DM. **Arrange my sidebar** changes your account’s order. Move channels and categories, or order DMs by **Most recent**, **Alphabetical** or **Manual order**. **Pin conversation** keeps a DM near the top. Choose **Use server order** to go back. To rearrange a server for everyone, see [administration](administration.md).

Choose **Mark as read** or **Mute notifications** in a channel. The server menu includes **Mark all as read** and **Server notifications** with **Mentions only**, **Mute server** or **Channel defaults**. You can also mute notifications from a person on their profile. This is separate from their [voice volume](calls.md#call-quality).

## Inbox

Use the tray icon beside Search in a conversation or press **Ctrl+Shift+U** (**⌘+Shift+U** on macOS). Click a row to jump to the original message. A dot on the icon means you have unread activity or a reminder due.

- **Unread** brings together mentions and replies on this server. The check mark dismisses an item locally. The list uses Haven’s unread IDs and messages received by this client. Older activity may have only a link to the message.
- Right-click a message and choose **Save message…**. Name a collection or choose an existing one, then add an optional note. In [Saved](collections.png), search or select a collection. Use the pencil to move or remove an item.
- Choose **Remind me…** on a message or the clock beside a saved item. Pick a preset or a custom delay from 1 minute to 30 days. When the banner appears, choose **View**, snooze for 10 minutes or mark it done. Use **Reminders** to reschedule. A reminder that falls due while Haven is closed waits until you return. Do Not Disturb and Streamer Mode silence reminders.

Haven stores message references, collection names, optional notes and times in a local file for this account and server. Labels and notes are plain text. The file contains no automatic copy of the message body. Preview text comes from messages available to the client. Private conversations have no text previews here. Disappearing messages cannot be saved.

<img src="inbox.png" width="760" alt="Inbox with an unread mention, a reply and a message that does both" />

## Chat and privacy

Open [Settings → Chat & privacy](chat-privacy.png). **General** covers Streamer Mode, Undo send and Reduce motion. [Link previews](link-settings.png) controls provider requests and saved images. **Screenshots** covers capture shortcuts. These preferences apply across servers on this device.

**Undo send** starts off. Choose 3, 5, 10 or 15 seconds to hold chat messages and attachments locally before uploading or sending. **Undo** restores the draft, including its reply and attachment. If you’ve started typing again, the cancelled message waits for you to choose **Restore**. The paper plane sends immediately. Leaving the conversation or losing your connection pauses queued sends for review. Closing Haven discards them. Commands run immediately.

<img src="undo-send.png" width="390" alt="Undo countdown and Send now button above the composer in a compact window" />

**Streamer Mode** hides DMs, private channels, server details, profiles, the inbox and caller names. It silences notifications and spoken messages across servers. Use **Ctrl+Shift+Y** (**⌘+Shift+Y** on macOS) from chat to toggle it. **Public messages, author names and public drafts stay visible.** It does not hide other applications or stop an existing screen share.

## Reading longer conversations

Scroll up to load earlier messages. Haven Native keeps your place while images load, messages change or you switch channels. A new-message count takes you to the first arrival while you were reading. **Latest** jumps back from older history. Your position and drafts stay in memory for the current session.

Use **Alt+↑/↓** to change conversations in sidebar order or **Alt+Shift+↑/↓** to visit unread ones. On macOS use **Option**. When you aren’t typing, **Page Up**, **Page Down**, **Home** and **End** navigate the loaded history.

Haven draws only the visible rows in long channel, voice and member lists. Nearby GIFs can load ahead of scrolling and animate when they come into view. Inactive servers trim their image caches. See [performance measurements](performance.md) for the test method and results.

## When a connection drops

Haven Native keeps your current view and unsent drafts in memory while it reconnects. You can keep typing or choose **Retry now**. The client checks the existing session and refreshes the channel list before sending is available. Calls and screen sharing stay stopped. A server sign-out, revoked session or ban clears the session and local work. Closing the app also discards drafts.

If a message was in flight when the network dropped, check the conversation before sending it again. **Delivery unconfirmed** offers **Restore draft** once your composer is clear, or **Dismiss**. Haven Native keeps a limited number of recent unconfirmed messages in memory. It checks matching replies from the server, including encrypted messages, without automatically resending anything.

## Voice notes

In an empty composer, choose the mic. With an existing caption, click **+** and choose **Record voice note**. Select **Start recording** or **Mute & record** in a call. A take can be up to 30 seconds long. Choose **Stop & trim**, drag the handles and preview the result. **Attach** puts the selected WAV in your draft. You can add text, reply or remove the note before you send. An encrypted DM uses its usual file encryption.

Press **Play** on an audio attachment to load it, pause or seek along the waveform. In-app playback supports recordings up to five minutes and 32 MiB. The download button is still available for other files.

[Trim a voice note](voice-note.png) · [Play in chat](audio-player.png)
