#!/bin/sh
# Builds the app icons from assets/icons/hideterm.svg:
#   hideterm.icns          macOS, with the platform's margin around the tile;
#   hideterm.png           256 px, the tile filling the square (windows,
#                          notifications, Linux);
#   hideterm.ico           Windows, the tile filling the square, 16 to 256 px;
#   site/apple-touch-icon  180 px, from site/icon.svg, the website's own drawing.
# Rasterizes with librsvg and ImageMagick in a container; iconutil runs here.
set -eu
cd "$(dirname "$0")/.."
icons=assets/icons
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# The same drawing, cropped to the tile (plus room for its shadow).
sed 's/viewBox="0 0 1024 1024"/viewBox="92 92 840 840"/' $icons/hideterm.svg > "$work/full.svg"
cp $icons/hideterm.svg "$work/mac.svg"
cp site/icon.svg "$work/site.svg"

docker run --rm -v "$work:/w" debian:stable-slim sh -c '
  set -e
  apt-get update -qq >/dev/null && apt-get install -y -qq librsvg2-bin imagemagick >/dev/null
  cd /w && mkdir -p hideterm.iconset
  for s in 16 32 128 256 512; do
    rsvg-convert -w $s -h $s mac.svg -o hideterm.iconset/icon_${s}x${s}.png
    rsvg-convert -w $((s*2)) -h $((s*2)) mac.svg -o hideterm.iconset/icon_${s}x${s}@2x.png
  done
  rsvg-convert -w 256 -h 256 full.svg -o hideterm.png
  rsvg-convert -w 180 -h 180 site.svg -o apple-touch-icon.png
  for s in 16 24 32 48 64 128 256; do rsvg-convert -w $s -h $s full.svg -o ico-$s.png; done
  convert ico-16.png ico-24.png ico-32.png ico-48.png ico-64.png ico-128.png ico-256.png hideterm.ico
'
iconutil -c icns "$work/hideterm.iconset" -o $icons/hideterm.icns
cp "$work/hideterm.png" "$work/hideterm.ico" $icons/
cp "$work/apple-touch-icon.png" site/
ls -l $icons site/apple-touch-icon.png
