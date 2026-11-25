# Shared by the measuring scripts: a throwaway labdeck on a spare port with its own
# tmux server and state directory. Nothing here touches the real installation.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="$ROOT/target/release/labdeck"
TMUX_BIN="${LABDECK_TMUX:-$HOME/.local/bin/tmux}"
[ -x "$BIN" ] || { echo "build first: scripts/build.sh" >&2; exit 1; }

lab_start() {
  LAB_DIR="$(mktemp -d)"
  LAB_SOCKET="labdeck-perf-$$"
  LAB_PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
  lab_tmux new-session -d -s perf -n a -x 120 -y 40 /bin/sh
  "$BIN" serve --port "$LAB_PORT" --tmux "$TMUX_BIN" --tmux-socket "$LAB_SOCKET" \
    --state-dir "$LAB_DIR/state" --claude-dir "$LAB_DIR/claude" --proc-dir "$LAB_DIR/proc" 2>"$LAB_DIR/log" &
  LAB_PID=$!
  trap lab_stop EXIT
  for _ in $(seq 100); do
    curl -fs "http://localhost:$LAB_PORT/api/health" >/dev/null 2>&1 && return 0
    sleep 0.05
  done
  echo "labdeck did not start" >&2; exit 1
}

lab_tmux() { env -u TMUX "$TMUX_BIN" -L "$LAB_SOCKET" -f /dev/null "$@"; }

# Sets a password and leaves the session cookie in LAB_COOKIE.
lab_login() {
  local code
  code="$("$BIN" setup-code --state-dir "$LAB_DIR/state" | head -1 | sed 's/Setup code: //')"
  LAB_COOKIE="$(curl -fs -D - -o /dev/null -H "origin: http://localhost:$LAB_PORT" -H 'content-type: application/json' \
    -d "{\"code\":\"$code\",\"password\":\"perf-only-password\",\"remember\":false}" \
    "http://localhost:$LAB_PORT/api/auth/setup" | tr -d '\r' | sed -n 's/^set-cookie: \([^;]*\).*/\1/ip')"
}

lab_rss_mb() { awk '/VmRSS/ {printf "%.1f", $2/1024}' "/proc/$LAB_PID/status"; }

lab_stop() {
  kill "$LAB_PID" 2>/dev/null || true
  wait "$LAB_PID" 2>/dev/null || true
  lab_tmux kill-server 2>/dev/null || true
  rm -rf "$LAB_DIR"
}
