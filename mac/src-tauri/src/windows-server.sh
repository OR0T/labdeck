#!/bin/sh
# Sent over stdin to sh. Only the operation, port and numeric uid are arguments.
# check is read-only. start never installs. install never replaces an existing file.
set -eu
finish() { printf '\nLABDECK %s\n' "$*"; exit 0; }

status() {
    if reply=$("$bin" status "$@" 2>/dev/null); then
        port_found=$(printf '%s\n' "$reply" | awk 'NR==1 && /^running on port [0-9]+( |$)/ {print $4}')
        [ -n "$port_found" ] || finish UNKNOWN
        finish running "$port_found"
    else
        case "$reply" in
            'not running on port '*) last_port=${reply#not running on port } ;;
            *) finish UNKNOWN ;;
        esac
    fi
}

# A port given to supervise need not be in the settings read by bare "status".
# Only the live Labdeck process in this account's pid file may suggest a port.
status_from_pid() {
    candidate=$(
        cd "/proc/$pid" 2>/dev/null || exit 1
        [ -O . ] && [ exe -ef "$bin" ] || exit 1
        LC_ALL=C awk -v role="$role" '
            BEGIN { RS = "\0" }
            NR == 2 && $0 != role { exit }
            NR > 2 && ($0 == "--port" || /^--port=/) {
                if ($0 == "--port") { if (getline != 1) exit }
                else sub(/^--port=/, "")
                if (/^[0-9]+$/ && length($0) <= 5 && $0+0 > 0 && $0+0 <= 65535) print $0+0
                exit
            }' cmdline 2>/dev/null
    ) || return 0
    # The child and supervisor can both repeat a port whose health check already timed out.
    case "$candidate" in ''|"$port"|"$configured_port"|"$last_port") return 0 ;; esac
    # A pid or command line alone never proves ownership. Check the instance-id.
    status --port "$candidate"
}

check_port() {
    if command -v ss >/dev/null; then
        listeners=$(ss -H -ltn "sport = :$port" 2>/dev/null) || finish PORT
        [ -z "$listeners" ] || finish BUSY
    else
        # Minimal Linux installations may not have iproute2.
        set -- /proc/net/tcp
        if [ -e /proc/net/tcp6 ]; then set -- "$@" /proc/net/tcp6; fi
        occupied=$(awk -v p="$(printf ':%04X' "$port")" '$4 == "0A" && substr($2,length($2)-4)==p {print 1; exit}' "$@") || finish PORT
        [ -z "$occupied" ] || finish BUSY
    fi
}

install_binary() {
    # Pin the official static bootstrap binary. Its supervisor handles future updates.
    url=https://github.com/OR0T/labdeck/releases/download/v1.6.13/labdeck-x86_64-linux
    sha=3b1ea96937f213b639ad0808e6b0220e9e184f6469ad65ebe65c83a936df8d24
    mkdir -p "$HOME/.local/bin" || finish WRITE
    tmp=$(mktemp "$bin.XXXXXXXX") || finish WRITE
    trap 'rm -f -- "$tmp"' EXIT
    curl -q -fsSL --proto '=https' --proto-redir '=https' --max-time 90 \
        --max-filesize 35000000 -o "$tmp" "$url" || finish FETCH
    printf '%s  %s\n' "$sha" "$tmp" | sha256sum -c - >/dev/null || finish HASH
    chmod 700 "$tmp" && "$tmp" --version >/dev/null || finish EXEC
    check_port
    # Atomic creation only, even if a second PC installed it in the meantime.
    ln -T -- "$tmp" "$bin" || finish WRITE
}

main() {
    action=$1
    port=$2
    export PATH="$HOME/.local/bin:$PATH"
    uid=$(id -u)
    if [ "$action" != check ] && [ "$uid" != "$3" ]; then finish CHANGED; fi
    bin=$(command -v labdeck || true)
    if [ -n "$bin" ]; then
        case "$bin" in /*) ;; *) finish UNKNOWN ;; esac
        # status verifies /api/health against this user's instance-id.
        status --port "$port"
        status
        configured_port=$last_port
        needed=start
    else
        bin="$HOME/.local/bin/labdeck"
        if [ -e "$bin" ] || [ -L "$bin" ]; then finish WRITE; fi
        needed=install
    fi
    if [ "$action" != check ] && [ "$action" != "$needed" ]; then finish CHANGED; fi
    [ "$(uname -s)" = Linux ] || finish OS
    active=no
    for role in serve supervise; do
        file="$HOME/.local/share/labdeck/$role.pid"
        [ ! -L "$file" ] || finish UNKNOWN
        [ -e "$file" ] || continue
        [ -f "$file" ] && [ -O "$file" ] || finish UNKNOWN
        pid=$(cat "$file") || finish UNKNOWN
        case "$pid" in ''|*[!0-9]*|0*|1) finish UNKNOWN ;; esac
        [ "$pid" -le 2147483647 ] 2>/dev/null || finish UNKNOWN
        if kill -0 "$pid" 2>/dev/null; then
            # A reused child pid shouldn't hide a verifiable supervisor.
            active=yes
            if [ "$needed" = start ]; then status_from_pid; fi
        elif [ -d "/proc/$pid" ]; then
            finish UNKNOWN
        fi
    done
    [ "$active" = no ] || finish ACTIVE
    [ "$uid" != 0 ] || finish ROOT
    check_port
    if [ -z "${LABDECK_TMUX:-}" ]; then LABDECK_TMUX=$(command -v tmux || true); fi
    "$LABDECK_TMUX" -V 2>/dev/null | awk '
        {sub(/^tmux (next-)?/, ""); split($0, v, /[.]/)}
        v[1]+0>3 || (v[1]+0==3 && v[2]+0>=2) {ok=1}
        END {exit !ok}' || finish TMUX
    command -v setsid >/dev/null && command -v nohup >/dev/null || finish TOOLS
    if [ "$needed" = install ]; then
        [ "$(uname -m)" = x86_64 ] || finish OS
        command -v curl >/dev/null && command -v sha256sum >/dev/null || finish DOWNLOAD_TOOLS
    fi
    if [ "$action" = check ]; then finish "$needed" "$uid" "$(id -un)"; fi

    if [ "$action" = install ]; then
        original_mask=$(umask)
        umask 077
        install_binary
        umask "$original_mask"
    fi
    cd "$HOME"
    export LABDECK_TMUX
    setsid nohup "$bin" supervise --port "$port" </dev/null >/dev/null 2>&1 &
    n=0
    while [ "$n" -lt 30 ]; do
        status --port "$port"
        n=$((n+1))
        sleep 0.4
    done
    finish START
}

main "$@" </dev/null
