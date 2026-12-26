# Server administration

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

Open **Settings** and scroll to the section named after your server. The list depends on your current permissions. Some actions require a higher level than the selected member or an owner account. Haven makes the final permission check. If access changes, reopen the page to load the latest settings.

## Voice relay

Owners can check **Connectivity → Large server relay** and select **Refresh status** to see whether the service is running and how many people are using it. Install the matching media engine in Haven’s server setup first. Review the advertised address, port and worker count before you save. Applying these settings can open server ports and restart the service, interrupting active calls. Haven Native submits them together and checks the result. A failed restart can leave the new settings saved.

**Require TURN for calls** is a separate network setting. For per-call use see [Join a large call](calls.md#join-a-large-call).

## Channels

Use **Channels & chat** for defaults and **Manage channels** for individual changes.

| Task | What to check |
| --- | --- |
| **Organise** | Filter and select public channels, choose a parent or **Top level**, optionally apply a shared tag and review the batch. This affects everyone. For your own order, use the [sidebar](chat.md#organise-the-sidebar). |
| **Temporary** | Name a public voice channel. It expires after 24 hours. Creating it leaves you out of voice until you join. |
| **Types** | Load the available channel types. Create or edit a preset, link a channel or unlink it to keep its current functions. Changing a type affects linked channels. Disabling voice can end calls. |
| **Access** | Require any or all selected roles, or clear the gate. Review who can still access the room. Membership already granted can remain. |
| **Join code** | Check the channel before replacing its code. Existing links using that code stop working. |
| **Merge** | Choose two compatible public channels. Check **Source to remove** and **Destination to keep**, preview the merge and verify the requested name. The source is removed. |

## Roles and overrides

- **Roles → New role** starts from a blank role or a preset such as Member, Event host or Moderator. Review level, permissions and upload limit before creating it. A generous server upload limit does not raise the native client’s 32 MiB chat transfer limit.
- **Roles → Member permissions** lets you review a member’s server-wide exceptions. Choose a permission and review a change to **Allow** or **Deny**. Use **Reset to roles** to remove overrides for the selected member.
- **Manage channels → Member roles** assigns or revokes a channel role for one member in one channel. Load the current members and check the name, role and channel before confirming.
- **Manage channels → Role menu** posts self-service buttons. Choose an eligible channel, up to 20 non-staff roles, a distinct emoji for each and an optional pick limit. Members click the buttons on the post to change roles.

## Organise posts

Use the selection control on eligible messages. Review up to 200 selected posts before moving them to another public channel, placing them under a parent in this channel or choosing **Delete selected…**. Check the destination’s audience. A thread reply can also be moved back into the main conversation.

**Archive message** protects a post from automatic cleanup. **Remove from archive** releases that protection. Permanent deletion is a separate action. Check the server’s result for skipped posts before trying again.

## Moderation

**Members** includes the available member actions. **Moderation** groups the records you can inspect. Stop sharing and leave Streamer Mode before opening sensitive records.

- **Member history** shows past actions. A **Warning** sends a reason to the member and can carry points. A **Staff note** is for server staff. Review the text and recipient before saving. You can revoke eligible records.
- **Ban appeals** offers **Dismiss appeal…** or **Lift ban…** where permitted.
- **Message log** shows retained edits and deletions if logging is enabled and your role permits access. Filter entries or load an older page. Authorised owners can preserve or release eligible records.

## Bots, webhooks and extensions

Use **Bot accounts** to create a bot, edit its name, manage creators, replace its token or remove it. Creators can manage the bot and replace its token. Store a newly issued token privately when it appears. Replacing one invalidates the old credential.

**Webhooks** manages incoming webhooks. Choose the destination and name, review creation or edits and use **Get webhook URL…** only when you need it. Anyone who gets the URL may be able to post through it. Clear the clipboard after copying a secret.

**Server extensions → Check server extensions** asks Haven for available plugin and theme releases. Haven can withhold a version and give a reason under **Blocked update**. Choose **Review update** or **Review rollback** to check the publisher, version and notes before approving a change. Offers expire. Check again for current options. This changes the copy distributed by the server. Each client still makes its own [plugin approval](extensions.md) decisions.

## Discord bridge and imports

These tools use the Haven server’s existing capabilities. Only transfer content you have permission to share.

1. In **Discord bridge**, load Ferry settings. Use **Bot & settings** to connect a Discord bot with a bot token. Review which roles may relay messages.
2. Use **Add pairing** to choose an eligible Haven and Discord channel. Check direction and whether outbound posts require a command. Forum pairs can relay every post and reply. Review the pairing and its audiences. You can pause a pairing or the bridge.
3. For a one-time migration, open **Import history**. Choose a DiscordChatExporter JSON or ZIP file up to 500 MB, or browse accessible channels through Ferry. Include the parent for selected threads.
4. **Upload for preview** sends the export to Haven. **Fetch preview** asks the server to read the selected history through Ferry. These steps already transfer data. Review the source and permissions before proceeding.
5. Check the preview, channel names and who can read the destination. Confirm the import separately. Attachments stay as links. Check progress and the created, reused and skipped counts before starting another job.

If an action loses its connection, inspect the server’s current state before submitting it again.

[Run a local server](hosting.md) · [Account security](account.md) · [Feature coverage](compatibility.md)
