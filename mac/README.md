# labdeck for macOS

A lightweight macOS wrapper (Tauri 2 + system WebKit) for labdeck.

The [Windows x64 app](WINDOWS.md) builds from this directory too. The server
contract below applies to both apps. The menu, SSH and update instructions
on this page describe macOS.

## What it does

- **SSH tunnel management:** Reads host aliases from `~/.ssh/config` (including `Include` files)
  and runs the system `/usr/bin/ssh -N -L ...` so macOS Keychain, `ssh-agent`, `ProxyJump`, and
  `ControlMaster` work identically to a terminal. Passwords and SSH keys are never stored.
- **Port 8770 sharing & takeover:** If `localhost:8770` already serves labdeck for the selected
  host (for example from an open terminal `ssh` session), the app shares it directly and seamlessly
  takes over port `8770` itself if that external session closes. If port `8770` is occupied by
  something else, it falls back to another local port (`8771+`) with an in-process port-rewriting
  proxy.
- **Native macOS shell:** Persists WKWebView cookies (`http://localhost:8770/`), allows
  `*.labdeck.localhost` iframes under ATS, opens external links in the default browser, and
  provides standard Mac menus (Settings `Cmd+,`, Reconnect `Cmd+Shift+R`, Reload `Cmd+R`, Zoom
  `Cmd+=`/`-`/`0`, Full Screen, Copy/Paste).

- **Updates itself:** Tauri's updater checks the latest GitHub release's `latest.json` a minute
  after launch and every 6 hours (or now, from **labdeck → 업데이트 확인…**), downloads the
  signed `labdeck-mac-aarch64.app.tar.gz`, verifies it against the public key in
  `tauri.conf.json`, and replaces the app. The release workflow signs it with the
  `TAURI_SIGNING_PRIVATE_KEY` repository secret; local builds make no update files and need no key.

## What the app expects of the server

The app may be older or newer than the server. It relies on these, and `server/tests/app.rs` and the server's relay and guard tests hold them:

- `GET /api/auth/state` answers 200 without signing in, with JSON that has `configured` and `authed`, not in chunks. The app knows by it that a port already in use is labdeck.
- `HEAD /` answers below 500 once labdeck is up, and `GET /` is the page.
- The server takes requests whose `Host` is `localhost`, `127.0.0.1` or `labdeck.localhost` with its own port. Where the app has labdeck on another port, its proxy puts the server's port in `Host`, `Origin` and `Referer`, and the app's own back in `Location`.
- Tools opened from the page are at `p<port>-<pass>.labdeck.localhost`, with labdeck's port.
- For the Windows app's server setup, `labdeck status --port N` says `running on port N` or `not running on port N` first, `labdeck supervise --port N` starts the server, and `serve.pid` and `supervise.pid` lie in `~/.local/share/labdeck` (`server/tests/supervise.rs`).

## Build locally (macOS, Apple Silicon)

Prerequisites: Rust toolchain (`rustc`/`cargo`) and Node.js (`npm`). No Xcode.app required
(macOS Command Line Tools suffice).

```bash
# Run Rust unit tests
cargo test --locked --manifest-path mac/src-tauri/Cargo.toml

# Install Tauri CLI and build labdeck.app (ad-hoc signed with `codesign -s -`)
cd mac
npm ci --no-audit --no-fund
./node_modules/.bin/tauri build --bundles app -- --locked

# Package compressed DMG + SHA-256
./scripts/make-dmg.sh
```

Outputs:
- `mac/src-tauri/target/release/bundle/macos/labdeck.app`
- `mac/src-tauri/target/release/bundle/dmg/labdeck-mac-<version>.dmg`

To regenerate every icon of the Mac app and the web app from `web/icon/`:

```bash
cd web && node scripts/icons.mjs
```

## Opening on another Mac

Builds are ad-hoc signed (`codesign -s -`, no paid Apple Developer account). On another Mac,
macOS Gatekeeper will block the first launch; open it once via **System Settings → Privacy &
Security → Open Anyway**.
