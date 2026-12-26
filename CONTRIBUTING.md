# Contributing to Haven Native

You can build, test and preview a real piece of the Rust client without a Haven account, a server or a microphone. The first build downloads dependencies. The [Call health example](#preview-call-health) then runs locally with simulated readings.

| I want to… | Start here |
| --- | --- |
| Change the native client | [Set up the checkout](#set-up-the-checkout), then [find the feature](docs/adding-features.md#where-to-work) |
| Try a small first change | [Make a setting easier to find](docs/adding-features.md#first-change) |
| Write a local plugin | [Run the example plugin](docs/extensions.md) in an existing client. You can skip the Rust build. |
| Start a coding agent | [Give a fresh session a task](#start-a-fresh-session) |

Found a bug or have a feature idea? Use the [issue chooser](https://github.com/jkswoods/haven-client-rs/issues/new/choose). For a vulnerability, follow [private reporting](SECURITY.md). To submit code, see [your first pull request](#your-first-pull-request).

## Set up the checkout

If you already have the repository, start in the directory with `Cargo.toml`. For a new checkout use your fork or clone the public repository.

```sh
git clone https://github.com/jkswoods/haven-client-rs.git
cd haven-client-rs
git status --short --branch
```

Start from current `main`. Install rustup, Git, CMake, curl and Python 3.11 or newer. The first Rust command in the checkout uses [rust-toolchain.toml](rust-toolchain.toml) to install the same compiler, rustfmt and Clippy as CI. In Windows Developer PowerShell, use `python` for the `python3` commands below.

The [native build workflow](.github/workflows/native.yml) shows the platforms we package.

| Host | Native tools |
| --- | --- |
| macOS, Apple silicon or Intel | Xcode Command Line Tools and CMake. Use Python and Rust for the same CPU architecture. |
| Windows x64 | Rust's x64 MSVC toolchain, Visual Studio Build Tools with Desktop development with C++ (C++20 support) and a current Windows 11 SDK with C++/WinRT headers. Use Developer PowerShell. Inno Setup is only needed to build the installer. |
| Ubuntu 24.04 x86-64 | Install the build packages below. The [Linux CI job](.github/workflows/checks.yml) lists additional services for integration tests. |

```sh
sudo apt-get update
sudo apt-get install -y build-essential cmake curl git python3 pkg-config clang libclang-dev \
  libasound2-dev libdbus-1-dev libpipewire-0.3-dev libssl-dev libwayland-dev \
  libxkbcommon-dev libxkbcommon-x11-0 libx11-dev libgl1-mesa-dev
```

### Run a check

Once the tools above are installed, run the commands you need from the checkout root. Each native command verifies the compiler and speech archive in its own process. The archive is downloaded once and checked again on reuse. No Python packages are required.

| Task | Command |
| --- | --- |
| Check tools and prepare speech libraries | `python3 dev.py setup` |
| Run a focused test and fail on zero matches | `python3 dev.py test call_ui::health::` |
| Check a documentation edit without Rust | `python3 dev.py docs` |
| Check links, release metadata, tooling tests, formatting, Clippy and regular Rust tests | `python3 dev.py check` |
| Run [disposable server tests](docs/testing.md#run-the-disposable-server-fixture) with a prepared Haven checkout | `python3 dev.py fixture /path/to/test-checkout` |
| Preview the forum, calendar, queue, share controls and video viewer | `python3 dev.py preview community` |
| Render all fictional examples on a display | `python3 dev.py preview all` |

If you use a custom `CARGO_TARGET_DIR`, look there for preview output. To use a pre-downloaded archive set `SHERPA_ONNX_ARCHIVE_DIR` to its directory. For a first build, allow network access to fetch Cargo dependencies.

### Prepare the speech library

Skip this section when using `dev.py`. For direct Cargo commands, prepare the shell as follows.

Run the [archive verifier](packaging/speech-libs.py) before the first build. It downloads the archive for the host and checks its SHA-256. Continue only after it prints `Verified`. Keep the variables in the shell where you run Cargo.

**macOS or Linux**

```sh
export CMAKE_POLICY_VERSION_MINIMUM=3.5
python3 packaging/speech-libs.py && export SHERPA_ONNX_ARCHIVE_DIR="$PWD/target/speech-libs"
```

**Windows PowerShell**

```powershell
$env:CMAKE_POLICY_VERSION_MINIMUM = "3.5"
$env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = "-C target-feature=+crt-static"
python packaging/speech-libs.py
if ($LASTEXITCODE -ne 0) { throw "Speech library verification failed" }
$env:SHERPA_ONNX_ARCHIVE_DIR = Join-Path $PWD "target\speech-libs"
```

These commands use the default local path. If `RUNNER_TEMP` is set, use the directory printed by the verifier. The variable points to the **directory containing the archive**. Set the variables again in a new shell. Repeat the download if the pinned version changes or the archive is removed.

## Preview Call health

Start with a small test group. The first run compiles the client. It checks how the panel handles silence, old samples and clicks in a narrow window. You can run these tests without a display.

```sh
python3 dev.py test call_ui::health::
```

On a desktop with a display, run the development renderer from the same directory.

```sh
python3 dev.py preview call-health
```

The window closes after writing four PNGs under `target/previews/call-health/desktop/`. Compare the results with the examples below. Display scaling may change the pixel dimensions.

| File | What to check |
| --- | --- |
| [`call-health.png`](docs/call-health.png) | Latency selected, a steady line and 0.0% packet loss |
| [`call-loss.png`](docs/call-loss.png) | Packet loss selected, a spike in the chart and advice about dropouts |
| `call-loss-compact.png` | The same warning in the light theme at 360 points wide, with readable labels and wrapped advice |
| [`call-reconnecting.png`](docs/call-reconnecting.png) | A gap at the end of the chart, blank readings and a message that Haven is reconnecting to this caller |

Try changing `width`, `issue` or `light` in [examples.json](examples/call-health/examples.json) and run the command again. The renderer replaces files with the same names. Keep exploratory images under `target/`.

The [renderer](src/media/examples.rs) calls the [real Call health UI](src/call_ui/health.rs). Its `preview-examples` feature is for development only. The separate `--check-preview-sources` command contacts external services and is unnecessary for this exercise.

To open the normal client, run `cargo run --locked`. **This uses your usual desktop profile** and may restore saved sessions. Use a disposable OS account for isolated testing. `cargo run --locked -- --safe-mode` disables extensions but still uses that profile.

## Preview dialogs

The [dialog examples](examples/dialogs/examples.json) use fictional data. Run the command below on a desktop with a display. It writes 20 PNGs at each size to `target/previews/dialogs/desktop/` and `target/previews/dialogs/compact/` and exits without signing in. The soundboard examples exercise the editor and voice trigger forms without opening the microphone or playing audio.

```sh
python3 dev.py preview dialogs
```

Compare the [Settings column](docs/settings.png), [picture shapes](docs/profile-shapes.png), [theme picker](docs/themes-darcula.png) and [soundboard](docs/soundboard.png) with the compact versions. Check that actions stay reachable at 520 × 480. The [dialog test harness](src/widgets/dialog/harness.rs) lets you exercise clicks, typing and keyboard navigation without a display.

## Start a fresh session

Open the checkout containing [AGENTS.md](AGENTS.md) and `Cargo.toml`. Describe the action, expected result and a case that must keep working. For example, try the [first change](docs/adding-features.md#first-change) with this prompt.

> Read AGENTS.md. Make “choppy audio” find Voice & audio in Settings. Keep the current Streamer Mode restrictions. Add a regression test, run the settings tests and show me the diff. Keep the change local.

For a handoff, include the branch, any uncommitted work and the next check to run. The repo includes [`$haven-ideas`](.agents/skills/haven-ideas/SKILL.md) for brainstorming, [`$haven-dialogs`](.agents/skills/haven-dialogs/SKILL.md) for menus and forms and [`$haven-animations`](.agents/skills/haven-animations/SKILL.md) for interaction design.

## Check a change

Pick a [focused filter](docs/adding-features.md#where-to-work) and run it with `python3 dev.py test FILTER`. For a Rust change, run `python3 dev.py check`. If you have already [prepared a shell](#prepare-the-speech-library), these are the equivalent Rust and whitespace checks.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
git diff --check
```

The standard suite uses temporary local sockets for session, WebSocket and WebRTC tests. If a restricted environment denies a loopback bind, rerun the suite where local sockets are allowed. You don't need a running Haven server for these tests.

- **UI** · Try the action at desktop size and 520 × 480. Check keyboard access, focus on dismissal, light and dark themes, and Reduce motion. Use [the interaction guide](.agents/skills/haven-animations/SKILL.md).
- **Integration** · Follow the [named tests and prerequisites](docs/testing.md#integration-tests). Use disposable accounts and a loopback server for live Haven cases. They can send or delete messages, upload files and change server settings. Keep login files outside the checkout.
- **Performance** · Use the relevant [benchmark](docs/performance.md) with the same workload before and after. Describe the hardware and what the measurement includes.
- **Dependencies or assets** · Review the lockfile diff and [OSV checks](docs/testing.md#dependency-checks). Check the runtime list from CI against [third-party notices](THIRD-PARTY-NOTICES.txt). Record the source and licence of new assets in [credits](assets/CREDITS.md).
- **Documentation** · Check links, run example commands where applicable and inspect screenshots for personal data. A prose edit alone needs no native rebuild.

### How GitHub checks your change

Every PR to `main` gets [dependency checks](docs/testing.md#dependency-checks), link and form validation, and tests for the workflow scripts. Only changes confined to known prose and templates skip the native jobs. Images in `docs/` can ship in the app. The [scope check](tools/ci.py) counts removals and both sides of renames.

The full workflow compiles and links on Windows and macOS, runs native media checks across all three platforms, runs the Linux integration tests and uploads a **native-previews** artifact for five days. Download it from the Actions run to review the examples at both sizes. These examples use simulated data. Record any real hardware or game tests separately.

**Haven checks** is the required result. Open the failed job for details, correct the cause and push to the same branch. A newer push cancels superseded PR checks. If `main` has moved, bring your branch up to date and wait for fresh checks.

## Share your work

Open pull requests against `main`. A documentation fix, focused bug fix or regression test can go straight to a PR. For a new feature, start a short issue describing the user problem, the smallest useful change and what should happen when the user cancels or switches servers. Call out any proposed capture, permissions or Haven server changes early.

### Your first pull request

1. Fork [Haven Native](https://github.com/jkswoods/haven-client-rs/fork) and clone your fork. Start from the latest upstream `main`. In a fresh fork clone, `origin` should point to your fork. Check with `git remote -v`.
2. Start with the [settings search exercise](docs/adding-features.md#first-change) or an open [good first issue](https://github.com/jkswoods/haven-client-rs/labels/good%20first%20issue). Check for work already in progress before starting a branch.

   ```sh
   git remote add upstream https://github.com/jkswoods/haven-client-rs.git
   git fetch upstream main
   git switch --no-track -c fix/settings-search upstream/main
   ```

   Skip the first command if you already have the correct `upstream` remote.

3. Reproduce the problem and add a regression test for changed behaviour. Run the focused filter and check it selected tests. Follow [Check a change](#check-a-change) for the full checks relevant to your change.
4. Review `git status --short`, `git diff` and `git diff --cached`. Stage only the relevant files, commit with a message describing the change, then run `git push -u origin HEAD`. Open a PR from your branch to `jkswoods/haven-client-rs:main`.
5. Give the reviewer a short way to reproduce the problem, the expected result, what you tested and what you couldn't test. A draft PR is welcome while you're working through a platform-specific problem.

### What makes a change easy to review?

| Change | Evidence that helps |
| --- | --- |
| Documentation | Which links or example commands you checked. A prose edit needs no desktop build. |
| UI or theme | A fictional example at desktop size and 520 × 480. Check keyboard navigation, light and dark themes and Reduce motion. |
| Voice, sharing or overlay | Client types, join order, expected audio or video direction, and how to stop. Distinguish simulated clients from real headsets or games. |
| Permissions, plugins or stored data | What a restricted user can see and do, plus what happens in Streamer Mode, on sign-out or after changing servers. |
| Performance | The same workload before and after, the platform and what you measured. |
| Dependencies or assets | Why they're needed, source, licence and relevant lockfile, notices or credit changes. |

Keep the PR focused on one user outcome. Unrelated formatting, broad refactors and release version changes belong in separate PRs. If the change affects a control, update the relevant README section. Redact personal paths and exclude real names, messages, server addresses, tokens and recordings from public material.

### Reviewing a contribution

Reproduce the reported issue or follow the new example. Identify any change needed for correctness, privacy, accessibility or tests. Mark optional suggestions as such. If you checked a device or platform the author could not try, record the result. For your own PR, use the same checks and review the final diff.
