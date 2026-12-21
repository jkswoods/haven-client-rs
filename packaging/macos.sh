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

# Automatic sizing can leave too little space for the Intel executable.
# Allow room for filesystem metadata and round up before compressing.
image="$1/Haven-Native-macOS-$(uname -m).dmg"
app_kib=$(du -sk "$dest" | awk '{print $1}')
size_mib=$(( (app_kib + 1023) / 1024 + 64 ))
hdiutil create -size "${size_mib}m" -fs HFS+ -volname 'Haven Native' \
    -srcfolder "$dest" -format UDZO "$image"
hdiutil verify "$image"

# Check the mounted app too. A valid image checksum alone doesn't confirm
# that Finder will expose the entire signed bundle.
mount_dir=$(mktemp -d "${TMPDIR:-/tmp}/haven-image.XXXXXX")
mounted=false
cleanup_image() {
    if [[ "$mounted" == true ]]; then hdiutil detach "$mount_dir"; fi
    if [[ -d "$mount_dir" ]]; then rmdir "$mount_dir"; fi
}
trap cleanup_image EXIT
hdiutil attach -nobrowse -readonly -mountpoint "$mount_dir" "$image"
mounted=true
codesign --verify --deep --strict "$mount_dir/Haven Native.app"
diff -qr "$dest" "$mount_dir/Haven Native.app"
