#!/usr/bin/env bash
# Packs assets/icon/icon.png (1024×1024) into the checked-in icons, so builds need no design tools:
#   AppIcon.icns            macOS (sips and iconutil: skipped, with a note, where they are missing)
#   app.ico                 Windows, 16–256 px (ImageMagick's `magick`)
#   hicolor/<N>x<N>/apps/   Linux, the freedesktop icon theme's sizes, named after APP_ID in src/main.rs (`magick`)
# Run it after changing the icon. icon.png was rendered from icon.svg with headless Chrome:
#   chrome --headless --default-background-color=00000000 --window-size=1024,1024 \
#          --screenshot=assets/icon/icon.png file://$PWD/assets/icon/icon.svg
set -euo pipefail
cd "$(dirname "$0")/../assets/icon"

if command -v sips >/dev/null && command -v iconutil >/dev/null; then
  set_dir=$(mktemp -d)/AppIcon.iconset
  mkdir -p "$set_dir"
  for size in 16 32 128 256 512; do
    sips -z $size $size icon.png --out "$set_dir/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) icon.png --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns -o AppIcon.icns "$set_dir"
  # iconutil packs its PNGs loosely, whatever it is given: the same pixels take 40% less.
  if command -v magick >/dev/null; then
    python3 -I - AppIcon.icns <<'PY'
import struct, subprocess, sys
PACK = ['magick', 'png:-', '-strip', '-define', 'png:compression-level=9', '-define', 'png:compression-filter=0',
        '-define', 'png:compression-strategy=1', '-define', 'png:exclude-chunks=date,time', 'PNG32:-']
icns, out, at = open(sys.argv[1], 'rb').read(), b'', 8
while at < len(icns):
    kind, size = struct.unpack('>4sI', icns[at:at + 8])
    data, at = icns[at + 8:at + size], at + size
    if data.startswith(b'\x89PNG'):
        data = min(data, subprocess.run(PACK, input=data, stdout=subprocess.PIPE, check=True).stdout, key=len)
    out += struct.pack('>4sI', kind, len(data) + 8) + data
open(sys.argv[1], 'wb').write(b'icns' + struct.pack('>I', len(out) + 8) + out)
PY
  fi
  rm -rf "$(dirname "$set_dir")"
  echo "Wrote assets/icon/AppIcon.icns"
else
  echo "Skipped AppIcon.icns: sips and iconutil come with macOS"
fi
magick icon.png -define icon:auto-resize=256,128,64,48,32,24,16 app.ico
echo "Wrote assets/icon/app.ico"

# No metadata or timestamps in the PNGs, so the same icon.png always gives the same bytes.
for size in 16 22 24 32 48 64 128 256 512; do
  mkdir -p "hicolor/${size}x${size}/apps"
  magick icon.png -filter Lanczos -resize "${size}x${size}" -strip -define png:exclude-chunks=date,time \
    "PNG32:hicolor/${size}x${size}/apps/org.worshipbadi.WorshipBadi.png"
done
echo "Wrote assets/icon/hicolor/"
