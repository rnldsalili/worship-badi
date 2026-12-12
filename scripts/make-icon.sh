#!/usr/bin/env bash
# Packs assets/icon/icon.png (1024×1024) into assets/icon/AppIcon.icns.
# Run it after changing the icon; the .icns is checked in so bundle.sh needs no design tools.
# icon.png was rendered from icon.svg with headless Chrome:
#   chrome --headless --default-background-color=00000000 --window-size=1024,1024 \
#          --screenshot=assets/icon/icon.png file://$PWD/assets/icon/icon.svg
set -euo pipefail
cd "$(dirname "$0")/../assets/icon"

set_dir=$(mktemp -d)/AppIcon.iconset
mkdir -p "$set_dir"
for size in 16 32 128 256 512; do
  sips -z $size $size icon.png --out "$set_dir/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) icon.png --out "$set_dir/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o AppIcon.icns "$set_dir"
rm -rf "$(dirname "$set_dir")"
echo "Wrote assets/icon/AppIcon.icns"
