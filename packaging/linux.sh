#!/bin/bash
set -euo pipefail
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
install -Dm755 "$2" "$root/usr/bin/haven-native"
install -Dm644 assets/icon.png "$root/usr/share/icons/hicolor/512x512/apps/haven-native.png"
install -Dm644 LICENSE "$root/usr/share/doc/haven-native/copyright"
install -Dm644 assets/Inter-OFL.txt "$root/usr/share/doc/haven-native/Inter-OFL.txt"
install -Dm644 THIRD-PARTY-NOTICES.txt "$root/usr/share/doc/haven-native/THIRD-PARTY-NOTICES.txt"
mkdir -p "$root/usr/share/applications" "$root/DEBIAN" dist
cat > "$root/usr/share/applications/haven-native.desktop" <<'ENTRY'
[Desktop Entry]
Name=Haven Native
Exec=haven-native
Icon=haven-native
Type=Application
Terminal=false
Categories=Network;InstantMessaging;
ENTRY
cat > "$root/DEBIAN/control" <<CONTROL
Package: haven-native
Version: $1
Architecture: amd64
Maintainer: Haven Native contributors <noreply@users.noreply.github.com>
Depends: libasound2t64 | libasound2, libssl3t64 | libssl3, libdbus-1-3, libpipewire-0.3-0t64 | libpipewire-0.3-0, libgl1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libwayland-client0, ca-certificates
Recommends: pulseaudio-utils
Description: Native Rust desktop client for Haven
CONTROL
ldd "$2"
if ldd "$2" | grep -Eq 'not found|webkit'; then exit 1; fi
dpkg-deb --build --root-owner-group "$root" dist/Haven-Native-Linux-x86_64.deb
tar czf dist/Haven-Native-Linux-x86_64.tar.gz -C "$root/usr/bin" haven-native -C "$PWD" LICENSE THIRD-PARTY-NOTICES.txt
