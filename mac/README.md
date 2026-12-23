# labdeck for macOS

A lightweight macOS wrapper (Tauri 2 + system WebKit) for labdeck.

## What it does

- **SSH tunnel management:** Reads host aliases from `~/.ssh/config` (including `Include` files)
  and runs the system `/usr/bin/ssh -N -L ...` so macOS Keychain, `ssh-agent`, `ProxyJump`, and
  `ControlMaster` work identically to a terminal. Passwords and SSH keys are never stored.
- **Port 8770 sharing & takeover:** If `localhost:8770` already serves labdeck for the selected
  host (for example from an open terminal `ssh` session), the app shares it directly and seamlessly
  takes over port `8770` itself if that external session closes. If port `8770` is occupied by
  something else, it falls back to another local port (`8771+`) with an in-process port-rewriting
  proxy and displays the Sunlight `frame_ancestors` notice.
- **Native macOS shell:** Persists WKWebView cookies (`http://localhost:8770/`), allows
  `*.labdeck.localhost` iframes under ATS, opens external links in the default browser, and
  provides standard Mac menus (Settings `Cmd+,`, Reconnect `Cmd+Shift+R`, Reload `Cmd+R`, Zoom
  `Cmd+=`/`-`/`0`, Full Screen, Copy/Paste).

- **Updates itself:** Tauri's updater checks the latest GitHub release's `latest.json` a minute
  after launch and every 6 hours (or now, from **labdeck → 업데이트 확인…**), downloads the
  signed `labdeck-mac-aarch64.app.tar.gz`, verifies it against the public key in
  `tauri.conf.json`, and replaces the app. The release workflow signs it with the
  `TAURI_SIGNING_PRIVATE_KEY` repository secret; local builds make no update files and need no key.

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
