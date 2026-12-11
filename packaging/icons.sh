#!/usr/bin/env bash
# Generates every app icon from assets/logo/logo.svg. Run by hand after the logo changes;
# the outputs are committed. Needs: brew install librsvg imagemagick (iconutil is macOS).
set -euo pipefail

for tool in rsvg-convert magick iconutil; do
  command -v "$tool" >/dev/null || { echo "missing tool: $tool" >&2; exit 1; }
done

root="$(cd "$(dirname "$0")/.." && pwd)"
svg="$root/assets/logo/logo.svg"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

png() { rsvg-convert -w "$1" -h "$1" "$svg" -o "$2"; }

# macOS: iconset with 16, 32, 128, 256, 512 and their @2x (up to 1024).
set_dir="$tmp/Controlify.iconset"
mkdir "$set_dir"
for s in 16 32 128 256 512; do
  png "$s" "$set_dir/icon_${s}x${s}.png"
  png $((s * 2)) "$set_dir/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$set_dir" -o "$tmp/Controlify.icns"

# Windows exe icon.
ico_pngs=()
for s in 16 24 32 48 64 256; do
  png "$s" "$tmp/ico-$s.png"
  ico_pngs+=("$tmp/ico-$s.png")
done
magick "${ico_pngs[@]}" "$tmp/controlify.ico"

# Linux and MSIX.
png 256 "$tmp/controlify-256.png"
png 50 "$tmp/StoreLogo.png"
png 44 "$tmp/Square44x44Logo.png"
png 150 "$tmp/Square150x150Logo.png"

mkdir -p "$root/packaging/icons" "$root/packaging/windows/Assets"
cp "$tmp/Controlify.icns" "$tmp/controlify.ico" "$tmp/controlify-256.png" "$root/packaging/icons/"
cp "$tmp/StoreLogo.png" "$tmp/Square44x44Logo.png" "$tmp/Square150x150Logo.png" "$root/packaging/windows/Assets/"
echo "icons written to packaging/icons and packaging/windows/Assets"
