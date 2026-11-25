#!/usr/bin/env bash
# What a first visit downloads: the scripts and stylesheets index.html names, gzipped.
# Font files are not counted; the screens loaded later (terminal, conversation) are listed apart.
set -euo pipefail
DIST="$(cd "$(dirname "$0")/../../web/dist" && pwd)"
gz() { gzip -9 -c "$1" | wc -c; }
total=0
echo "first load:"
for file in index.html $(grep -oE '(src|href)="/assets/[^"]+\.(js|css)"' "$DIST/index.html" | sed -E 's/.*="\/([^"]+)"/\1/'); do
  size="$(gz "$DIST/$file")"
  total=$((total + size))
  printf '  %8d  %s\n' "$size" "$file"
done
printf '  %8d  total (%.1f KB gzip)\n' "$total" "$(echo "$total / 1024" | bc -l)"
echo "loaded when first opened:"
for file in "$DIST"/assets/*.js "$DIST"/assets/*.css; do
  name="assets/$(basename "$file")"
  grep -q "$name" "$DIST/index.html" && continue
  printf '  %8d  %s\n' "$(gz "$file")" "$name"
done
