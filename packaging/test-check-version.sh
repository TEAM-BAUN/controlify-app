#!/bin/bash
# Checks check-version.sh against the current crate version (2.0.0 when written).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
version="$(cargo metadata --no-deps --format-version 1 --manifest-path "$here/../Cargo.toml" |
  jq -r '.packages[] | select(.name == "controlify-app") | .version')"
next="${version%.*}.$((${version##*.} + 1))"

fail=0
expect() { # expect <0|1> <tag>; a mismatch must also name both versions
  local got=0 err
  err="$("$here/check-version.sh" "$2" 2>&1 > /dev/null)" || got=$?
  if [[ "$1" == 1 && "$err" != *"tag $2 does not match crate version $version"* ]]; then got="$got, message '$err'"; fi
  if [[ "$got" == "$1" ]]; then echo "ok: $2 exits $1"; else echo "FAIL: $2 expected exit $1, got $got"; fail=1; fi
}
expect 0 "v$version"
expect 1 "v$next"
expect 1 "$version"
expect 1 "v$version-rc1"
exit "$fail"
