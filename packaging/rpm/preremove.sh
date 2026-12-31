#!/bin/sh
# $1 is 0 on uninstall, 1 on upgrade.
if [ "$1" = "0" ]; then
  for uid in $(loginctl list-users --no-legend 2>/dev/null | awk '{print $1}'); do
    systemctl --user --machine="$uid@" stop voxlite.service >/dev/null 2>&1 || true
  done
  systemctl --global disable voxlite.service >/dev/null 2>&1 || true
  systemctl disable --now voxlite.service >/dev/null 2>&1 || true
fi
exit 0
