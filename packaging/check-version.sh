#!/bin/bash
# check-version.sh <tag>: exits 0 only when <tag> is `v` + the controlify-app crate version.
set -euo pipefail
tag="${1:?usage: check-version.sh <tag>}"
here="$(cd "$(dirname "$0")" && pwd)"
version="$(cargo metadata --no-deps --format-version 1 --manifest-path "$here/../Cargo.toml" |
  jq -r '.packages[] | select(.name == "controlify-app") | .version')"
if [[ "$tag" != "v$version" ]]; then
  echo "tag $tag does not match crate version $version" >&2
  exit 1
fi
