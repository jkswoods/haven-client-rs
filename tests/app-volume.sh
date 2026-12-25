#!/usr/bin/env bash
# Exercise actual Pulse stream changes in a private, hardware-free server.
set -euo pipefail
dir=$(mktemp -d /tmp/haven-volume-XXXXXXXX)
export PULSE_SERVER="unix:$dir/pulse"
export PULSE_RUNTIME_PATH="$dir/runtime"
export PULSE_STATE_PATH="$dir/state"
export PULSE_COOKIE="$dir/cookie"
mkdir -m 700 "$PULSE_RUNTIME_PATH" "$PULSE_STATE_PATH"
cleanup() {
    if [[ -n "${game:-}" ]]; then kill "$game" 2>/dev/null || true; fi
    if [[ -n "${server:-}" ]]; then kill "$server" 2>/dev/null || true; fi
    wait || true
    rm -rf "$dir"
}
trap cleanup EXIT
pulseaudio -n --daemonize=no --exit-idle-time=-1 --use-pid-file=no \
    --load="module-null-sink sink_name=test_game channels=2" \
    --load="module-native-protocol-unix socket=$dir/pulse" &
server=$!
for attempt in {1..80}; do
    [[ -S "$dir/pulse" ]] && break
    sleep .05
done
[[ -S "$dir/pulse" ]]
pacat --playback --channels=2 --device=test_game --property=media.role=game < /dev/zero &
game=$!
for attempt in {1..80}; do
    if pactl list short sink-inputs | grep -q .; then break; fi
    sleep .05
done
cargo test --locked isolated_game_volume_and_manual_override -- --ignored
cargo test --locked isolated_game_capture_cannot_include_another_stream -- --ignored
