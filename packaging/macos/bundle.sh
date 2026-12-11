#!/bin/bash
# Builds dist/Controlify-<version>-macos-universal.dmg.
# Signed mode (MACOS_CERTIFICATE set): Developer ID signature, notarization, stapling.
# Ad hoc mode (MACOS_CERTIFICATE empty): ad hoc signature, no notarization, no keychain changes.
# Never add `set -x`: the signed mode handles secrets.
set -euo pipefail

# check_requirement <signing identity> < `codesign -d -r-` output
# Fails unless the designated requirement names our bundle ID and the identity's team ID.
check_requirement() {
  local identity="$1" team out
  team="${identity##*(}"
  team="${team%)}"
  if ! [[ "$team" =~ ^[A-Z0-9]{10}$ ]]; then
    echo "error: no team ID in signing identity" >&2
    return 1
  fi
  out="$(cat)"
  if ! grep -qF 'identifier "com.controlify.app"' <<< "$out"; then
    echo "error: designated requirement lacks identifier \"com.controlify.app\"" >&2
    return 1
  fi
  if ! grep -qE "leaf\[subject\.OU\] = \"?$team([^A-Z0-9]|\$)" <<< "$out"; then
    echo "error: designated requirement lacks team ID $team" >&2
    return 1
  fi
}

# test.sh sources this file for check_requirement only.
if [[ "${BASH_SOURCE[0]}" != "$0" ]]; then return 0; fi

version="${1:?usage: bundle.sh <version>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"

work="$(mktemp -d)"
keychain=""
saved_keychains=()
cleanup() {
  if [[ -n "$keychain" ]]; then
    security delete-keychain "$keychain" 2> /dev/null || true
    if (( ${#saved_keychains[@]} )); then
      security list-keychains -d user -s "${saved_keychains[@]}" || true
    fi
  fi
  rm -rf "$work"
}
trap cleanup EXIT

signed=0
if [[ -n "${MACOS_CERTIFICATE:-}" ]]; then
  signed=1
  : "${MACOS_CERTIFICATE_PASSWORD:?}" "${MACOS_SIGNING_IDENTITY:?}"
  : "${APPLE_NOTARIZATION_KEY:?}" "${APPLE_NOTARIZATION_KEY_ID:?}" "${APPLE_NOTARIZATION_ISSUER_ID:?}"
fi

# 1-2. Universal release binary.
targets="aarch64-apple-darwin x86_64-apple-darwin"
for target in $targets; do
  MACOSX_DEPLOYMENT_TARGET=12.3 cargo build --release --locked -p controlify-app --target "$target"
done

# 3. App bundle.
app="dist/Controlify.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
lipo -create -output "$app/Contents/MacOS/controlify" \
  target/aarch64-apple-darwin/release/controlify target/x86_64-apple-darwin/release/controlify
cp packaging/icons/Controlify.icns "$app/Contents/Resources/Controlify.icns"
sed "s/@VERSION@/$version/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

# 4. Temporary keychain with the Developer ID certificate.
if (( signed )); then
  keychain="$work/signing.keychain-db"
  keychain_password="$(openssl rand -base64 32)"
  search_list="$(security list-keychains -d user)" # fail here, before the list is touched
  while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line#\"}"
    saved_keychains+=("${line%\"}")
  done <<< "$search_list"
  security create-keychain -p "$keychain_password" "$keychain"
  security set-keychain-settings -lut 21600 "$keychain"
  security unlock-keychain -p "$keychain_password" "$keychain"
  printf '%s' "$MACOS_CERTIFICATE" | base64 --decode > "$work/certificate.p12"
  security import "$work/certificate.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign > /dev/null
  rm -f "$work/certificate.p12"
  security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$keychain_password" "$keychain" > /dev/null
  security list-keychains -d user -s "$keychain" ${saved_keychains[@]+"${saved_keychains[@]}"}
  sign=(codesign --force --timestamp --options runtime --keychain "$keychain" --sign "$MACOS_SIGNING_IDENTITY")
else
  sign=(codesign --force --timestamp=none --options runtime --sign -)
fi

# 5-6. Sign the binary, then the bundle, and verify.
"${sign[@]}" "$app/Contents/MacOS/controlify"
"${sign[@]}" "$app"
codesign --verify --deep --strict --verbose=2 "$app"
if (( signed )); then
  codesign -d -r- "$app" 2>&1 | check_requirement "$MACOS_SIGNING_IDENTITY"
fi

# 7-8. DMG with the app and an /Applications link, then sign it.
dmg="dist/Controlify-$version-macos-universal.dmg"
mkdir "$work/dmg"
cp -R "$app" "$work/dmg/"
ln -s /Applications "$work/dmg/Applications"
hdiutil create -volname Controlify -srcfolder "$work/dmg" -ov -format UDZO "$dmg"
if (( signed )); then
  codesign --force --timestamp --keychain "$keychain" --sign "$MACOS_SIGNING_IDENTITY" "$dmg"
else
  codesign --force --timestamp=none --sign - "$dmg"
fi

# 9. Notarize and staple.
if (( signed )); then
  printf '%s' "$APPLE_NOTARIZATION_KEY" | base64 --decode > "$work/notary.p8"
  notary=(--key "$work/notary.p8" --key-id "$APPLE_NOTARIZATION_KEY_ID" --issuer "$APPLE_NOTARIZATION_ISSUER_ID")
  xcrun notarytool submit "$dmg" "${notary[@]}" --wait --output-format json > "$work/notary.json" || true
  # The exit status of submit is not trusted; the status field decides and the log explains.
  status="$(plutil -extract status raw -o - "$work/notary.json" 2> /dev/null || echo unknown)"
  if [[ "$status" != "Accepted" ]]; then
    echo "error: notarization status $status" >&2
    id="$(plutil -extract id raw -o - "$work/notary.json" 2> /dev/null || true)"
    [[ -n "$id" ]] && xcrun notarytool log "$id" "${notary[@]}" >&2 || true
    exit 1
  fi
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
else
  echo "UNSIGNED BUILD: ad hoc signature, not notarized" >&2
fi

echo "$dmg"
