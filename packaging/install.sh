#!/usr/bin/env bash
# Per-user install from the tarball: binary in ~/.local/bin plus a
# systemd user service that starts at login.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p "$HOME/.local/bin" "$HOME/.config/systemd/user"
install -m 0755 voxlite "$HOME/.local/bin/voxlite"
sed "s|/usr/bin/voxlite|$HOME/.local/bin/voxlite|" \
  voxlite.service > "$HOME/.config/systemd/user/voxlite.service"
systemctl --user daemon-reload
systemctl --user enable --now voxlite.service
echo "Installed and running on http://127.0.0.1:8767"
echo "Status:  systemctl --user status voxlite"
echo "Remove:  systemctl --user disable --now voxlite && rm ~/.local/bin/voxlite ~/.config/systemd/user/voxlite.service"
