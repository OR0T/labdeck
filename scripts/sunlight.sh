#!/bin/bash
# Build Sunlight for this Linux server from its source folder and put a ready-to-run copy
# beside its data.
#
#   scripts/sunlight.sh SOURCE_DIR [--prefix DIR] [--port N]
#
# Run it again with a newer source folder to update: the program, its web pages and fonts
# are replaced, while config.ini and data/ (papers, translations, settings) are kept.
# It starts nothing; the command to start Sunlight is printed at the end.
set -euo pipefail

usage() {
  sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'
  exit "${1:-1}"
}

SOURCE=""
PREFIX="$HOME/.local/share/labdeck/tools/sunlight"
PORT=8785
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix) PREFIX="${2:?--prefix needs a folder}"; shift 2 ;;
    --port) PORT="${2:?--port needs a number}"; shift 2 ;;
    -h|--help) usage 0 ;;
    -*) echo "unknown option: $1" >&2; usage ;;
    *) SOURCE="$1"; shift ;;
  esac
done
[ -n "$SOURCE" ] || usage
[ -f "$SOURCE/Cargo.toml" ] && [ -d "$SOURCE/static" ] && [ -d "$SOURCE/fonts" ] || { echo "$SOURCE is not a Sunlight source folder" >&2; exit 1; }
case "$PORT" in ''|*[!0-9]*) echo "--port needs a number" >&2; exit 1 ;; esac
command -v cargo >/dev/null 2>&1 || export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "cargo is needed (https://rustup.rs)" >&2; exit 1; }

SOURCE="$(cd "$SOURCE" && pwd -P)"
# The prefix has folders replaced on every run, so it must not be the source or part of it.
case "$(realpath -m "$PREFIX")/" in
  "$SOURCE"/*) echo "the prefix is inside the source folder; choose another --prefix" >&2; exit 1 ;;
esac
mkdir -p "$PREFIX"
PREFIX="$(cd "$PREFIX" && pwd -P)"

# The build goes under the prefix, so the source folder stays as it was unpacked.
echo "building Sunlight (a few minutes the first time)"
(cd "$SOURCE" && CARGO_TARGET_DIR="$PREFIX/build" cargo build --release --locked)

# PDF engine: the Linux build of the version the source was made for.
WANTED="$(sed -n 's/^BUILD=//p' "$SOURCE/macos/pdfium/VERSION" 2>/dev/null | tr -d '\r')"
[ -n "$WANTED" ] || { echo "cannot tell which pdfium this Sunlight wants ($SOURCE/macos/pdfium/VERSION)" >&2; exit 1; }
case "$(uname -m)" in
  x86_64) ARCH=x64 ;;
  aarch64) ARCH=arm64 ;;
  *) echo "no pdfium build for $(uname -m)" >&2; exit 1 ;;
esac
if [ "$(cat "$PREFIX/pdfium.version" 2>/dev/null)" != "$WANTED" ] || [ ! -f "$PREFIX/libpdfium.so" ]; then
  echo "downloading pdfium $WANTED"
  FETCHED="$(mktemp -d)"
  trap 'rm -rf "$FETCHED"' EXIT
  curl -fsSL -o "$FETCHED/pdfium.tgz" "https://github.com/bblanchon/pdfium-binaries/releases/download/chromium%2F$WANTED/pdfium-linux-$ARCH.tgz"
  tar -xzf "$FETCHED/pdfium.tgz" -C "$FETCHED" lib/libpdfium.so LICENSE
  cp "$FETCHED/lib/libpdfium.so" "$PREFIX/libpdfium.so.new"
  mv -f "$PREFIX/libpdfium.so.new" "$PREFIX/libpdfium.so"
  mkdir -p "$PREFIX/licenses"
  cp "$FETCHED/LICENSE" "$PREFIX/licenses/pdfium-LICENSE"
  printf '%s' "$WANTED" > "$PREFIX/pdfium.version"
fi

# Everything is copied beside its place first and moved in at the end, so a copy that
# fails leaves the installed Sunlight whole. A running Sunlight keeps its old program file
# open, which is why the new one is moved into place and not written over it.
rm -rf "$PREFIX/static.new" "$PREFIX/fonts.new"
cp "$PREFIX/build/release/sunlight" "$PREFIX/sunlight.new"
cp -R "$SOURCE/static" "$PREFIX/static.new"
cp -R "$SOURCE/fonts" "$PREFIX/fonts.new"
find "$PREFIX/static.new" "$PREFIX/fonts.new" -name '._*' -delete
mv -f "$PREFIX/sunlight.new" "$PREFIX/sunlight"
for part in static fonts; do
  rm -rf "$PREFIX/$part"
  mv "$PREFIX/$part.new" "$PREFIX/$part"
done
sed -n 's/^version = "\(.*\)"/\1/p' "$SOURCE/Cargo.toml" | head -1 > "$PREFIX/VERSION"
[ -f "$PREFIX/config.ini" ] || printf '; Sunlight\nport=%s\n' "$PORT" > "$PREFIX/config.ini"

SET_PORT="$(sed -n 's/^port *= *//p' "$PREFIX/config.ini" | head -1)"
echo
echo "Sunlight $(cat "$PREFIX/VERSION") is in $PREFIX (port $SET_PORT)"
echo "start it in a tmux window; if an older one is running, stop that first:"
echo "  SUNLIGHT_NO_BROWSER=1 $PREFIX/sunlight"
echo "then forward the port as well: ssh -L $SET_PORT:localhost:$SET_PORT ..."
