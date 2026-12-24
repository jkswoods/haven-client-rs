#!/usr/bin/env bash
# Only modify the second checkout, never a developer's working tree or installation.
set -euo pipefail
[[ "$HAVEN_CI_ENVIRONMENT" == github-hosted && "$RUNNER_OS" == Linux ]]
[[ "$PWD" == "$GITHUB_WORKSPACE/previous" && -d .git ]]
[[ "$(git rev-parse HEAD)" == "$(git rev-parse "refs/tags/$PREVIOUS_TAG^{commit}")" ]]
export RUSTUP_TOOLCHAIN
RUSTUP_TOOLCHAIN="$(python3 -c 'import tomllib; print(tomllib.load(open("../rust-toolchain.toml","rb"))["toolchain"]["channel"])')"
# Preserve the previous version, public key and all updater code. The extra
# accessor fetches that version's own signed package for the disposable install.
cat >> src/updates/release.rs <<'RUST'

#[cfg(test)]
pub(super) fn smoke_previous() -> Update {
    manifest(Version::parse(env!("CARGO_PKG_VERSION")).unwrap()).unwrap()
}
RUST
printf '\n' >> src/updates/install.rs
cat ../tests/upgrade/previous.rs >> src/updates/install.rs
cargo test --locked updates::install::previous_client_upgrade -- --ignored --exact --nocapture \
  | tee -a "$RUNNER_TEMP/release-check.txt"
grep -q '^test result: ok\. 1 passed' "$RUNNER_TEMP/release-check.txt"
