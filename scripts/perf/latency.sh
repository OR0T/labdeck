#!/usr/bin/env bash
# Keystroke-to-echo time over the terminal WebSocket, alone and while another pane floods.
# usage: scripts/perf/latency.sh [COUNT]
source "$(dirname "$0")/lib.sh"
COUNT="${1:-200}"
(cd "$ROOT" && cargo build --release -q -p labdeck --example latency_bench)
BENCH="$ROOT/target/release/examples/latency_bench"

lab_start
lab_login
PANE="$(lab_tmux display-message -p -t perf:a.0 '#{pane_id}')"

echo "quiet server:"
"$BENCH" "$LAB_PORT" "$LAB_COOKIE" "$PANE" "$COUNT"

# A second pane printing as fast as it can, watched by a client that reads slowly.
lab_tmux new-window -d -t perf -n flood /bin/sh
FLOOD="$(lab_tmux display-message -p -t perf:flood.0 '#{pane_id}')"
BEFORE="$(lab_rss_mb)"
lab_tmux send-keys -t "$FLOOD" 'yes "0123456789 0123456789 0123456789 0123456789 0123456789 0123456789 0123456789"' Enter
curl -s -N --max-time 12 -o /dev/null -H "cookie: $LAB_COOKIE" -H "origin: http://localhost:$LAB_PORT" \
  -H 'connection: upgrade' -H 'upgrade: websocket' -H 'sec-websocket-version: 13' -H 'sec-websocket-key: cGVyZi1vbmx5LWtleS0xMjM=' \
  --limit-rate 200k "http://localhost:$LAB_PORT/ws/term?pane=%25${FLOOD#%}&mode=native" &
sleep 3
echo "while another pane floods:"
"$BENCH" "$LAB_PORT" "$LAB_COOKIE" "$PANE" "$COUNT"
sleep 5
echo "server memory: $BEFORE MB before the flood, $(lab_rss_mb) MB after 8+ seconds of it"
lab_tmux send-keys -t "$FLOOD" C-c
wait %2 2>/dev/null || true
