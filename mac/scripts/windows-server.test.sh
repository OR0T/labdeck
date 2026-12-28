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
        echo "$port" >> "$FIXTURE/checked"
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
sed -e "s/^    sha=.*/    sha=$sha/" -e 's|/proc/\$pid|$FIXTURE/proc/$pid|g' windows-server.sh > "$dir/request"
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

# The app started a server at a custom port. A second device only knows its own default.
# Use our live pid for kill -0 and a fixture for its executable and arguments.
state="$HOME/.local/share/labdeck"
proc="$dir/proc/$$"
mkdir -p "$state" "$proc"
for bad in 0 1 -2 99999999999 malformed; do
    echo "$bad" > "$state/serve.pid"
    expect UNKNOWN check 9010 0
done
echo "$$" > "$state/saved"
ln -sfn "$state/saved" "$state/serve.pid"
expect UNKNOWN check 9010 0
mv "$state/saved" "$state/serve.pid"
ln -s "$bin" "$proc/exe"
expect ACTIVE check 9010 0
# A slow service at one of the ports already checked must not get another probe.
for seen in 9010 8770; do
    printf 'labdeck\000serve\000--port\000%s\000' "$seen" > "$proc/cmdline"
    : > "$dir/checked"
    expect ACTIVE check 9010 0
    test "$(cat "$dir/checked")" = "$(printf '9010\n8770')" || { cat "$dir/checked"; exit 1; }
done
printf 'labdeck\000serve\000--port\0009008\000' > "$proc/cmdline"
expect ACTIVE check 9010 0

# The child and its supervisor both advertise 9008. Borrow the new shell's pid
# for the supervisor so kill -0 sees two live processes without a background job.
: > "$dir/checked"
result=$(sh -ec '
    echo "$$" > "$HOME/.local/share/labdeck/supervise.pid"
    mkdir "$FIXTURE/proc/$$"
    ln -s "$HOME/.local/bin/labdeck" "$FIXTURE/proc/$$/exe"
    printf "labdeck\000supervise\000--port=9008\000" > "$FIXTURE/proc/$$/cmdline"
    exec sh -s -- check 9010 0
' < "$dir/request")
test "$result" = "
LABDECK ACTIVE" || { echo "$result"; exit 1; }
test "$(cat "$dir/checked")" = "$(printf '9010\n8770\n9008')" || { cat "$dir/checked"; exit 1; }
rm "$state/supervise.pid"
echo "OK queried the child and supervisor's port only once"

touch "$dir/running-9008"
expect 'running 9008' check 9010 0
expect 'running 9008' start 9010 1010

# A mismatched pid, program or port is not permission to connect or start another server.
printf 'labdeck\000stop\000--port\0009008\000' > "$proc/cmdline"
expect ACTIVE check 9010 0
printf 'labdeck\000serve\000--port\0009008x\000' > "$proc/cmdline"
expect ACTIVE check 9010 0
printf 'labdeck\000serve\000--port\0000\000' > "$proc/cmdline"
touch "$dir/running-0"
expect ACTIVE check 9010 0
printf 'labdeck\000serve\000--port\00065536\000' > "$proc/cmdline"
touch "$dir/running-65536"
expect ACTIVE check 9010 0
mv "$state/serve.pid" "$state/supervise.pid"
printf 'labdeck\000supervise\000--port=9008\000' > "$proc/cmdline"
expect 'running 9008' check 9010 0
# The supervisor has reused a stale child's pid. Still try the matching role.
cp "$state/supervise.pid" "$state/serve.pid"
expect 'running 9008' check 9010 0
ln -sfn "$dir/server" "$proc/exe"
expect ACTIVE check 9010 0
expect ACTIVE start 9010 1010
rm "$state/serve.pid" "$state/supervise.pid" "$dir/running-9008"

expect 'start 1010 reader' check 9010 0
expect CHANGED install 9010 1010
expect 'running 9010' start 9010 1010
test "$(cat "$dir/log")" = "$(printf 'fetch\nfetch\nstart\nstart')"
test "$(grep -c '^0*22$' "$dir/masks")" = 2
echo "Verified download checks, start, port discovery, reuse, user mask and no unexpected writes"
