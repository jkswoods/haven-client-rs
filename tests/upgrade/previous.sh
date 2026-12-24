#!/usr/bin/env bash
# Only modify the second checkout, never a developer's working tree or installation.
set -euo pipefail
[[ "$HAVEN_CI_ENVIRONMENT" == github-hosted && "$RUNNER_OS" == Linux ]]
[[ "$PWD" == "$GITHUB_WORKSPACE/previous" && -d .git ]]
[[ "$(git rev-parse HEAD)" == "$(git rev-parse "refs/tags/$PREVIOUS_TAG^{commit}")" ]]
export HAVEN_PUBLIC_FEED="$RUNNER_TEMP/public-releases.json"
export RUSTUP_TOOLCHAIN
RUSTUP_TOOLCHAIN="$(python3 -c 'import tomllib; print(tomllib.load(open("../rust-toolchain.toml","rb"))["toolchain"]["channel"])')"
# Use the same release list as the public check, without passing credentials
# to the old client. Leave selection, downloads and signatures in its hands.
cat >> src/updates/release.rs <<'RUST'

#[cfg(test)]
pub(super) fn smoke_updates() -> (Update, Update) {
    let current = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let feed = std::fs::read(std::env::var_os("HAVEN_PUBLIC_FEED").unwrap()).unwrap();
    let releases = serde_json::from_slice(&feed).unwrap();
    let next = newest(releases, &current, true).expect("upgrade available");
    (manifest(current).unwrap(), manifest(next).unwrap())
}
RUST
printf '\n' >> src/updates/install.rs
cat ../tests/upgrade/previous.rs >> src/updates/install.rs
cargo test --locked updates::install::previous_client_upgrade -- --ignored --exact --nocapture \
  | tee -a "$RUNNER_TEMP/release-check.txt"
grep -q '^test result: ok\. 1 passed' "$RUNNER_TEMP/release-check.txt"
