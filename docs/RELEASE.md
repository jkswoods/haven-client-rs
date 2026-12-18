# Building and distributing a release

This repository contains the desktop client only. A first launch has no configured server. Keep any Haven installation, profiles, local databases, invitations and signing keys outside the repository. Never use a real conversation or private server address in a public screenshot.

## Preflight

1. Review the staged files and run the [test suite](TESTING.md). Use `npm ci` for pinned packaging tools. Keep both lockfiles under version control.
2. Match the version in `Cargo.toml`, `Cargo.lock`, `tauri.conf.json`, `package.json` and `package-lock.json`. Run `node scripts/check-public.cjs v0.0.1` with the planned tag. This checks defaults, selected URL patterns, local paths and common secrets. Review the complete diff and unpacked artifacts as well.
3. After dependency changes, run `python3 scripts/notices.py` and review the result. It collects license texts for the locked runtime crates across macOS, Windows and Linux. `scripts/licenses/` holds supplementary upstream notices for crates that omit them. Check the font and WebView2 notices when updating assets or loaders.
4. Build in a clean environment. Keep personal paths out of Rust binaries by using a neutral build directory or Rust’s `--remap-path-prefix` flag. Check built resources and executable strings for local identifiers.

## GitHub Actions

The workflows use pinned action revisions. Enable Actions in the repository where you choose to host the client.

- **Checks** runs formatting, Clippy and Rust tests on macOS, Windows and Ubuntu. A separate job runs the JavaScript, browser and source checks.
- **Desktop releases → Run workflow** builds artifacts for download from the run. This does not create a release or require updater keys.
- Pushing a version tag matching `v*` starts packaging and **automatically publishes a GitHub Release** after the browser checks and all platform builds pass. Only the final publication job can write release assets. It validates installer formats, adds a source ZIP and SHA-256 checksums, prepares a draft and makes it public. Tags beginning with `v0.0.` and tags with prerelease suffixes publish as prereleases. The tag must agree with the manifest.

Push the default branch with the workflows first, then push the version tag separately. For an initial import where GitHub did not run the tag event, use the following recovery path. It preserves the original tag and uses the same publisher as automatic builds.

1. Run **Desktop releases** on the existing tag. With GitHub CLI, use `gh workflow run packages.yml --ref v0.0.1` with the desired tag.
2. Wait for that workflow to finish successfully. Copy its numeric run ID from the Actions URL.
3. Choose **Publish verified builds** on the default branch. Supply the tag and numeric build ID. This immediately publishes after validation. The workflow rejects another repository, a different build workflow, an unsuccessful run, a branch build or a commit that differs from the tag.

Use the automatic tag workflow for signed updates. Manual recovery builds omit private signing credentials.

| Runner | Target | Planned packages |
| --- | --- | --- |
| macOS | Apple Silicon and Intel | Universal DMG |
| Windows | x86-64 MSVC | NSIS and MSI |
| Ubuntu 24.04 | x86-64 GNU | Debian and AppImage |

A build produced by a manual run has a different signing and update configuration from a signed tag build. Test the actual tag assets on supported operating systems. Verify media permissions, shortcuts, logout and key recovery on those builds.

## Local packaging

`npm run bundle` builds the current platform using the locked Rust dependencies. For a universal macOS build, install both targets and run the following on a Mac.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
npm run tauri -- build --target universal-apple-darwin --bundles app,dmg --ci -- --locked
```

Two optional helpers can package previously built x86-64 release directories. Use Python 3.9 or newer. Substitute your Cargo target directory if you set `CARGO_TARGET_DIR`.

- `python3 scripts/portable.py target artifacts` packages the Windows GNU executable, its WebView2 loader and notices. Run before NSIS bundling changes the installer marker. WebView2 Runtime is still required. The portable archive stores app data in the normal Windows profile.
- `python3 scripts/debian.py target artifacts` packages the Linux GNU executable, desktop entry, icons, license and notices. It requires a build linked against compatible Linux system libraries. Provide a distribution contact with `--maintainer` for public packages. Check the result with `dpkg-deb --info` and `dpkg-deb --contents`.

The helpers expect release outputs under `x86_64-pc-windows-gnu/release` and `x86_64-unknown-linux-gnu/release` respectively. They do not install cross-compilers. The native GitHub builds use Tauri’s platform packaging tools.

## Optional signed updates

By default the updater has no endpoint or key. Both must be set at compile time. To enable it for tag builds, follow the [Tauri updater signing instructions](https://v2.tauri.app/plugin/updater/) and store the following in GitHub’s Actions settings.

| Kind | Name | Value |
| --- | --- | --- |
| Repository variable | `HAVEN_UPDATER_PUBLIC_KEY` | Public key contents |
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | Private key contents |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password for the signing key |

Keep an offline backup of the signing key and limit access to tag creation and secrets. Stable releases can reach the latest-release feed. Preview tags stay outside that feed. The tagged workflow uses the current repository as `HAVEN_RELEASE_REPOSITORY`. It writes only the public key and packaging settings to an ignored configuration file. A missing half of the key pair fails configuration. No signing credentials are needed to build a normal client.

After a signed tag build, verify the release’s `latest.json` includes the expected URLs and signatures for all update targets. Check an upgrade from the previous release. Use the package manager for Debian installs. Update checks are optional in the app, and installation requires confirmation.

## Public release checklist

- Set a stable app identifier and signing identity you control before distributing to users. Changing identifiers creates a different data location. Plan a migration before any later change.
- Configure [macOS Developer ID signing and notarization](https://v2.tauri.app/distribute/sign/macos/) and [Windows code signing](https://v2.tauri.app/distribute/sign/windows/) separately. The included workflows have no publisher credentials. Replace the ad-hoc signing step when adding a Developer ID. An ad-hoc Mac signature does not establish a publisher identity.
- Include the corresponding source, build instructions, license and dependency notices alongside each published binary. From a clean release checkout, `git archive --format=zip --prefix=haven-client-rs/ -o ../source.zip HEAD` exports the tracked source.
- Generate fresh SHA-256 hashes for the final artifacts after signing. Compare downloads to that list. Use a manual build to check installation and upgrades before pushing the release tag.
