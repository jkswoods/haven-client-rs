An independent Rust desktop client for self-hosted Haven. The first launch opens an empty connection manager. Enter a trusted Haven address or invite, then sign in on your server. Its web plugins and themes load through Haven.

| Platform | Choose this download |
| --- | --- |
| Windows x64 | The setup EXE for a normal install, or the MSI. Requires WebView2. |
| macOS 14 and later | The universal DMG for Apple Silicon and Intel. |
| Linux x64 | The Debian package or the AppImage. The published builds require glibc 2.38 or newer and target Ubuntu 24.04. Build from source on Debian 12. |

**Preview builds are unsigned on Windows and ad-hoc signed on macOS.** The OS may show a publisher warning or prevent launch. Check the source and SHA-256 hashes before installing. No server or account is preconfigured.

**Back up your Haven encryption keys before switching clients.** Existing browser profiles are separate. Voice, video, screen sharing and global shortcuts depend on platform support and server configuration. See the included README and testing notes for current limits.

If a plugin or theme interferes with sign-in, open the server’s **…** menu in the connection manager and choose **Open in safe mode**. Compatible Haven servers will skip plugins and themes for that session.
