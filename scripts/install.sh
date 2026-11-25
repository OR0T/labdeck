#!/usr/bin/env bash
# Builds labdeck, installs the binary and starts it under its supervisor.
#
#   scripts/install.sh [--port N] [--prefix DIR] [--cron] [--no-start]
#
#   --port N      port to listen on (default 8770)
#   --prefix DIR  install to DIR/bin instead of ~/.local/bin
#   --cron        also add the start-on-reboot line to your crontab
#   --no-start    build and copy only
set -euo pipefail
cd "$(dirname "$0")/.."

PORT=8770
PREFIX="$HOME/.local"
CRON=0
START=1
while [ $# -gt 0 ]; do
  case "$1" in
    --port) PORT="$2"; shift 2 ;;
    --prefix) PREFIX="$2"; shift 2 ;;
    --cron) CRON=1; shift ;;
    --no-start) START=0; shift ;;
    -h|--help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

TMUX_BIN="${LABDECK_TMUX:-$(command -v tmux || true)}"
[ -x "$HOME/.local/bin/tmux" ] && [ -z "${LABDECK_TMUX:-}" ] && TMUX_BIN="$HOME/.local/bin/tmux"
[ -n "$TMUX_BIN" ] || { echo "tmux was not found; install tmux 3.2 or newer" >&2; exit 1; }

scripts/build.sh

DEST="$PREFIX/bin/labdeck"
mkdir -p "$PREFIX/bin"
# Stop the running one first: the binary cannot be replaced while it is the server.
if [ "$START" = 1 ] && [ -x "$DEST" ]; then
  "$DEST" stop >/dev/null || true
fi
install -m 755 target/release/labdeck "$DEST.new"
mv -f "$DEST.new" "$DEST"
echo "installed $DEST"

ARGS="supervise"
[ "$PORT" = 8770 ] || ARGS="supervise --port $PORT"
CRON_LINE="@reboot PATH=$(dirname "$TMUX_BIN"):/usr/local/bin:/usr/bin:/bin LABDECK_TMUX=$TMUX_BIN $DEST $ARGS >/dev/null 2>&1"

if [ "$START" = 1 ]; then
  # shellcheck disable=SC2086
  LABDECK_TMUX="$TMUX_BIN" setsid nohup "$DEST" $ARGS >/dev/null 2>&1 &
  for _ in $(seq 100); do
    "$DEST" status --port "$PORT" >/dev/null 2>&1 && break
    sleep 0.1
  done
  if "$DEST" status --port "$PORT"; then
    echo "open http://localhost:$PORT (forward the port over SSH from another machine)"
    echo "first sign-in: run '$DEST setup-code' and enter the code on that page"
  else
    echo "labdeck did not start; see ~/.local/state/labdeck/labdeck.log" >&2
    exit 1
  fi
fi

if [ "$CRON" = 1 ]; then
  # Keep every other line; replace only an earlier labdeck line.
  { crontab -l 2>/dev/null | grep -v 'labdeck supervise' || true; echo "$CRON_LINE"; } | crontab -
  echo "added to crontab: $CRON_LINE"
else
  echo "to start after a reboot, run this script with --cron, or add this line with 'crontab -e':"
  echo "  $CRON_LINE"
fi
