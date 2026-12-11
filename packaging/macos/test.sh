#!/bin/bash
# Checks bundle.sh's signing-team guards against saved `codesign -d -r-` outputs.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source-path=SCRIPTDIR source=bundle.sh
source "$here/bundle.sh"

team='ABCDE12345' # MACOS_TEAM_ID
fail=0
report() { # report <expected> <got> <label>
  if [[ "$2" == "$1" ]]; then echo "ok: $3 ($1)"; else echo "FAIL: $3 expected $1, got $2"; fail=1; fi
}
expect() { # expect <pass|fail> <fixture> <team ID> [sed script applied to the fixture]
  if sed "${4:-}" "$here/testdata/$2" | check_requirement "$3" > /dev/null 2>&1; then got=pass; else got=fail; fi
  report "$1" "$got" "$2 ${4:-}"
}
expect_identity() { # expect_identity <pass|fail> <signing identity> <team ID>
  if check_identity_team "$2" "$3" > /dev/null 2>&1; then got=pass; else got=fail; fi
  report "$1" "$got" "identity '$2' vs '$3'"
}
expect pass requirement-good.txt "$team"
# codesign quotes the OU in some outputs and may close a group right after it.
expect pass requirement-good.txt "$team" 's/= ABCDE12345$/= "ABCDE12345")/'
expect fail requirement-good.txt "$team" 's/= ABCDE12345$/= ABCDE123456/'
expect fail requirement-bad.txt "$team"
# The requirement names a team other than MACOS_TEAM_ID.
expect fail requirement-good.txt 'ZZZZZ99999'
expect fail requirement-good.txt "$team" 's/= ABCDE12345$/= ZZZZZ99999/'
expect fail requirement-good.txt "$team" 's/"com.controlify.app"/"controlify"/'
expect fail requirement-good.txt ''
expect_identity pass 'Developer ID Application: Example Org (ABCDE12345)' "$team"
expect_identity fail 'Developer ID Application: Someone Else (ZZZZZ99999)' "$team"
expect_identity fail 'Developer ID Application: Example Org' "$team"
expect_identity fail 'Developer ID Application: Example Org (ABCDE12345)' ''
exit "$fail"
