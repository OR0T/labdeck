#!/usr/bin/env bash
# Builds the web app, then the server binary that embeds it.
set -euo pipefail
cd "$(dirname "$0")/.."
(cd web && { [ -d node_modules ] || npm ci --no-audit --no-fund; } && npm run build)
cargo build --release -p labdeck
