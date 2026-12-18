# Security and local data

## Before connecting

Use a Haven server and administrator you trust. The server supplies the sign-in page, JavaScript, plugins and themes. Code running in that page may be able to read messages, credentials, keys and other data available to your account. The health check identifies a compatible response. Anyone can serve such a response.

The address field assumes HTTPS. Plain HTTP outside loopback requires a separate confirmation each time and can expose account data. The health check uses system certificate trust and refuses redirects. Include the final port if the service uses a nonstandard one. Never paste credentials into the address field.

Keep the operating system and webview runtime updated. Only approve camera, microphone, screen capture or third-party sign-in prompts you expect. Check the actual destination in the connection manager before approving a link.

## Desktop permissions

- The embedded manager is the only webview with the [management capability](capabilities/manager.json). Its scripts, styles, fonts and artwork are packaged locally.
- Each remote window receives three commands scoped to its label and origin. It can set its own unread flag, submit a rate-limited notification and suggest another server. The Rust handlers check the current window and origin again. Notifications and previews each require an opt-in.
- Accepting a server suggestion fills the address field. The user must choose **Connect** separately. Ordinary external web links require confirmation before opening in the default browser. HTTPS identity-provider handoffs require a Haven sign-in flow and consent for the provider. Pending prompts expire after two minutes.
- Server plugins use normal web permissions. The bridge has no commands for reading the server list, arbitrary filesystem access, changing shortcuts, starting programs or installing updates. Normal web content can still make network requests, request device permissions and receive files you choose to upload.
- Attachment downloads are restricted to the connected origin and its blob URLs. Saving requires a native file chooser and a new destination. Treat downloaded files as untrusted.
- **Local server** is an explicit exception for running software the user selects through the desktop manager. Choosing a folder runs its Node.js code and dependencies with the current user's permissions. File checks prevent common mistakes with incompatible or populated installations. They cannot prove that code is safe or force it to honor the requested loopback address.

## What is stored

The manager writes `connections.json` in the system configuration directory for `org.havenclient.desktop`. It includes server origins, display names, random profile IDs and local preferences. It does not store passwords, authentication tokens, invite codes or message links. Treat it as private because it identifies your communities. The OS separately manages startup registration.

| System | Configuration base | Local data base |
| --- | --- | --- |
| macOS | `~/Library/Application Support` | `~/Library/Application Support` |
| Windows | `%APPDATA%` | `%LOCALAPPDATA%` |
| Linux | `$XDG_CONFIG_HOME` or `~/.config` | `$XDG_DATA_HOME` or `~/.local/share` |

Append the app identifier to each base. The optional server launcher stores its database and uploads under the local data directory in `local-server`. This folder is independent of saved connections. Stopping a process or forgetting a server leaves its hosted data intact.

Remembered sessions use a webview profile per origin. WebKit and WebView2 manage their own storage locations. On Linux the client passes a separate local `profiles/<id>` directory to WebKitGTK. Cookies, sign-in state, local encryption keys, cache and site data may persist there. The webview may also retain URLs in its history. OS backups, notifications and files you download can outlive a session.

1. Back up any keys you need through Haven before leaving the original client. Confirm you can recover them before removing anything.
2. To remove a saved profile, close the session in the manager, then choose **Forget server**. This asks the platform to remove that profile and removes the local bookmark. Your server account and messages on the server remain.
3. Temporary connections use the webview’s incognito mode. End them explicitly with **Close session**. Hiding a window in the tray keeps it running. A temporary session cannot provide anonymity or erase server logs.

On macOS, changing signing identities between development builds may affect access to webview key material. Keep the bundle identifier and signing identity stable for releases. Keep independent key backups.

## Distribution and reporting

Source builds start with an empty server list, no analytics and no update repository or public key. A distributor can opt into the [signed update channel](docs/RELEASE.md). A configured update check contacts GitHub and requires confirmation before installation. Package signing and OS trust are separate from updater signatures.

Report suspected flaws privately to the distributor, using GitHub’s private vulnerability reporting feature when enabled. Include the client version, OS, webview version and minimal steps with dummy data. Redact domains, account details, invite links, credentials and message contents. Never attach an app profile, database or signing key.
