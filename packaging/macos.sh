#!/bin/bash
set -euo pipefail
dest="$1/Haven Native.app"
mkdir -p "$dest/Contents/MacOS" "$dest/Contents/Resources"
cp packaging/Info.plist "$dest/Contents/"
cp assets/icon.icns LICENSE THIRD-PARTY-NOTICES.txt "$dest/Contents/Resources/"
cp "$2" "$dest/Contents/MacOS/haven-native"
strip -x "$dest/Contents/MacOS/haven-native"
codesign --force --sign - --timestamp=none "$dest"
codesign --verify --deep --strict "$dest"
ditto -c -k --keepParent --norsrc "$dest" "$1/Haven-Native-macOS-$(uname -m).zip"
