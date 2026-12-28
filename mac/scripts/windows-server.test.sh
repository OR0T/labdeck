#!/bin/sh
# Run the exact SSH stdin script with a temporary home, fake download and server.
set -eu
cd "$(dirname "$0")/../src-tauri/src"
dir=$(mktemp -d)
trap 'rm -rf -- "$dir"' EXIT
export HOME="$dir/home with spaces"
mkdir -p "$HOME" "$dir/tools"
export PATH="$dir/tools:/usr/bin:/bin"
export LABDECK_TMUX="$dir/tools/custom-tmux"
export FIXTURE="$dir"
umask 022

cat > "$dir/tools/id" <<'EOF'
#!/bin/sh
case "$1" in -u) echo 1010 ;; -un) echo reader ;; *) exit 1 ;; esac
EOF
cat > "$dir/tools/custom-tmux" <<'EOF'
#!/bin/sh
echo "tmux next-3.5"
EOF
cat > "$dir/tools/ss" <<'EOF'
#!/bin/sh
test "$3" = 'sport = :9010' || exit 1
if [ -e "$FIXTURE/occupied" ]; then echo LISTEN; fi
EOF
cat > "$dir/tools/curl" <<'EOF'
#!/bin/sh
echo fetch >> "$FIXTURE/log"
while [ "$1" != -o ]; do shift; done
case "$3" in https://github.com/OR0T/labdeck/releases/download/*/labdeck-x86_64-linux) ;; *) exit 1 ;; esac
if [ -e "$FIXTURE/tamper" ]; then echo other > "$2"; else cp "$FIXTURE/server" "$2"; fi
EOF
cat > "$dir/server" <<'EOF'
#!/bin/sh
case "$1" in
    --version) echo "fixture" ;;
    status)
        port=8770
        if [ "$#" = 3 ]; then port=$3; fi
        if [ -e "$FIXTURE/running-$port" ]; then
            echo "running on port $port (pid 123)"
            echo "outside private"
        else
            echo "not running on port $port"
            exit 1
        fi ;;
    supervise)
        test "$2" = --port && test "$3" = 9010 || exit 1
        umask >> "$FIXTURE/masks"
        echo start >> "$FIXTURE/log"
        touch "$FIXTURE/running-$3" ;;
    *) exit 1 ;;
esac
EOF
chmod +x "$dir/tools/"*
sha=$(sha256sum "$dir/server" | awk '{print $1}')
sed "s/^    sha=.*/    sha=$sha/" windows-server.sh > "$dir/request"
bin="$HOME/.local/bin/labdeck"
expect() {
    expected=$1
    shift
    result=$(sh -s -- "$@" < "$dir/request") || { echo "Failed $*"; exit 1; }
    [ "$result" = "
LABDECK $expected" ] || { echo "$* expected $expected, got $result"; exit 1; }
    echo "OK $* -> $expected"
}

expect 'install 1010 reader' check 9010 0
test ! -e "$HOME/.local" && test ! -e "$dir/log" || exit 1
expect CHANGED install 9010 1011
expect CHANGED start 9010 1010
touch "$dir/occupied"
expect BUSY install 9010 1010
test ! -e "$dir/log"
rm "$dir/occupied"
touch "$dir/tamper"
expect HASH install 9010 1010
test ! -e "$bin"
rm "$dir/tamper"
expect 'running 9010' install 9010 1010
expect 'running 9010' check 9010 0
expect 'running 9010' install 9010 1010
cmp "$dir/server" "$bin"
rm "$dir/running-9010"
touch "$dir/running-8770"
expect 'running 8770' check 9010 0
rm "$dir/running-8770"
expect 'start 1010 reader' check 9010 0
expect CHANGED install 9010 1010
expect 'running 9010' start 9010 1010
test "$(cat "$dir/log")" = "$(printf 'fetch\nfetch\nstart\nstart')"
test "$(grep -c '^0*22$' "$dir/masks")" = 2
echo "Verified download checks, start, reuse, user mask and no unexpected writes"
