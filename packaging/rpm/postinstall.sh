#!/bin/sh
# Desktop or headless? Same logic as the .deb package.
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
