# Feature coverage and limits

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

These notes describe the source tree. Check the [published releases](https://github.com/jkswoods/haven-client-rs/releases) for features in a particular download. Server features, permissions and system support determine which controls appear. Haven Native talks to existing Haven servers without a server patch.

## Calls and games

| Area | Available in the native client | Limits |
| --- | --- | --- |
| [App sound](screen-sharing.md) | Check a game’s sound privately, switch or mute the app while live and adjust playback per open video. | Choose the sound source explicitly. Process, application and playback stream selection differ by OS. |
| [Stream quality](screen-sharing.md) | Private preview, pause, window switching and live quality controls with encoder measurements. | Software VP8 only. No hardware encoder selector. |
| [Camera](screen-sharing.md#use-your-camera) | Choose a device and start or stop independently of a screen. | Camera preview stays hidden during screen sharing. Linux needs V4L2 YUYV support. |
| [Multiple feeds](screen-sharing.md#watch-with-friends) | Picture-in-picture, resizable chat dock, local zoom up to 4×, grid, focus and a separate window with always on top. | Up to four videos. One game soundtrack at a time. |
| [Push to mute](calls.md#push-to-mute) | Hold a key or mouse button in voice activity mode. | Global controls need X11 on Linux. |
| [In-game chat](calls.md#in-a-call) | Opt-in, short-lived public call channel messages. | No private messages. Exclusive full-screen games can block overlays. |
| [Listen Together](calls.md#listen-together) | Queue your public channel uploads, play a matching post, match local files in batches and opt into media keys. | Each listener chooses files for this call. No streaming service player or saved playlists. |
| [Echo cancellation](calls.md#call-quality) | Optional local cancellation using Haven’s speaker output. | Other apps and room acoustics can still cause feedback. |
| [Voice relay](calls.md#join-a-large-call) | One-call opt-in for Haven’s media relay where enabled. | Opus and VP8. Direct connections can still be used for other callers. |

## Chat and communities

| Area | Available in the native client | Limits |
| --- | --- | --- |
| [Several uploads](media.md) | One draft with ordered files, image spoilers and tags. | Server limits apply, up to 50 items and 32 MiB each. |
| [Uploaded video](media.md#play-an-uploaded-video) | Native viewer, seeking and saving. | Supported files up to five minutes. Some formats need FFmpeg. YouTube opens externally. |
| [Older media](media.md#browse-shared-media) | Channel index, videos, links and tag editing. | Open the original message for media in index results. |
| [Search](chat.md#find-a-message) | Author, date, channel, pins, attachment, tags, sort and pages. | DM search uses loaded history. |
| [Links and replies](chat.md#write-and-reply) | Public message and channel links, quotes and reply notification toggle. | Visibility and expiry rules apply. |
| [Writing](chat.md#write-and-reply) | Channel completion and list continuation or indentation. | Channel suggestions omit private names. |
| [Bot controls](chat.md#write-and-reply) | Buttons, choices and forms, including supported encrypted conversations. | Arbitrary HTML and scripts in messages are unsupported. |
| [Themes and plugins](extensions.md) | Native variables, selected events, actions and confirmation dialogs. | No browser engine, full DOM or Node access for plugins. |
| [Threads](discussions.md) | Unread replies, history, floating panel and a separate window. | Changing channels closes the thread. Back reopens it. |
| [Forums](discussions.md#take-part-in-a-forum) | Topics, tags, votes, muting, comments and blog updates. | Depends on forum mode and access. |
| [Calendar](discussions.md#plan-an-event) | Month view, all-day and timed events, RSVP and editing. | Events span at most 31 days. |
| [Group messages](direct-messages.md) | Create, invite, accept, decline, remove and leave. | Old history can remain locked after membership changes. |
| [Read receipts](direct-messages.md#optional-read-receipts) | Separate DM and channel choices, delivery and reader lists. | Requires compatible server features and consent. |
| [Sidebar](chat.md#organise-the-sidebar) | DM pins and sorting, personal channel and category order. | Separate from the shared channel layout. |
| [Pop-outs and history](chat.md#find-a-message) | Movable pins and one-to-one DMs, back and forward. | Floating DMs support quick text replies. Open the full chat for files. |
| [Notifications](chat.md#organise-the-sidebar) | Channel, member and server mutes, mentions only and mark read. | Voice mutes are separate. |

## Identity and desktop

| Area | Available in the native client | Limits |
| --- | --- | --- |
| [Activity](settings.md#profile) | Game and track titles linked to a share or local playback, manual activity and provider connections. | No automatic scanning of running games. |
| [Profile](settings.md#profile) | Picture crop, border positioning, banner, colours and links. | Uploads depend on server policy. |
| [Identity](settings.md#profile) | Visible badges, birthdays, name history and channel personas. | The server controls which details are visible. |
| [Joining](account.md) | Invitation, registration, guest access and sign-in help. | Browser challenges and single sign-on stay in the browser. |
| [Account security](account.md#review-access) | Session review, password and DM passphrase changes, authenticator setup, recovery codes and eligible account deletion. | A reset can permanently lose encrypted history. |
| [Desktop alerts](settings.md#desktop-alerts) | Optional generic notifications, tray unread indicator and close to tray. | OS permissions, install type and desktop service support matter. |
| [Voice shortcuts](calls.md#shortcuts-in-games) | Global microphone and deafen toggles, hold to talk or mute. | Other apps can reserve a shortcut. |
| [Reading](settings.md#reading) | Reading controls and an interface language picker for English, Spanish, French and German. | Translations cover navigation and common controls. Some dialogs and help remain in English. |
| [Local hosting](hosting.md) | Find, choose, start and stop a trusted local installation. | Requires an installed server, dependencies and Node.js. |

## Server management

| Area | Available in the native client | Limits |
| --- | --- | --- |
| [Channels](administration.md#channels) | Bulk moves and tags, temporary voice rooms, channel types, merges and code rotation. | Merges require compatible public channels. |
| [Roles](administration.md#roles-and-overrides) | Role menus, templates, gates, member exceptions and channel roles. | Level, delegation and current permissions restrict changes. |
| [Existing posts](administration.md#organise-posts) | Move posts and replies, archive and bulk delete. | Up to 200 selected posts. Protected messages can be skipped. |
| [Casework](administration.md#moderation) | Warnings, notes, member history, appeals and retained logs. | Logging and permissions determine what is available. |
| [Integrations](administration.md#bots-webhooks-and-extensions) | Manage bot accounts, creators, tokens and incoming webhooks. | Active callbacks and external bot hosting are separate. |
| [Migration](administration.md#discord-bridge-and-imports) | Ferry configuration, pairings and staged history import. | Attachments stay as links. Requires owner access. |
| [Server extensions](administration.md#bots-webhooks-and-extensions) | Check, review, install and roll back offered versions. | Only for installed extensions with suitable metadata. |

## What has been tested

[Integration tests](testing.md#integration-tests) use temporary Haven servers, synthetic callers and headless Chrome. They cover direct and group message compatibility with Haven’s JavaScript, browser and native screen sharing, late joining, missed connection replies and the optional relay. They do not replace testing with real audio devices, webcams, internet calls, TURN, notification services or individual games. The encryption implementation has not undergone an independent audit.

[Ideas saved for later](ideas.md) · [Contributing](../CONTRIBUTING.md)
