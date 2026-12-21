#!/bin/sh
# Builds the app icons from assets/icons/hideterm.svg:
#   hideterm.icns          macOS, with the platform's margin around the tile;
#   hideterm.png           256 px, the tile filling the square (windows,
#                          notifications, Linux);
#   hideterm.ico           Windows, the tile filling the square, 16 to 256 px;
#   site/apple-touch-icon  180 px, the tile filling the square.
# Needs resvg (cargo install resvg) and macOS's iconutil. The corners stay
# transparent.
set -eu
cd "$(dirname "$0")/.."
icons=assets/icons
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The same drawing, cropped to the tile (plus room for its shadow).
sed 's/viewBox="0 0 1024 1024"/viewBox="92 92 840 840"/' $icons/hideterm.svg > "$work/full.svg"

mkdir "$work/hideterm.iconset"
for s in 16 32 128 256 512; do
  resvg -w $s -h $s $icons/hideterm.svg "$work/hideterm.iconset/icon_${s}x${s}.png"
  resvg -w $((s * 2)) -h $((s * 2)) $icons/hideterm.svg "$work/hideterm.iconset/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$work/hideterm.iconset" -o $icons/hideterm.icns

resvg -w 256 -h 256 "$work/full.svg" $icons/hideterm.png
resvg -w 180 -h 180 "$work/full.svg" site/apple-touch-icon.png
for s in 16 24 32 48 64 128 256; do
  resvg -w $s -h $s "$work/full.svg" "$work/ico-$s.png"
done

# An .ico is a directory of PNG images.
python3 -I - "$work" $icons/hideterm.ico <<'PY'
import struct, sys
work, out = sys.argv[1], sys.argv[2]
sizes = [16, 24, 32, 48, 64, 128, 256]
images = [open(f"{work}/ico-{s}.png", "rb").read() for s in sizes]
data = struct.pack("<HHH", 0, 1, len(sizes))
offset = 6 + 16 * len(sizes)
for size, image in zip(sizes, images):
    side = size % 256
    data += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(image), offset)
    offset += len(image)
open(out, "wb").write(data + b"".join(images))
PY
ls -l $icons site/apple-touch-icon.png
