#!/bin/bash
# Only the throwaway harness has this bundle identifier. The distributed
# application and the developer's own Login Items are never used here.
set -euo pipefail
[[ "$GITHUB_ACTIONS" == true && "$HAVEN_CI_ENVIRONMENT" == github-hosted ]]
scratch=$(mktemp -d "$RUNNER_TEMP/haven-login.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
app="$scratch/Haven Login Test.app"
mkdir -p "$app/Contents/MacOS"
cp packaging/Info.plist "$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string "org.havenclient.native.login-test.$GITHUB_RUN_ID" "$app/Contents/Info.plist"
plutil -replace CFBundleName -string "Haven Login Test" "$app/Contents/Info.plist"
test_exe=$(cargo test --locked --release --no-run --message-format=json | python -c '
import json,sys
bins=[r["executable"] for r in map(json.loads,sys.stdin) if r["reason"]=="compiler-artifact" and r["profile"]["test"] and r["executable"] and r["target"]["name"]=="haven-native"]
assert len(bins)==1
print(bins[0])')
cp "$test_exe" "$app/Contents/MacOS/haven-native"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict "$app"
"$app/Contents/MacOS/haven-native" isolated_macos_login_item_round_trip --ignored | tee "$scratch/result"
grep -q "1 passed" "$scratch/result"
