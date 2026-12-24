# Contributing to Haven Native

You can build, test and preview a real piece of the Rust client without a Haven account, a server or a microphone. The first build downloads dependencies. The [Call health example](#preview-call-health) then runs locally with simulated readings.

| I want to… | Start here |
| --- | --- |
| Change the native client | [Set up the checkout](#set-up-the-checkout), then [find the feature](docs/adding-features.md#where-to-work) |
| Try a small first change | [Make a setting easier to find](docs/adding-features.md#first-change) |
| Write a local plugin | [Run the example plugin](README.md#themes-and-plugins) in an existing client. You can skip the Rust build. |
| Start a coding agent | [Give a fresh session a task](#start-a-fresh-session) |

## Set up the checkout

If you already have the repository, start in the directory with `Cargo.toml`. For a new checkout use your fork or clone the public repository.

```sh
git clone https://github.com/jkswoods/haven-client-rs.git
cd haven-client-rs
git status --short --branch
```

For a contribution, start a branch from current `main` before editing. Use stable Rust with rustfmt and Clippy, Git, CMake, curl and Python 3.11 or newer. If you use rustup, install the components with `rustup toolchain install stable --profile minimal --component rustfmt --component clippy`. Check the active toolchain with `rustup show active-toolchain`.

The [native build workflow](.github/workflows/native.yml) shows the platforms we package.

| Host | Native tools |
| --- | --- |
| macOS, Apple silicon or Intel | Xcode Command Line Tools and CMake. Use Python and Rust for the same CPU architecture. |
| Windows x64 | Rust's x64 MSVC toolchain, Visual Studio Build Tools with Desktop development with C++ and a Windows SDK. Use Developer PowerShell. Inno Setup is only needed to build the installer. |
| Ubuntu 24.04 x86-64 | Install the build packages below. The [Linux CI job](.github/workflows/checks.yml) lists additional services for integration tests. |

```sh
sudo apt-get update
sudo apt-get install -y build-essential cmake curl git python3 pkg-config clang libclang-dev \
  libasound2-dev libdbus-1-dev libpipewire-0.3-dev libssl-dev libwayland-dev \
  libxkbcommon-dev libx11-dev libgl1-mesa-dev
```

### Prepare the speech library

Run the [same verifier as CI](packaging/speech-libs.py) before the first build. It downloads the archive for the host and checks its SHA-256. Continue only after it prints `Verified`. Keep the variables in the shell where you run Cargo.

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
cargo test --locked call_ui::health::
```

On a desktop with a display, run the development renderer from the same directory.

```sh
cargo run --locked --features preview-examples -- --preview-examples examples/call-health target/call-health
```

The window closes after writing four PNGs under `target/call-health/`. Compare the results with the examples below. Display scaling may change the pixel dimensions.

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

The [dialog examples](examples/dialogs/examples.json) use fictional data. Run both commands from the checkout on a desktop with a display. Each command writes 20 PNGs and exits without signing in. The soundboard examples exercise the editor and voice trigger forms without opening the microphone or playing audio.

```sh
cargo run --locked --features preview-examples -- --preview-examples examples/dialogs target/dialogs
cargo run --locked --features preview-examples -- --preview-examples examples/dialogs target/dialogs-compact --compact
```

Compare the [Settings column](docs/settings.png), [picture shapes](docs/profile-shapes.png), [theme picker](docs/themes-darcula.png) and [soundboard](docs/soundboard.png) with the compact versions. Check that actions stay reachable at 520 × 480. The [dialog test harness](src/widgets/dialog/harness.rs) lets you exercise clicks, typing and keyboard navigation without a display.

## Start a fresh session

Open the checkout containing [AGENTS.md](AGENTS.md) and `Cargo.toml`. Describe the action, expected result and a case that must keep working. For example, try the [first change](docs/adding-features.md#first-change) with this prompt.

> Read AGENTS.md. Make “choppy audio” find Voice & audio in Settings. Keep the current Streamer Mode restrictions. Add a regression test, run the settings tests and show me the diff. Keep the change local.

For a handoff, include the branch, any uncommitted work and the next check to run. The repo includes [`$haven-ideas`](.agents/skills/haven-ideas/SKILL.md) for brainstorming, [`$haven-dialogs`](.agents/skills/haven-dialogs/SKILL.md) for menus and forms and [`$haven-animations`](.agents/skills/haven-animations/SKILL.md) for interaction design.

## Check a change

Pick a [focused test](docs/adding-features.md#where-to-work) and verify the output includes the cases you expect. A filter that selects zero tests can still exit successfully. For a Rust change run the same local checks as [CI](.github/workflows/checks.yml).

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
git diff --check
```

The standard suite uses temporary local sockets for session, WebSocket and WebRTC tests. If a restricted environment denies a loopback bind, rerun the suite where local sockets are allowed. You don't need a running Haven server for these tests.

- **UI** · Try the action at desktop size and 520 × 480. Check keyboard access, focus on dismissal, light and dark themes, and Reduce motion. Use [the interaction guide](.agents/skills/haven-animations/SKILL.md).
- **Integration** · Follow the [named tests and prerequisites](README.md#integration-tests). Use disposable accounts and a loopback server for live Haven cases. They can send or delete messages, upload files and change server settings. Keep login files outside the checkout.
- **Performance** · Use the relevant [benchmark](docs/performance.md) with the same workload before and after. Describe the hardware and what the measurement includes.
- **Dependencies or assets** · Review the lockfile diff and [OSV checks](README.md#dependency-checks). Check the runtime list from CI against [third-party notices](THIRD-PARTY-NOTICES.txt). Record the source and licence of new assets in [credits](assets/CREDITS.md).
- **Documentation** · Check links, run example commands where applicable and inspect screenshots for personal data. A prose edit alone needs no native rebuild.

## Share your work

Open a pull request against `main`. Explain the user problem, how to try the change, what you tested and which platforms or devices you couldn't check. For visible changes include a screenshot or short recording using fictional data. Update the relevant README section if the controls changed.

Before sharing, inspect `git status --short`, `git diff` and `git diff --cached`. Leave out local configuration, server details, credentials, recordings from real calls and build output. Keep version bumps and [release tags](README.md#releasing) for a separate release task.
