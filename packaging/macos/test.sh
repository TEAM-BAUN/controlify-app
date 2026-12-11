#!/bin/bash
# Checks bundle.sh's designated-requirement guard against saved `codesign -d -r-` outputs.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=bundle.sh
source "$here/bundle.sh"

identity='Developer ID Application: Example Org (ABCDE12345)'
fail=0
expect() { # expect <pass|fail> <fixture> <identity> [sed script applied to the fixture]
  if sed "${4:-}" "$here/testdata/$2" | check_requirement "$3" > /dev/null 2>&1; then got=pass; else got=fail; fi
  if [[ "$got" == "$1" ]]; then echo "ok: $2 ($1)"; else echo "FAIL: $2 expected $1, got $got"; fail=1; fi
}
expect pass requirement-good.txt "$identity"
# codesign quotes the OU in some outputs and may close a group right after it.
expect pass requirement-good.txt "$identity" 's/= ABCDE12345$/= "ABCDE12345")/'
expect fail requirement-good.txt "$identity" 's/= ABCDE12345$/= ABCDE123456/'
expect fail requirement-bad.txt "$identity"
expect fail requirement-good.txt 'Developer ID Application: Someone Else (ZZZZZ99999)'
expect fail requirement-good.txt "$identity" 's/"com.controlify.app"/"controlify"/'
exit "$fail"
