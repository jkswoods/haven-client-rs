#!/usr/bin/env bash
# Run under dbus-run-session. Never write a credential to the desktop login keyring.
set -euo pipefail
export XDG_RUNTIME_DIR="$(mktemp -d)"
export XDG_DATA_HOME="$XDG_RUNTIME_DIR/data"
export XDG_CONFIG_HOME="$XDG_RUNTIME_DIR/config"
export GNOME_KEYRING_CONTROL="$XDG_RUNTIME_DIR/keyring"
mkdir -m 700 "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$GNOME_KEYRING_CONTROL"
export HAVEN_TEST_VAULT_KEY="fixture-$(cat /proc/sys/kernel/random/uuid)"
printf %s "$HAVEN_TEST_VAULT_KEY" | gnome-keyring-daemon --unlock --components=secrets --control-directory="$GNOME_KEYRING_CONTROL"
# The old Linux store used these four attributes in the default collection.
printf 'old session' | secret-tool store --label='Haven Native upgrade test' \
  service org.havenclient.HavenNative.session username "$HAVEN_TEST_VAULT_KEY" \
  target default application rust-keyring
cargo test --locked linux_credential_round_trip -- --ignored
