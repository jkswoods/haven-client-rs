#!/usr/bin/env bash
# Start a private session only after setting its directories. Services
# activated by the bus must see the same empty keyring as the test process.
set -euo pipefail
vault="$(mktemp -d)"
trap 'rm -rf -- "$vault"' EXIT
export XDG_RUNTIME_DIR="$vault"
export XDG_DATA_HOME="$XDG_RUNTIME_DIR/data"
export XDG_CONFIG_HOME="$XDG_RUNTIME_DIR/config"
export GNOME_KEYRING_CONTROL="$XDG_RUNTIME_DIR/keyring"
mkdir -m 700 "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$GNOME_KEYRING_CONTROL"
dbus-run-session -- bash -euo pipefail <<'SESSION'
export HAVEN_TEST_VAULT_KEY="fixture-$(cat /proc/sys/kernel/random/uuid)"
printf %s "$HAVEN_TEST_VAULT_KEY" | gnome-keyring-daemon --login --control-directory="$GNOME_KEYRING_CONTROL"
gnome-keyring-daemon --start --components=secrets --control-directory="$GNOME_KEYRING_CONTROL"
gdbus wait --session --timeout 15 org.freedesktop.secrets
# The old Linux store used these four attributes in the default collection.
printf 'old session' | secret-tool store --label='Haven Native upgrade test' \
  service org.havenclient.HavenNative.session username "$HAVEN_TEST_VAULT_KEY" \
  target default application rust-keyring
cargo test --locked linux_credential_round_trip -- --ignored
SESSION
