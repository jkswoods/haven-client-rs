# Working on Haven Native

This is the public Rust desktop client for self-hosted Haven. The repository name is `haven-client-rs` and the Cargo package is `haven-native`. Work from the directory containing this file and `Cargo.toml`. A standalone checkout is enough.

## Start a session

1. Run `git status --short --branch` and inspect relevant local changes. Preserve work already in progress. The default branch is `main`. Start new work on a short-lived branch from current `main`. Check its upstream before pushing. Use a PR into `main` and wait for **Haven checks**.
2. Find the behaviour in the [README](README.md), then read its implementation and nearest tests. The [feature guide](docs/adding-features.md) maps user actions to modules. The [contributor guide](CONTRIBUTING.md) covers setup, native previews without a login and test commands.
3. Identify who owns the state, what triggers the action and what should happen on cancellation, disconnect or a change of server. Prefer changes the client can deliver over the existing Haven protocol.

Use the repo skills when relevant. Their Markdown instructions also work outside Codex.

- [`$haven-dialogs`](.agents/skills/haven-dialogs/SKILL.md) covers native dialogs, settings navigation, searchable lists, editors and modal forms.
- [`$haven-animations`](.agents/skills/haven-animations/SKILL.md) covers new interactions, overlays, motion, layout jumps and idle repaints.
- [`$haven-ideas`](.agents/skills/haven-ideas/SKILL.md) covers brainstorming and saving selected ideas. [Saved ideas](docs/ideas.md) are proposals unless marked shipped. Saving an idea does not request implementation.

## Keep changes native and local

- Use Rust, eframe and egui. Reuse [widgets](src/widgets.rs), [icons](src/icons.rs), the [theme palette](src/theme.rs) and [motion helpers](src/motion.rs). Keep the client free of embedded browsers.
- Put secondary actions in the existing menus. Use `widgets::hand` for clickable responses and [`EditMenu`](src/widgets/edit.rs) for text fields. Check keyboard, hover and reduced-motion behaviour at 520 × 480 as well as desktop size.
- [Desktop](src/desktop.rs) owns the window and device-wide state. Each server has its own [App](src/main.rs). Inactive sessions can still receive events. Scope drafts, permissions, caches, plugin data and worker results to the right session and conversation.
- egui can run a frame more than once. Start work on an action or state change. Keep network calls, decoding and heavy processing off the UI and audio callbacks. Bound queues and caches, wake the UI when work finishes and let it sleep at rest.
- Treat reconnect, sign-out and switching servers separately. Preserve drafts through an outage. Never silently resend uncertain messages or restart capture. Keep mute, deafen, push-to-talk and stop actions effective immediately across the tray, call panel and overlays.

## Protect people using the client

- Keep the repository server-neutral. Use fictional fixtures and screenshots. Keep real addresses, credentials, private messages, recordings, local profiles, signing keys and personal paths out of commits, logs and examples.
- Check live permissions when showing **and** executing actions. Apply [Streamer Mode](src/streamer.rs) before drawing private content. Keep DMs, restricted content and credentials out of public previews and plugin snapshots. Preserve per-version plugin approval, worker limits and Safe mode.
- Keep capture and sharing explicit. Use the existing credential store and DM handling. Do not add background monitoring, new peer connections or server requirements as a side effect of a feature.

## Verify and hand off

- Use the pinned toolchain. `python3 dev.py check` covers the standard Rust, tooling and documentation checks. Use `python3 dev.py docs` for prose alone and `python3 dev.py preview all` for offline UI evidence. Add or update a regression test for changed behaviour. Run a focused filter first, for example `python3 dev.py test call_ui::health::`. Check that it actually ran tests. For Rust changes run `cargo fmt --check`, `cargo clippy --locked --all-targets --all-features -- -D warnings` and `cargo test --locked`.
- Only run named [integration tests](docs/testing.md#integration-tests) with their prerequisites. Some ignored tests modify accounts, system settings or a server. Use disposable fixtures. Never run every ignored test together.
- Keep `Cargo.lock`, [runtime notices](THIRD-PARTY-NOTICES.txt) and [asset credits](assets/CREDITS.md) current when relevant. Preserve the [OSV gate](.github/workflows/osv.yml) and signed updater checks.
- Update user-facing instructions for changed controls. Review the diff and run `git diff --check`. Report what changed, how to try it, checks performed and anything still unverified. Distinguish synthetic tests from real hardware or game testing.
- Keep [release work](docs/releasing.md) separate. A matching `v` tag triggers [public builds and publication](.github/workflows/native.yml). Only bump versions, tag or publish when requested.
