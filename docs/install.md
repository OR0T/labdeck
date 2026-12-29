# Install and update

## Requirements

- Server: Linux and tmux 3.2 or newer.
- Building from source: stable Rust and Node.js 22 (built and tested with 22.20).

## Server installation

The [Windows app](../mac/WINDOWS.md) can install the prebuilt server for your account on x86-64 Linux.

To build from source, clone the repository on the server and run the install script.

```bash
git clone https://github.com/OR0T/labdeck.git
cd labdeck
scripts/install.sh            # build, copy to ~/.local/bin/labdeck, start
scripts/install.sh --cron     # same, and start again after every reboot
```

The server compiles into a single Rust binary with the web app embedded. It runs from the home folder of the user who starts it and finds tmux, Claude Code, and GPUs automatically.

| Option | Effect |
|---|---|
| `--cron` | Add the `@reboot` line to your crontab |
| `--sunlight` | Install or update [Sunlight](papers.md#sunlight) now instead of waiting until Papers opens |
| `--port N` | Listen on port `N` (default: `port` in `config.toml`, else `8770`) |
| `--public-host NAME` | Also accept requests for `NAME` from a named tunnel (see [Access and security](access.md#fixed-address-with-a-cloudflare-named-tunnel)) |
| `--prefix DIR` | Install to `DIR/bin/labdeck` instead of `~/.local/bin/labdeck` |
| `--no-start` | Build and copy the binary without starting it |

Without `--cron`, the script prints the crontab line and leaves your crontab unchanged. If your tmux binary is not the first `tmux` on `PATH`, set `LABDECK_TMUX=/path/to/tmux`.

## Server commands

| Command | Effect |
|---|---|
| `labdeck supervise` | Run the server and restart it if it exits (started by `scripts/install.sh`) |
| `labdeck serve` | Run the server in the foreground |
| `labdeck stop` | Stop the supervisor and the server |
| `labdeck status` | Report whether labdeck answers on its port, and print the outside address while open |
| `labdeck setup-code` | Print a one-time code for setting or resetting the password |
| `labdeck config` | Print the active settings and where each value came from |
| `labdeck claude-status` | Status-line helper for recording Claude Code limits (see [AI usage](server.md#ai-usage)) |

State (password hash, signed-in devices, saved commands) lives in `~/.local/share/labdeck`. The log is `~/.local/state/labdeck/labdeck.log`, rotated at 10 MB with one older file kept. Passwords, cookies, terminal input, and conversation text are never logged.

## Automatic updates

### Server

An installed server checks this repository's releases for updates on its own:

1. One minute after starting, and every 6 hours after that, the supervisor checks GitHub for the latest release.
2. When a newer release exists, it downloads the static x86-64 Linux binary, verifies its SHA-256 checksum, and checks that the binary runs on this machine.
3. It replaces `~/.local/bin/labdeck` and restarts the server. Terminals live in tmux and keep running, and open browser pages reconnect.
4. The new version has to answer within a minute. If it ends or stays silent, the supervisor puts the previous version back, starts it, and does not take that release again. The page says so, and the next release is tried as usual.

Update activity is logged under `~/.local/state/labdeck/labdeck.log` on lines starting with `supervise:`.

To disable automatic updates, set `update = false` in `~/.config/labdeck/config.toml`. A binary running from a build directory under `target/` and a server started directly with `labdeck serve` are never replaced. Installations older than 1.1.0 have no updater; pull and run `scripts/install.sh` once.

### Windows app

The [Windows x64 app](../mac/WINDOWS.md) checks for a newer version
one minute after launch and every six hours. Choose **도움말 → 업데이트 확인…** to check now.
The app downloads and verifies the update in the background. Save your work and choose
`앱을 종료하고 labdeck <version> 설치` in the same menu when ready. The Linux server updates separately.

### Mac app

The Mac app also updates from the same GitHub releases. One minute after launch and every 6 hours, it reads `latest.json` from the latest release, downloads the signed update, verifies its signature, and replaces the running app.

The new version takes effect on the next start, or immediately from the labdeck menu via the installed-version restart item (`labdeck <version> 설치됨`, Restart). Use the check item (`업데이트 확인...`, Check for updates) in the labdeck menu to check right away. Mac app versions older than 1.3.12 have no updater; install the `.dmg` once.

## Mac app

labdeck for macOS is an app of about 8 MB that displays labdeck in its own window using macOS's built-in WebKit and manages the SSH tunnel automatically.

- Download `labdeck-mac-<version>.dmg` from the [latest release](https://github.com/OR0T/labdeck/releases/latest) and drag labdeck to Applications.
- The app is ad-hoc signed and unnotarised, so macOS blocks the first launch. Open System Settings, go to Privacy & Security, and click Open Anyway.
- Pick a host from your `~/.ssh/config` and the app runs the system `ssh` command, so your keys, `ssh-agent`, `ProxyJump`, and Keychain work the same as in a terminal. The app never stores passwords or keys.
- If port `8770` is already forwarded (for example by an `ssh` session you opened yourself), the app uses that connection.
- The app has no separate native terminal yet; terminals run inside the labdeck window.

To build the Mac app from source, see [mac/README.md](../mac/README.md).
