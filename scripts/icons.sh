#!/usr/bin/env bash
# Renders assets/crosshair.svg into the icon files that each system wants. Run it after changing
# the drawing. It needs rsvg-convert, ImageMagick, llvm-rc and Python.
set -euo pipefail
cd "$(dirname "$0")/../assets"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# macOS wants an empty margin around the tile. Elsewhere it would only make the icon smaller.
sed 's/viewBox="[^"]*"/viewBox="92 92 840 840"/' crosshair.svg >"$work/tight.svg"
rsvg-convert -w 512 -h 512 crosshair.svg -o crosshair.png
rsvg-convert -w 64 -h 64 "$work/tight.svg" -o tray.png

sizes=(16 20 24 32 40 48 64 128 256)
for size in "${sizes[@]}"; do rsvg-convert -w "$size" -h "$size" "$work/tight.svg" -o "$work/$size.png"; done
magick $(printf "$work/%s.png " "${sizes[@]}") "$work/crosshair.ico"
echo '1 ICON "crosshair.ico"' >"$work/crosshair.rc"
llvm-rc /FO crosshair.res "$work/crosshair.rc"

for size in 16 32 64 128 256 512 1024; do rsvg-convert -w "$size" -h "$size" crosshair.svg -o "$work/mac$size.png"; done
python3 - "$work" <<'PY'
import struct, sys
# Which size each entry holds. Those from ic11 on are for displays with twice the pixels.
kinds = {"icp4": 16, "icp5": 32, "ic07": 128, "ic08": 256, "ic09": 512, "ic10": 1024, "ic11": 32, "ic12": 64, "ic13": 256, "ic14": 512}
body = b""
for kind, size in kinds.items():
    png = open(f"{sys.argv[1]}/mac{size}.png", "rb").read()
    body += kind.encode() + struct.pack(">I", len(png) + 8) + png
open("crosshair.icns", "wb").write(b"icns" + struct.pack(">I", len(body) + 8) + body)
PY
