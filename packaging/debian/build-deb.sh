#!/usr/bin/env bash
# Usage: build-deb.sh <binary> <version> <arch: amd64|arm64> <out-dir>
set -euo pipefail
BIN=$1; VERSION=$2; ARCH=$3; OUT=$4
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/lib/systemd/user" \
         "$STAGE/usr/lib/systemd/system" \
         "$STAGE/etc/xdg/autostart" \
         "$STAGE/usr/share/applications" \
         "$STAGE/usr/share/icons/hicolor/128x128/apps" \
         "$STAGE/usr/share/doc/voxlite"
install -m 0755 "$BIN" "$STAGE/usr/bin/voxlite"
install -m 0644 "$ROOT/packaging/voxlite.service" \
  "$STAGE/usr/lib/systemd/user/voxlite.service"
install -m 0644 "$ROOT/packaging/voxlite-system.service" \
  "$STAGE/usr/lib/systemd/system/voxlite.service"
install -m 0644 "$ROOT/packaging/voxlite-tray.desktop" \
  "$STAGE/etc/xdg/autostart/voxlite-tray.desktop"
install -m 0644 "$ROOT/packaging/voxlite.desktop" \
  "$STAGE/usr/share/applications/voxlite.desktop"
install -m 0644 "$ROOT/packaging/icons/voxlite-128.png" \
  "$STAGE/usr/share/icons/hicolor/128x128/apps/voxlite.png"
install -m 0644 "$ROOT/README.md" "$ROOT/THIRD_PARTY_NOTICES.md" \
  "$STAGE/usr/share/doc/voxlite/"
cat > "$STAGE/DEBIAN/control" <<CONTROL
Package: voxlite
Version: $VERSION
Section: sound
Priority: optional
Architecture: $ARCH
Maintainer: mer30hamid
Description: Lightweight speech-to-text API engine (OpenAI-compatible)
 OpenAI-compatible local transcription API on 127.0.0.1:8767.
 On desktops it starts at login (user service); on headless servers
 it runs as a system service from boot.
CONTROL
cat > "$STAGE/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
# Desktop or headless? A graphical default target or a display manager
# means desktop: run per user at login. Otherwise run as a system
# service from boot.
is_desktop() {
  [ "$(systemctl get-default 2>/dev/null)" = "graphical.target" ] && return 0
  systemctl list-unit-files display-manager.service --no-legend 2>/dev/null \
    | grep -q '^display-manager' && return 0
  return 1
}
systemctl daemon-reload >/dev/null 2>&1 || true
if is_desktop; then
  systemctl --global enable voxlite.service >/dev/null 2>&1 || true
  for uid in $(loginctl list-users --no-legend 2>/dev/null | awk '{print $1}'); do
    systemctl --user --machine="$uid@" daemon-reload >/dev/null 2>&1 || true
    systemctl --user --machine="$uid@" start voxlite.service >/dev/null 2>&1 || true
  done
else
  systemctl enable --now voxlite.service >/dev/null 2>&1 || true
fi
exit 0
POSTINST
cat > "$STAGE/DEBIAN/prerm" <<'PRERM'
#!/bin/sh
set -e
if [ "$1" = "remove" ] || [ "$1" = "purge" ]; then
  for uid in $(loginctl list-users --no-legend 2>/dev/null | awk '{print $1}'); do
    systemctl --user --machine="$uid@" stop voxlite.service >/dev/null 2>&1 || true
  done
  systemctl --global disable voxlite.service >/dev/null 2>&1 || true
  systemctl disable --now voxlite.service >/dev/null 2>&1 || true
fi
exit 0
PRERM
chmod 0755 "$STAGE/DEBIAN/postinst" "$STAGE/DEBIAN/prerm"
chmod -R a+rX "$STAGE"
chmod 0755 "$STAGE/DEBIAN/postinst" "$STAGE/DEBIAN/prerm"
mkdir -p "$OUT"
dpkg-deb --build --root-owner-group "$STAGE" \
  "$OUT/voxlite_${VERSION}_${ARCH}.deb"
