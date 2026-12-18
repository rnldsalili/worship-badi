#!/usr/bin/env bash
# Builds the two Linux packages for this machine's architecture in target/linux/ (docs/release.md#linux):
#   Worship-Badi-<version>-<amd64|arm64>.deb                 Debian, Ubuntu, Mint: apt installs what it needs
#   Worship-Badi-<version>-linux-<x86_64|arm64>.tar.gz       any distribution: install.sh / uninstall.sh per user
#
#   scripts/linux/package.sh             cargo build --release --locked, then both packages
#   scripts/linux/package.sh --no-build  packages the release binary this script built before
#
# The version comes from Cargo.toml. The packages carry a stripped binary; its line tables and symbols go to
# target/linux/Worship-Badi-<version>-linux-<arch>.debug, which names crash.log's frames (docs/release.md#crash-logs).
# Environment (optional): CARGO_TARGET_DIR; DEB_MAINTAINER ("Name <address>"); SOURCE_DATE_EPOCH, every file's
# time in both packages (default: the last commit's), so the same binary always gives the same packages.
# Needs dpkg-deb and dpkg-shlibdeps (Debian's dpkg and dpkg-dev, on every GitHub Ubuntu runner), GNU tar, gzip.
set -euo pipefail

cd "$(dirname "$0")/../.."

APP_ID=org.worshipbadi.WorshipBadi        # src/main.rs APP_ID: the .desktop file, the icon, the window's app id
PKG=worship-badi
EXE=worship-badi
ICON_SIZES="16 22 24 32 48 64 128 256 512"

build=true
case "${1:-}" in
  "") ;;
  --no-build) build=false ;;
  *) echo "usage: $0 [--no-build]" >&2; exit 2 ;;
esac

step() { printf '\n==> %s\n' "$*"; }
die() { echo "error: $*" >&2; exit 1; }

for tool in dpkg-deb dpkg-shlibdeps tar gzip objcopy; do
  command -v "$tool" >/dev/null || die "$tool is missing (Debian/Ubuntu: apt install dpkg-dev)"
done
tar --version | grep -q 'GNU tar' || die "needs GNU tar (for --sort and --owner)"

VERSION=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)
HOLDER=$(sed -n 's/^Copyright (c) [0-9]* //p' LICENSE | head -n1)    # "Some Name"
YEAR=$(sed -n 's/^Copyright (c) \([0-9]*\) .*/\1/p' LICENSE | head -n1)
[[ -n $VERSION && -n $HOLDER && -n $YEAR ]] || die "can't read the version from Cargo.toml or the holder from LICENSE"
# Debian sorts "1.0.0-beta.1" after "1.0.0"; "~" sorts before.
DEB_VERSION=${VERSION//-/\~}
MAINTAINER=${DEB_MAINTAINER:-"$HOLDER <rnldsalili@users.noreply.github.com>"}
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}

case $(uname -m) in
  x86_64) DEB_ARCH=amd64; TAR_ARCH=x86_64 ;;
  aarch64 | arm64) DEB_ARCH=arm64; TAR_ARCH=arm64 ;;
  *) die "no package for $(uname -m): the releases are x86_64 and arm64" ;;
esac

TARGET_DIR=${CARGO_TARGET_DIR:-target}
BIN="$TARGET_DIR/release/$EXE"
OUT=target/linux
DEB="$OUT/Worship-Badi-$VERSION-$DEB_ARCH.deb"
TGZ_NAME="Worship-Badi-$VERSION-linux-$TAR_ARCH"
TGZ="$OUT/$TGZ_NAME.tar.gz"
DEBUG="$OUT/$TGZ_NAME.debug"

# --- 1. Build -------------------------------------------------------------------------------
if $build; then
  step "Building release for $(uname -m)"
  # Unstripped, with the line tables in the binary: split here instead, since split-debuginfo's .dwp is no use
  # once the binary that indexes it is stripped. The release profile's other settings stay.
  CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_SPLIT_DEBUGINFO=off cargo build --release --locked
fi
[[ -x $BIN ]] || die "$BIN is missing: build it, or leave out --no-build"
readelf -S "$BIN" | grep -q '\.debug_line' || die "$BIN has no line tables: build it with this script (leave out --no-build)"
# GStreamer and Poppler are loaded or run at run time, never linked (docs/agents/platform.md).
if readelf -d "$BIN" | grep -Eq 'NEEDED.*(gst|glib|gobject|poppler)'; then
  die "$BIN links GStreamer, GLib or Poppler: the packages promise it runs without them"
fi

stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
umask 022

# The debug file keeps the symbols and line tables; the packaged binary names it (.gnu_debuglink) and has neither.
mkdir -p "$OUT"
objcopy --only-keep-debug "$BIN" "$DEBUG"
objcopy --strip-all --add-gnu-debuglink="$DEBUG" "$BIN" "$stage/$EXE"
BIN="$stage/$EXE"

# Every file 0644 and every folder 0755 unless made executable below; one time for all.
normalize() {
  find "$1" -type d -exec chmod 0755 {} +
  find "$1" -type f -exec chmod 0644 {} +
}
stamp() { find "$1" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +; }

# The files both packages install, under a prefix: share/applications, share/icons, share/metainfo, share/mime.
put_share() {
  local share=$1
  install -D -m 0644 "assets/linux/$APP_ID.desktop" "$share/applications/$APP_ID.desktop"
  install -D -m 0644 "assets/linux/$APP_ID.metainfo.xml" "$share/metainfo/$APP_ID.metainfo.xml"
  install -D -m 0644 "assets/linux/$APP_ID.mime.xml" "$share/mime/packages/$APP_ID.xml"
  for size in $ICON_SIZES; do
    install -D -m 0644 "assets/icon/hicolor/${size}x${size}/apps/$APP_ID.png" \
      "$share/icons/hicolor/${size}x${size}/apps/$APP_ID.png"
  done
}

# --- 2. The .deb ----------------------------------------------------------------------------
step "Assembling $DEB"
# Under debian/<package>, where dpkg-shlibdeps expects a package's files.
root="$stage/src/debian/$PKG"
install -D -m 0755 "$BIN" "$root/usr/bin/$EXE"
put_share "$root/usr/share"
doc="$root/usr/share/doc/$PKG"
mkdir -p "$root/DEBIAN" "$doc" "$root/usr/share/man/man1"
gzip -9n <assets/linux/worship-badi.1 >"$root/usr/share/man/man1/$EXE.1.gz"
{
  echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
  echo "Upstream-Name: Worship Badi"
  echo "Source: https://github.com/rnldsalili/worship-badi"
  echo
  echo "Files: *"
  echo "Copyright: $YEAR $HOLDER"
  echo "License: MIT"
  echo
  echo "License: MIT"
  sed '1,/^Copyright/d' LICENSE | sed -e 's/^$/./' -e 's/^/ /' | sed '1{/^ \.$/d}'
} >"$doc/copyright"
# Credits the Bible and the hymns the app holds; it goes wherever the app goes.
cp NOTICES.md "$doc/NOTICES.md"
{
  echo "$PKG ($DEB_VERSION) stable; urgency=medium"
  echo
  echo "  * Worship Badi $VERSION. What changed:"
  echo "    https://github.com/rnldsalili/worship-badi/releases/tag/v$VERSION"
  echo
  echo " -- $MAINTAINER  $(date -u -R -d "@$SOURCE_DATE_EPOCH")"
} | gzip -9n >"$doc/changelog.gz"

# Depends: what the binary links, as dpkg-shlibdeps reads it on this system (its versions set the oldest release
# the package installs on), then what the app loads or runs at run time. Recommends: what only some files or
# features need. Package names are Debian's and Ubuntu's from Debian 12 and Ubuntu 22.04 on (docs/release.md#linux).
printf 'Source: %s\n\nPackage: %s\nArchitecture: any\n' "$PKG" "$PKG" >"$stage/src/debian/control"
linked=$(cd "$stage/src" && dpkg-shlibdeps -O "-edebian/$PKG/usr/bin/$EXE") \
  || die "dpkg-shlibdeps failed: install the -dev packages docs/agents/development.md lists"
linked=${linked#shlibs:Depends=}
# Ubuntu 24.04 and Debian 13 renamed the ALSA library for 64-bit time; the old name stays for older releases.
linked=$(sed -E 's/(^|, )libasound2 (\([^)]*\))/\1libasound2t64 \2 | libasound2 \2/' <<<"$linked")
run_time=(
  "libvulkan1"                                            # wgpu loads Vulkan; without a driver the windows stay black
  "mesa-vulkan-drivers | vulkan-icd"
  "libwayland-client0"                                    # loaded by GPUI in a Wayland session
  "xdg-desktop-portal"                                    # every open and save dialog is a portal's
  "xdg-desktop-portal-gtk | xdg-desktop-portal-gnome | xdg-desktop-portal-kde"
  "gstreamer1.0-plugins-base"                             # video and audio (src/video_linux.rs)
  "gstreamer1.0-plugins-good"                             # the sound sink chooser, MP4/MOV, MP3, WAV
  "gstreamer1.0-libav"                                    # H.264, HEVC, ProRes, AAC: most .mp4/.mov/.m4a
  "gstreamer1.0-pulseaudio | gstreamer1.0-pipewire"       # sound on a desktop (else a silent sink)
  "poppler-utils"                                         # PDF slides: pdfinfo and pdftoppm (src/platform/linux_pdf.rs)
  "fonts-noto-core | fonts-dejavu-core"                   # any font at all; a desktop has one already
)
recommends=(
  "gstreamer1.0-plugins-bad"                              # .aif/.aiff
  "gstreamer1.0-alsa"                                     # sound straight to ALSA where there is no sound server
  "fonts-noto-core"                                       # Noto Sans, the font hand-outs print in
  "fonts-noto-cjk"                                        # Hangul, for Korean
  "xdg-utils"                                             # opens a printed PDF in the desktop's viewer
)
join() { local IFS=,; sed 's/,/, /g' <<<"$*"; }
DEPENDS="$linked, $(join "${run_time[@]}")"
RECOMMENDS=$(join "${recommends[@]}")

normalize "$root"
chmod 0755 "$root/usr/bin/$EXE"
(cd "$root" && find usr -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum) >"$root/DEBIAN/md5sums"
cat >"$root/DEBIAN/control" <<EOF
Package: $PKG
Version: $DEB_VERSION
Architecture: $DEB_ARCH
Maintainer: $MAINTAINER
Installed-Size: $(du -sk --exclude=DEBIAN "$root" | cut -f1)
Depends: $DEPENDS
Recommends: $RECOMMENDS
Section: misc
Priority: optional
Homepage: https://worship.tellbadi.com
Description: song lyrics and Bible passages on your church's screen
 Worship Badi puts song lyrics and Bible passages on the projector during a
 service, for the volunteer at the computer: plan the service, load a song,
 and send each slide to the screen with one key. It has themes with image and
 video backgrounds, pictures, videos, audio and PDFs as slides, a stage display
 for the band and extra outputs for a lobby screen or a livestream.
 .
 It sends nothing anywhere and never updates itself in the middle of a
 service. It comes with the King James Version and a few old hymns to try it
 with, added when you ask for them; the rest you bring yourself.
EOF
chmod 0644 "$root/DEBIAN/control" "$root/DEBIAN/md5sums"
stamp "$root"
mkdir -p "$OUT"
rm -f "$DEB"
dpkg-deb --root-owner-group -Zxz --build "$root" "$DEB" >/dev/null

# --- 3. The .tar.gz -------------------------------------------------------------------------
step "Assembling $TGZ"
dir="$stage/tar/$TGZ_NAME"
mkdir -p "$dir"
cp "$BIN" "$dir/$EXE"
cp scripts/linux/install.sh scripts/linux/uninstall.sh "$dir/"
cp scripts/linux/README.txt "$dir/README.txt"
cp LICENSE NOTICES.md "$dir/"
put_share "$dir/share"
normalize "$dir"
chmod 0755 "$dir/$EXE" "$dir/install.sh" "$dir/uninstall.sh"
stamp "$stage/tar"
rm -f "$TGZ"
tar -C "$stage/tar" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
  --format=gnu -cf - "$TGZ_NAME" | gzip -9n >"$TGZ"

# --- 4. Summary -----------------------------------------------------------------------------
mb() { awk -v b="$(stat -c %s "$1")" 'BEGIN { printf "%.1f MB", b / 1048576 }'; }
cat <<EOF

---------------------------------------------------------------
 Worship Badi $VERSION for $(uname -m)
 .deb        $DEB ($(mb "$DEB"))
 .tar.gz     $TGZ ($(mb "$TGZ"))
 Binary      $(mb "$BIN"), stripped; debug file $DEBUG ($(mb "$DEBUG"))
 glibc       $(objdump -T "$BIN" | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -n1) or later
 Depends     $DEPENDS
 Recommends  $RECOMMENDS
---------------------------------------------------------------
EOF
