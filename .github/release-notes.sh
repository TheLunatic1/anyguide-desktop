#!/usr/bin/env bash
# Prints the text of a release: the section "## v<version>" of RELEASE_NOTES.md,
# and which file to choose. Fails if there is no such section or it is empty.
set -euo pipefail

version="$1"
notes="$(awk -v want="v$version" '
  { sub(/\r$/, "") }
  /^## / { inside = ($2 == want); next }
  inside { print }
' "$(dirname "$0")/../RELEASE_NOTES.md")"

if [ -z "${notes//[[:space:]]/}" ]; then
  echo "No text for v$version in RELEASE_NOTES.md" >&2
  exit 1
fi

cat <<END
$notes

### Which file do I need?

- **\`AnyGuide-$version-setup.msi\`** installs AnyGuide and adds it to your Start menu. You do not need administrator rights.
- **\`AnyGuide-$version-portable.exe\`** is the same program without installing. Save it in any folder and double-click it.

You need 64-bit Windows. AnyGuide is made and tested on Windows 11. Windows may warn you about an unknown publisher, because the program is not signed yet: choose **More info**, then **Run anyway**. \`SHA256SUMS.txt\` is for checking that a download is complete.
END
