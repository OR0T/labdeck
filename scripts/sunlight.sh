#!/bin/bash
# Installs Sunlight's Linux release (https://suffier1.github.io/sunlight/#linux) for this user,
# or updates it when it is there.
#
#   scripts/sunlight.sh
#
# The package goes to ~/.local/opt/sunlight and its command to ~/.local/bin/sunlight; the library
# stays in ~/.local/share/sunlight. Nothing is started: labdeck starts Sunlight when the papers
# screen opens. Sunlight then checks for its own new versions (`sunlight update`).
set -euo pipefail

if [ $# -gt 0 ]; then
  case "$1" in
    -h|--help) sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "scripts/sunlight.sh takes no arguments (Sunlight now comes as a release, not a source folder)" >&2; exit 2 ;;
  esac
fi

SITE="${SUNLIGHT_SITE:-https://suffier1.github.io/sunlight}"
COMMAND="$HOME/.local/bin/sunlight"
command -v curl >/dev/null || { echo "curl is needed" >&2; exit 1; }

if [ -x "$COMMAND" ]; then
  exec "$COMMAND" update
fi

case "$(uname -m)" in
  x86_64) ;;
  *) echo "Sunlight's Linux release is for x86-64 only; this is $(uname -m)" >&2; exit 1 ;;
esac
command -v sha256sum >/dev/null || { echo "sha256sum is needed to check the download" >&2; exit 1; }

# The site's list: its version, file name and SHA-256.
INFO="$(curl -q -fsS --proto '=https,file' --max-time 30 "$SITE/linux.json")" || { echo "cannot read $SITE/linux.json" >&2; exit 1; }
field() { printf '%s' "$INFO" | grep -o "\"$1\": *\"[^\"]*\"" | head -n1 | sed 's/.*: *"\(.*\)"/\1/' || true; }
VERSION="$(field version)"
FILE="$(field file)"
SHA="$(field sha256)"
[[ "$VERSION" =~ ^[0-9]+(\.[0-9]+)*$ && "$FILE" == "sunlight-$VERSION-linux-x64.tar.gz" && "$SHA" =~ ^[0-9a-f]{64}$ ]] ||
  { echo "$SITE/linux.json does not name a package; download it from $SITE/#linux" >&2; exit 1; }

FETCHED="$(mktemp -d)"
trap 'rm -rf "$FETCHED"' EXIT
echo "downloading Sunlight $VERSION"
curl -q -fsSL --proto '=https,file' --max-time 900 -o "$FETCHED/$FILE" "$SITE/$FILE"
[ "$(sha256sum "$FETCHED/$FILE" | cut -d' ' -f1)" = "$SHA" ] || { echo "the download's SHA-256 is not the one $SITE lists; nothing was installed" >&2; exit 1; }
tar -xzf "$FETCHED/$FILE" -C "$FETCHED" --no-same-owner
PACKAGE="$FETCHED/${FILE%.tar.gz}"
[ -x "$PACKAGE/install.sh" ] && [ "$(cat "$PACKAGE/VERSION" 2>/dev/null)" = "$VERSION" ] || { echo "the package is not what $SITE lists" >&2; exit 1; }
"$PACKAGE/install.sh"
