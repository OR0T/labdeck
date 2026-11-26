#!/usr/bin/env bash
# Packs the source as one archive to hand to someone, without the history or working notes.
#
#   scripts/pack.sh [OUTPUT_DIR]     (default: the folder above this one)
#
# What is committed is packed; changes that are not committed are left out.
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' server/Cargo.toml | head -1)"
NAME="labdeck-$VERSION-beta"
OUT="$(cd "${1:-..}" && pwd)/$NAME.tar.gz"
[ -z "$(git status --porcelain)" ] || echo "note: uncommitted changes are not in the archive" >&2
git archive --format=tar.gz --prefix="$NAME/" -o "$OUT" HEAD -- . ':!docs'
echo "$OUT"
