#!/usr/bin/env bash
# Memory of the server after sitting with no browser connected.
# usage: scripts/perf/idle_memory.sh [SECONDS]
source "$(dirname "$0")/lib.sh"
SECONDS_IDLE="${1:-60}"
lab_start
sleep "$SECONDS_IDLE"
echo "resident memory after ${SECONDS_IDLE}s idle: $(lab_rss_mb) MB"
