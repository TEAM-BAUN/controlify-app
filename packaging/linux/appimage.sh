#!/bin/bash
# Builds dist/Controlify-<version>-x86_64.AppImage on x86_64 Linux,
# then checks what the AppImage bundles and that it runs `--version`.
set -euo pipefail

version="${1:?usage: appimage.sh <version>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

# Pinned upstream releases; the hashes were computed from the downloaded assets.
linuxdeploy_url="https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage"
linuxdeploy_sha256="c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"
plugin_url="https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage"
plugin_sha256="992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3"
# The plugin's appimagetool would otherwise download the runtime from the unpinned `continuous` release.
runtime_url="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
runtime_sha256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# fetch <url> <sha256> <dest>
fetch() {
  curl -fsSL -o "$3" "$1"
  if ! echo "$2  $3" | sha256sum -c --status -; then
    echo "error: SHA-256 mismatch for $1" >&2
    exit 1
  fi
  chmod +x "$3"
}

# 1. Release binary.
cargo build --release --locked -p controlify-app

# 2. Tools. linuxdeploy finds the plugin next to itself.
mkdir "$work/tools"
fetch "$linuxdeploy_url" "$linuxdeploy_sha256" "$work/tools/linuxdeploy-x86_64.AppImage"
fetch "$plugin_url" "$plugin_sha256" "$work/tools/linuxdeploy-plugin-appimage-x86_64.AppImage"
fetch "$runtime_url" "$runtime_sha256" "$work/runtime-x86_64"

# 3. AppImage. linuxdeploy wants the icon file named after the desktop file's Icon= key.
# Its excludelist names libxcb.so.1 but not libxcb-xkb.so.1 (a libxkbcommon-x11 dependency),
# which must match the system libxcb, so every libxcb* stays with the system.
cp packaging/icons/controlify-256.png "$work/controlify.png"
out="$root/dist/Controlify-$version-x86_64.AppImage"
mkdir -p dist
rm -f "$out"
LDAI_OUTPUT="$out" LDAI_RUNTIME_FILE="$work/runtime-x86_64" APPIMAGE_EXTRACT_AND_RUN=1 "$work/tools/linuxdeploy-x86_64.AppImage" \
  --appdir "$work/AppDir" \
  -e target/release/controlify \
  -d packaging/linux/controlify.desktop \
  -i "$work/controlify.png" \
  --exclude-library 'libxcb*' \
  --output appimage

# 4. Bundle check: system graphics, display and libc stay out; xkbcommon is in; the binary runs.
(cd "$work" && "$out" --appimage-extract > /dev/null)
lib="$work/squashfs-root/usr/lib"
forbidden="$(find "$lib" \( -name 'libvulkan*' -o -name 'libGL*' -o -name 'libEGL*' \
  -o -name 'libwayland-*' -o -name 'libX11*' -o -name 'libxcb*' -o -name 'libc.so*' \) -printf '%f\n')"
if [[ -n "$forbidden" ]]; then
  echo "error: AppImage bundles system libraries:" >&2
  echo "$forbidden" >&2
  exit 1
fi
if [[ ! -e "$lib/libxkbcommon.so.0" ]]; then
  echo "error: AppImage lacks libxkbcommon.so.0" >&2
  exit 1
fi
reported="$("$work/squashfs-root/AppRun" --version)"
if [[ "$reported" != "Controlify $version" ]]; then
  echo "error: AppRun --version printed '$reported', expected 'Controlify $version'" >&2
  exit 1
fi
echo "$out"
