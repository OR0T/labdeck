#!/usr/bin/env bash
# Builds labdeck, installs the binary and starts it under its supervisor.
#
#   scripts/install.sh [--port N] [--prefix DIR] [--public-host NAME] [--sunlight DIR] [--cron] [--no-start]
#
#   --port N      port to listen on (default: `port` in the settings file, else 8770)
#   --public-host NAME  also answer under this name, for a tunnel from outside (see README)
#   --prefix DIR  install to DIR/bin instead of ~/.local/bin
#   --sunlight DIR  also build Sunlight from its source folder DIR (see scripts/sunlight.sh)
#   --cron        also add the start-on-reboot line to your crontab
#   --no-start    build and copy only
set -euo pipefail
cd "$(dirname "$0")/.."

PORT=""
PREFIX="$HOME/.local"
CRON=0
START=1
PUBLIC=""
SUNLIGHT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --port) PORT="$2"; shift 2 ;;
    --prefix) PREFIX="$2"; shift 2 ;;
    --public-host) PUBLIC="$2"; shift 2 ;;
    --sunlight) SUNLIGHT="$2"; shift 2 ;;
    --cron) CRON=1; shift ;;
    --no-start) START=0; shift ;;
    -h|--help) sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

TMUX_BIN="${LABDECK_TMUX:-$(command -v tmux || true)}"
[ -x "$HOME/.local/bin/tmux" ] && [ -z "${LABDECK_TMUX:-}" ] && TMUX_BIN="$HOME/.local/bin/tmux"
[ -n "$TMUX_BIN" ] || { echo "tmux was not found; install tmux 3.2 or newer" >&2; exit 1; }

scripts/build.sh
# labdeck starts Sunlight by itself once it is there, so building it is all there is to do.
if [ -n "$SUNLIGHT" ]; then
  echo "building Sunlight (a few minutes the first time)"
  scripts/sunlight.sh "$SUNLIGHT" >/dev/null
  echo "installed Sunlight in $HOME/.local/share/labdeck/tools/sunlight"
fi

DEST="$PREFIX/bin/labdeck"
mkdir -p "$PREFIX/bin"
# Stop the running one first: the binary cannot be replaced while it is the server.
if [ "$START" = 1 ] && [ -x "$DEST" ]; then
  "$DEST" stop >/dev/null || true
fi
install -m 755 target/release/labdeck "$DEST.new"
mv -f "$DEST.new" "$DEST"
echo "installed $DEST"

# The settings of this installation, for its owner to fill in. One that exists is left alone.
SETTINGS="${LABDECK_CONFIG:-$HOME/.config/labdeck/config.toml}"
if [ ! -e "$SETTINGS" ]; then
  mkdir -p "$(dirname "$SETTINGS")"
  cp config.example.toml "$SETTINGS"
  echo "wrote $SETTINGS (every line is a comment; edit it to change a setting)"
fi

ARGS="supervise"
STATUS="status"
if [ -n "$PORT" ]; then
  ARGS="supervise --port $PORT"
  STATUS="status --port $PORT"
fi
if [ -n "$PUBLIC" ]; then
  [[ "$PUBLIC" =~ ^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$ ]] || { echo "--public-host takes a host name such as labdeck.example.com" >&2; exit 2; }
  ARGS="$ARGS --public-host $PUBLIC"
fi
CRON_LINE="@reboot PATH=$(dirname "$TMUX_BIN"):/usr/local/bin:/usr/bin:/bin LABDECK_TMUX=$TMUX_BIN $DEST $ARGS >/dev/null 2>&1"

if [ "$START" = 1 ]; then
  # shellcheck disable=SC2086
  LABDECK_TMUX="$TMUX_BIN" setsid nohup "$DEST" $ARGS >/dev/null 2>&1 &
  for _ in $(seq 100); do
    "$DEST" $STATUS >/dev/null 2>&1 && break
    sleep 0.1
  done
  if "$DEST" $STATUS; then
    echo "open http://localhost:<that port> (forward the port over SSH from another machine)"
    echo "first sign-in: run '$DEST setup-code' and enter the code on that page"
  else
    echo "labdeck did not start; see ~/.local/state/labdeck/labdeck.log" >&2
    exit 1
  fi
fi

if [ "$CRON" = 1 ]; then
  echo "adding to crontab: $CRON_LINE"
  # shellcheck source=scripts/cron.sh
  source scripts/cron.sh
  add_cron_line "$CRON_LINE"
  echo "added; check with 'crontab -l'"
else
  echo "to start after a reboot, run this script with --cron, or add this line with 'crontab -e':"
  echo "  $CRON_LINE"
fi
