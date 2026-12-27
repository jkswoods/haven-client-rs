# Direct messages

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

## Find a conversation

Choose **Direct Messages** above the server icons on the left. Each person has their server listed underneath. If you talk to someone on two servers, you’ll see two separate chats. Pinned chats come first, followed by unread chats. Use **Unread** to filter the list, or search by name, username or server. Use the arrow keys and **Enter** to open a result.

![Two results for Robin, one at Orchard Club and one at The Boathouse](direct-messages.png)

Connected servers appear immediately. Choose **Connect saved servers** to try your other saved sign-ins, or select a server under **Other servers** to sign in there. Those connections stay open just like servers you open yourself. Browsing the list doesn’t fetch each conversation’s messages or mark them as read.

On wide windows the list stays beside your conversation. On smaller windows use the back arrow beside the name to return to your results. The pencil starts a message on the current server. You can still use **+** beside Direct Messages in a server or open a profile.

The list shows the one-to-one conversations each server still provides. Group chats and messages to yourself stay in the server sidebar. [Streamer Mode](chat.md#chat-and-privacy) hides the list.

## Unlock messages

Signing in normally unlocks your password-protected key backup. If you use a separate passphrase or an older password, open **Encryption** in the conversation and unlock it there. New accounts must opt in to creating a key. No backup is replaced on a failed unlock.

Haven Native supports encrypted one-to-one messages, replies, edits, attachments and signed group messages. Open **Encryption** to set up group signing or share a new group key after membership changes. The client remembers key fingerprints per account and server. If a contact’s keys change, verify the displayed information with the person over a trusted channel before accepting it. Messages from before you joined, unavailable backups and messages with unverifiable keys can stay locked.

Private conversations use local search over loaded messages. Public links and remote images use Haven’s preview and media services, with [optional provider lookups](links.md#interactive-link-previews). Private and encrypted conversations do not automatically send pasted links for previews. Server policies can disable these services.

## Start or manage a group

Choose **+** beside Direct Messages, then **New group message**. Everyone in the group needs encrypted messages and group signing enabled. If you need to finish setup, choose **Encryption** in the picker and follow the steps. **Done** returns to your selections.

Select at least two people, optionally give the group a name, then choose **Create group**. Recipients can accept or decline under **Group invitations** in the sidebar. Open **Manage group…** again to refresh any invitations still shown as pending.

Open a group and choose **Manage group…** to see members, invite people or leave. Creators can confirm removal of a member. If you leave, you may need an invitation to return. Check **Encryption** when the membership changes. A new member may need a fresh group key to read new posts.

## Keep a conversation open

Right-click the current unlocked one-to-one DM in the sidebar and choose **Float conversation**. Switch to a channel to read recent replies or send a short encrypted reply from the floating panel. It keeps messages unread until you open the chat. Use **Open chat** for files, protected content or a longer draft. Starting a screen share or enabling Streamer Mode closes this panel.

## Optional read receipts

On servers that offer them, find **Read receipts** under **Settings → Chat & privacy**. Choose separately for **Direct and group messages** and **Channel messages**. In an opted-in conversation, look for **Sent**, **Delivered** and **Seen** on the latest message if you sent it. Both people must opt in for DM read status. **Seen by** on your group or channel messages can show some readers who share receipts. An empty list does not mean nobody has read your message.

See [account security and recovery](account.md) before changing your password or resetting a key.
