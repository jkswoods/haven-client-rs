# Themes and plugins

[Haven Native](../README.md) / [Feature guides](../README.md#feature-guides)

**Plugin security update** · Alpha.12 and later include the patched QuickJS bindings for [RUSTSEC-2026-0709](https://rustsec.org/advisories/RUSTSEC-2026-0709.html). [Update Haven Native](setup.md#updating) before enabling new scripts.

Open **Settings → My account → Themes & plugins**. Choose **All**, **Dark**, **Light** or **Editor** to browse 18 built-in palettes. Each tile previews the chat, navigation and accent colours. Click a tile to apply it. The current theme has a checkmark. [Darcula and Dracula](themes-darcula.png) are separate choices alongside Nord, Gruvbox and both Solarized themes.

<img src="themes.png" width="720" alt="Theme picker with native chat previews and a checkmark on the active palette" />

The same dialog includes the server catalogue and local imports. The client reads Haven colour, size, border, radius and status variables from `.theme.css` files and provides native versions of selected layouts. Styles that depend on web page selectors or CSS animations will look different.

To try a local script, import [ChannelNote.plugin.js](../examples/ChannelNote.plugin.js), select **Review**, inspect the source and choose **Enable this version**. Use **Plugin actions → Draft a channel note** in a public channel. Review the draft before sending.

- Scripts run in separate QuickJS processes with execution and memory limits. Enable only scripts you trust. A changed script needs fresh approval. **Safe mode** or the `--safe-mode` launch flag disables extensions.
- The [compatibility API](../src/extensions/api.js) exposes account ID and username, public channel metadata, up to 100 recent messages in the selected public channel, selected events, local plugin data, message badges and draft actions. The client keeps approvals and plugin data per server and account. Imported files stay on your device.
- A script can request a native confirmation with `HavenApi.UI.confirm`. Review the action before agreeing. Changing channels can dismiss a pending prompt. Scripts can also inspect a limited set of message elements, pinned status and reaction counts in their public context.
- Server-side bots continue to run on Haven. Plugins that require a full browser DOM, unrestricted socket writes, Node.js or direct access to the microphone need adaptation. No game store is included.

For server-distributed updates and rollback, see [server administration](administration.md#bots-webhooks-and-extensions). For buttons, menus and forms sent by bots, see [message tools](chat.md#write-and-reply).
