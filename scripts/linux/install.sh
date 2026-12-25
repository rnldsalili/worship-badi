#!/bin/sh
# Installs Worship Badi for you only, from the folder this script is in. No root, nothing downloaded.
#
#   ./install.sh
#
# It puts the app in ~/.local/bin (or $XDG_BIN_HOME) and its launcher entry, icons and software-centre
# description in ~/.local/share (or $XDG_DATA_HOME), registers worshipbadi:// links and .wbservice files, then
# says what this system still lacks. Running it again updates the app. Your library in ~/.local/share/worship-badi is never
# touched. worship-badi-uninstall (beside the app) removes what this script put there.
set -eu

APP_ID=org.worshipbadi.WorshipBadi
here=$(cd "$(dirname "$0")" && pwd)

say() { printf '%s\n' "$*"; }
die() { printf 'Not installed: %s\n' "$*" >&2; exit 1; }

[ "$(id -u)" -ne 0 ] || die "run this as yourself, not as root or with sudo: it installs for one user."
[ -f "$here/worship-badi" ] || die "worship-badi isn't beside this script. Unpack the whole .tar.xz and run it from there."
[ -n "${HOME:-}" ] && [ -d "$HOME" ] || die "HOME isn't set to a folder."

# XDG base directories: a relative path is invalid and ignored (XDG Base Directory Specification).
absolute() { case "$1" in /*) printf '%s' "$1" ;; *) printf '%s' "$2" ;; esac; }
data=$(absolute "${XDG_DATA_HOME:-}" "$HOME/.local/share")
bin=$(absolute "${XDG_BIN_HOME:-}" "$HOME/.local/bin")

# Copies $1 to $2 through a temporary file, so a running copy of the app keeps its old file.
put() {
  mkdir -p "$(dirname "$2")"
  cp "$1" "$2.new"
  chmod "$3" "$2.new"
  mv -f "$2.new" "$2"
}

put "$here/worship-badi" "$bin/worship-badi" 0755
put "$here/uninstall.sh" "$bin/worship-badi-uninstall" 0755

# The launcher entry starts the app by its full path, so it works whether or not $bin is on PATH. In a
# quoted Exec argument `"`, `` ` ``, `$` and `\` take a backslash, which a desktop-file string then doubles
# (Desktop Entry Specification, "The Exec key"). A `%` would be written `%%`, but GLib then looks for a program
# named with `%%`: such a folder falls back to the name on PATH.
exec_path=$(printf '%s' "$bin/worship-badi" | sed -e 's/\\/\\\\\\\\/g' -e 's/["`$]/\\\\&/g')
tryexec_path=$(printf '%s' "$bin/worship-badi" | sed -e 's/\\/\\\\/g')
mkdir -p "$data/applications"
# sed's replacement treats `&`, `|` and `\` specially: escape them once more for it.
sed_escape() { printf '%s' "$1" | sed -e 's/[&|\\]/\\&/g'; }
# xdg-open's generic mode (window managers it doesn't know: Hyprland, Sway, i3…) takes Exec's first word as it
# is, quotes and all, so a path that needs no quoting gets none.
case "$bin" in
  *[!A-Za-z0-9/._+,:@=-]*) quoted=yes ;;
  *) quoted=no ;;
esac
case "$bin" in
  *%*)
    exec_line="Exec=worship-badi %u"
    tryexec_line="TryExec=worship-badi"
    say "Note: the app menu finds the app only while $bin is on your PATH (its name has a %)."
    ;;
  *)
    if [ "$quoted" = yes ]; then exec_line="Exec=\"$exec_path\" %u"; else exec_line="Exec=$exec_path %u"; fi
    tryexec_line="TryExec=$tryexec_path"
    ;;
esac
sed -e "s|^Exec=.*|$(sed_escape "$exec_line")|" -e "s|^TryExec=.*|$(sed_escape "$tryexec_line")|" \
  "$here/share/applications/$APP_ID.desktop" >"$data/applications/$APP_ID.desktop.new"
chmod 0644 "$data/applications/$APP_ID.desktop.new"
mv -f "$data/applications/$APP_ID.desktop.new" "$data/applications/$APP_ID.desktop"
for icon in "$here"/share/icons/hicolor/*/apps/$APP_ID.png; do
  size=$(basename "$(dirname "$(dirname "$icon")")")
  put "$icon" "$data/icons/hicolor/$size/apps/$APP_ID.png" 0644
done
put "$here/share/metainfo/$APP_ID.metainfo.xml" "$data/metainfo/$APP_ID.metainfo.xml" 0644
put "$here/share/mime/packages/$APP_ID.xml" "$data/mime/packages/$APP_ID.xml" 0644

# worshipbadi:// links: desktops find the handler in the entry's MimeType, through this cache where they use it.
links=yes
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q "$data/applications" || links=no
else
  links=no
fi
# .wbservice files: file managers learn the type from this cache.
files=yes
if command -v update-mime-database >/dev/null 2>&1; then
  update-mime-database "$data/mime" || files=no
else
  files=no
fi
touch "$data/icons/hicolor" 2>/dev/null || true

say "Installed Worship Badi for $(id -un):"
say "  app             $bin/worship-badi"
say "  launcher entry  $data/applications/$APP_ID.desktop"
say "  uninstall       $bin/worship-badi-uninstall"
say "  your library    $data/worship-badi/ (made when the app first opens; the uninstaller keeps it)"
case ":${PATH:-}:" in
  *":$bin:"*) ;;
  *) say "" ; say "$bin isn't on your PATH, so typing worship-badi in a terminal won't find it; the app menu will." ;;
esac

# Nothing here fails the install: the app starts without most of it and says what is missing when it is needed.
missing=0
lack() {
  [ "$missing" -eq 1 ] || { say ""; say "This system still lacks (install with your distribution's package manager):"; }
  missing=1
  say ""
  say "- $1"
  shift
  for line in "$@"; do say "  $line"; done
}

# A library the app needs is in ldconfig's cache or a usual folder.
libs=$( { /sbin/ldconfig -p 2>/dev/null || ldconfig -p 2>/dev/null || true; } | sed -n 's/^[[:space:]]*\([^ ]*\) .*/\1/p')
have_lib() {
  printf '%s\n' "$libs" | grep -qx "$1" && return 0
  for d in /usr/lib /usr/lib64 /usr/lib/*-linux-gnu /lib /lib64 /lib/*-linux-gnu /usr/local/lib; do
    [ -e "$d/$1" ] && return 0
  done
  return 1
}

if command -v ldd >/dev/null 2>&1; then
  out=$(ldd "$bin/worship-badi" 2>&1 || true)
  case "$out" in
    *"not a dynamic executable"* | *"wrong ELF class"*)
      lack "this app is built for another processor ($(uname -m) here)." "Download the .tar.xz for $(uname -m)." ;;
  esac
  notfound=$(printf '%s\n' "$out" | sed -n 's/^[[:space:]]*\([^ ]*\) => not found.*/\1/p' | tr '\n' ' ')
  [ -z "$notfound" ] || lack "libraries the app can't start without: $notfound" \
    "Usually xcb, xkbcommon or xkbcommon-x11 (Debian, Ubuntu: libxcb1, libxkbcommon0, libxkbcommon-x11-0)."
fi

icd=no
for d in /usr/share/vulkan/icd.d /etc/vulkan/icd.d /usr/local/share/vulkan/icd.d "$data/vulkan/icd.d"; do
  for f in "$d"/*.json; do [ -e "$f" ] && icd=yes; done
done
if ! have_lib libvulkan.so.1 || [ "$icd" = no ]; then
  lack "a Vulkan driver: without one the app's windows stay black." \
    "Mesa's Vulkan drivers (Debian, Ubuntu: mesa-vulkan-drivers; Fedora: mesa-vulkan-drivers; Arch: vulkan-radeon," \
    "vulkan-intel or vulkan-swrast), or your graphics card's own driver, and the Vulkan loader (libvulkan1, vulkan-loader)."
fi

portal=no
for f in /usr/share/xdg-desktop-portal/portals/*.portal /usr/local/share/xdg-desktop-portal/portals/*.portal; do
  [ -e "$f" ] && grep -q 'org.freedesktop.impl.portal.FileChooser' "$f" && portal=yes
done
[ "$portal" = yes ] || lack "a file chooser portal: without it, nothing can be opened, imported or saved." \
  "xdg-desktop-portal with its GTK, GNOME or KDE backend (xdg-desktop-portal-gtk, -gnome or -kde)."

# GStreamer: the app loads it when it starts; the plugins are files in its plugin folders.
gst_dirs="${GST_PLUGIN_SYSTEM_PATH_1_0:-} ${GST_PLUGIN_PATH_1_0:-} ${GST_PLUGIN_PATH:-}"
gst_dirs=$(printf '%s' "$gst_dirs" | tr ':' ' ')
for d in /usr/lib/gstreamer-1.0 /usr/lib64/gstreamer-1.0 /usr/lib/*-linux-gnu/gstreamer-1.0 /usr/local/lib/gstreamer-1.0; do
  [ -d "$d" ] && gst_dirs="$gst_dirs $d"
done
have_plugin() {
  for d in $gst_dirs; do [ -e "$d/libgst$1.so" ] && return 0; done
  return 1
}
if ! have_lib libgstreamer-1.0.so.0 || ! have_lib libgstapp-1.0.so.0 || ! have_lib libgstpbutils-1.0.so.0 \
  || ! have_plugin playback || ! have_plugin app; then
  lack "GStreamer with its base plugins: without them videos and audio are refused, and video backgrounds draw black." \
    "Debian, Ubuntu: gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav" \
    "Fedora: gstreamer1-plugins-base gstreamer1-plugins-good gstreamer1-plugin-libav" \
    "Arch: gst-plugins-base gst-plugins-good gst-libav"
else
  have_plugin autodetect && have_plugin isomp4 \
    || lack "GStreamer's good plugins: without them nothing plays (they choose the sound output and read MP4, MOV, MP3, WAV)." \
      "Debian, Ubuntu: gstreamer1.0-plugins-good; Fedora: gstreamer1-plugins-good; Arch: gst-plugins-good"
  have_plugin libav \
    || lack "GStreamer's libav plugin: without it H.264, HEVC and ProRes video and AAC sound (most .mp4, .mov, .m4a) don't play; MP3 and WAV still do." \
      "Debian, Ubuntu: gstreamer1.0-libav; Fedora: gstreamer1-plugin-libav (H.264 may need RPM Fusion's); Arch: gst-libav"
  have_plugin aiff \
    || lack "GStreamer's bad plugins: needed only for .aif and .aiff sound." \
      "Debian, Ubuntu: gstreamer1.0-plugins-bad; Fedora: gstreamer1-plugins-bad-free; Arch: gst-plugins-bad"
  have_plugin pulseaudio || have_plugin pipewire || have_plugin alsa \
    || lack "a GStreamer sound output: without one, video and audio play silently." \
      "Debian, Ubuntu: gstreamer1.0-pulseaudio or gstreamer1.0-pipewire; Fedora: gstreamer1-plugins-good; Arch: gst-plugin-pipewire"
fi

if ! command -v pdfinfo >/dev/null 2>&1 || ! command -v pdftoppm >/dev/null 2>&1; then
  lack "Poppler's command-line tools: without them PDFs can't be added as slides (the app says so)." \
    "Debian, Ubuntu, Fedora: poppler-utils; Arch: poppler"
fi

if command -v fc-list >/dev/null 2>&1; then
  [ -n "$(fc-list 'Noto Sans' family 2>/dev/null)" ] \
    || lack "the Noto Sans font: printed hand-outs use another font without it." \
      "Debian, Ubuntu: fonts-noto-core; Fedora: google-noto-sans-fonts; Arch: noto-fonts"
  [ -n "$(fc-list :lang=ko family 2>/dev/null)" ] \
    || lack "a Korean (Hangul) font: Korean text shows as boxes without one." \
      "Debian, Ubuntu: fonts-noto-cjk; Fedora: google-noto-sans-cjk-fonts; Arch: noto-fonts-cjk"
fi

command -v curl >/dev/null 2>&1 || command -v wget >/dev/null 2>&1 \
  || lack "curl or wget: the app can't download the King James Version without one (importing a Bible file still works)." "curl"

command -v xdg-open >/dev/null 2>&1 \
  || lack "xdg-open: a printed PDF can't open in your PDF viewer without it (it is still saved)." "xdg-utils"

[ "$links" = yes ] \
  || lack "update-desktop-database: worshipbadi:// links may not open the app (xdg-open finds their app through its cache)." "desktop-file-utils"
[ "$files" = yes ] \
  || lack "update-mime-database: double-clicking a .wbservice file won't open the app (Import service… still works)." "shared-mime-info"

if [ "$missing" -eq 0 ]; then
  say ""
  say "Everything the app uses is here. Open Worship Badi from your app menu."
else
  say ""
  say "Worship Badi is installed; open it from your app menu. README.txt lists what it uses."
fi
