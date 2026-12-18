#!/bin/sh
# Removes what install.sh put in your folders, and nothing else. No root.
#
#   worship-badi-uninstall      (install.sh puts this script beside the app)
#   ./uninstall.sh              (from the unpacked .tar.gz)
#
# Never removed: your library, media, backups and logs in ~/.local/share/worship-badi (or $XDG_DATA_HOME's,
# or wherever WORSHIP_BADI_DB points). Delete that folder yourself if you want them gone.
set -eu

APP_ID=org.worshipbadi.WorshipBadi
ICON_SIZES="16 22 24 32 48 64 128 256 512"

say() { printf '%s\n' "$*"; }

[ "$(id -u)" -ne 0 ] || { say "Run this as the user who installed Worship Badi, not as root or with sudo." >&2; exit 1; }
[ -n "${HOME:-}" ] && [ -d "$HOME" ] || { say "HOME isn't set to a folder." >&2; exit 1; }

absolute() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s' "$2" ;; esac; }
data=$(absolute "${XDG_DATA_HOME:-}" "$HOME/.local/share")
bin=$(absolute "${XDG_BIN_HOME:-}" "$HOME/.local/bin")

# Exactly install.sh's files, by name: never a folder, never a wildcard.
removed=0
drop() {
  if [ -e "$1" ] || [ -L "$1" ]; then
    rm -f "$1"
    removed=$((removed + 1))
  fi
}
drop "$bin/worship-badi"
drop "$data/applications/$APP_ID.desktop"
drop "$data/metainfo/$APP_ID.metainfo.xml"
drop "$data/mime/packages/$APP_ID.xml"
for size in $ICON_SIZES; do
  drop "$data/icons/hicolor/${size}x${size}/apps/$APP_ID.png"
done

if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$data/applications" ]; then
  update-desktop-database -q "$data/applications" || true
fi
if command -v update-mime-database >/dev/null 2>&1 && [ -d "$data/mime/packages" ]; then
  update-mime-database "$data/mime" || true
fi
touch "$data/icons/hicolor" 2>/dev/null || true

# Last, since it may be this very script (the shell has it open and reads on).
drop "$bin/worship-badi-uninstall"

if [ "$removed" -eq 0 ]; then
  say "Worship Badi wasn't installed in $bin and $data: nothing removed."
else
  say "Removed Worship Badi ($removed files). A copy that is open keeps running until you quit it."
fi
if [ -d "$data/worship-badi" ]; then
  say "Your library, media, backups and logs are still in $data/worship-badi/."
fi
