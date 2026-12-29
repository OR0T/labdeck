# labdeck for Windows x64

The app opens the server's page in WebView2 through Windows OpenSSH.
It uses the same server and web client as the [Mac app](README.md).

## Install and connect

1. Use a Windows x64 machine with WebView2 Runtime and the Windows OpenSSH
   Client optional feature. Check that `ssh -V` works in PowerShell.
2. Set up the host in `%USERPROFILE%\.ssh\config` or use `user@host`.
   Connect once in a terminal, checking the server's host key. Check that
   `ssh -o BatchMode=yes -o ClearAllForwardings=yes my-lab exit` works without
   a prompt, replacing `my-lab` with your SSH host. For a protected
   key, load it in ssh-agent. The connection config stores the host and remote
   port. The walkthrough remembers only that it was shown.
3. Open the [latest stable release](https://github.com/OR0T/labdeck/releases/latest)
   and download `labdeck_<version>_x64-setup.exe` under **Assets**. If the
   installer is still building, use the previous stable release and update
   from the app later. SmartScreen may warn about installers without an
   Authenticode signature. Compare PowerShell's `Get-FileHash` output with
   the `.exe.sha256` file on that release before running the installer.
   It installs for your Windows account. You don't need Rust or Visual Studio.
4. If PowerShell uses `ssh my-lab`, select or enter just `my-lab` in
   **SSH 호스트**. The server port is labdeck's port (default **8770**).
   Set any custom SSH port in the alias's `Port` entry. Enter in either field
   checks first, then connects once the port is confirmed. **서버 확인** checks
   the account, executable, selected and configured ports and prerequisites
   over SSH without installing or starting anything. If neither port works,
   the app checks whether your running labdeck process specified a port.
   It verifies that the server belongs to your account before suggesting it.
   If no port appears, enter the port you used at startup and check again.
5. If prompted, verify the account and port. **서버 실행** starts the existing
   binary. **설치하고 실행** installs the official Linux x86-64 binary in
   `~/.local/bin` and starts it. If the running port differs from the input,
   choose **확인한 포트 적용**. This updates the form only. Then choose **연결**.
   On shared servers, use **서버 확인** to confirm the instance belongs to your
   account. Direct connection only checks that the service looks like labdeck.
6. If asked for a setup code, SSH into the same Linux account and run
   `~/.local/bin/labdeck setup-code`. Enter the code in the app within ten
   minutes and set a labdeck password of at least ten characters. For an
   existing account use its labdeck password.
7. Open **도움말 → Windows 사용법** for the searchable offline guide. After
   sign-in, servers that provide **설정 → 사용 안내** also have in-app help.
   Use **연결 → 서버 선택 및 상태…** to switch or disconnect.
   Relaunching brings back the first window. Closing the main
   window ends the app and its SSH job. Uninstall from Windows Settings.

The app starts its own forward. If localhost port 8770 is busy on either
loopback address, it tries another port. A different port is a different web
origin, so another login may be necessary. If SSH binds IPv4 only, the app
retries with its own dual-stack listener. Check for a conflicting
`LocalForward` in your SSH config if the app cannot verify its listeners.

## Updates

Use **도움말 → 업데이트 확인…** to check for an update. When the menu shows
the version to install, save your work and choose that item to close the app
and run the installer. The Linux server has its own [update settings](../docs/install.md#server).

## First launch and local UI checks

The Windows connection screen shows a three-step walkthrough once on an
idle first launch with no saved host. **건너뛰기** or Esc within the guide
closes it. **처음 연결 안내** replays it, including in the settings window.
**첫 로그인 방법** jumps to the last step after the running port is confirmed.
The walkthrough never submits the form, checks a host or starts a server.

For a browser fixture, serve `ui/index.html` under `tauri.localhost` with
mock Tauri commands and an isolated storage context. Use an empty host,
`remote_port: 8770` and an idle tunnel. Check `#connection-guide[data-step]`
for `host`, `server`, then `login`. Reloading and `#settings` should keep it
closed. The `labdeck.windows.connectionGuide.v1` flag uses local storage,
then session storage if needed. With neither available, replay still works.
Check keyboard focus, Korean input, dark mode and scrolling at 420 × 440
and the wide layout at 1360 × 880. The Node tests below use mock data only.

## Server setup

The embedded `src-tauri/src/windows-server.sh` runs through the system SSH
client with strict host-key checking. Only an explicit action in the local
connection screen starts or installs anything. An offer expires in five minutes.
Check and setup both verify the server state. Setup requires a non-root account,
tmux 3.2+, setsid and nohup. A new install also needs curl, sha256sum and
outbound HTTPS to GitHub. The script pins the official v1.6.13 asset and SHA-256.
When changing the bootstrap version, update both together. The standard
supervisor handles later updates according to the user's server settings.

The server stays running after the app closes. No system packages, scheduled
tasks or port settings are changed. Start it again after a reboot if needed.
Use `~/.local/bin/labdeck status --port N` to check the selected port or
`~/.local/bin/labdeck stop` to stop the account's server.

## Build from source

Use the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/),
including Visual Studio **Build Tools** (C++ desktop workload and Windows SDK),
the stable x64 MSVC Rust toolchain, Node.js 22 or newer and npm. From `mac/`:

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
npm.cmd ci
node --test scripts/connection.test.mjs scripts/windows-help.test.mjs
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm.cmd run tauri -- build --bundles nsis -- --locked
```

Find the installer in `src-tauri/target/release/bundle/nsis/`. The first build
needs network access for dependencies and NSIS. No signing key is needed.
The Windows configuration uses `dev.labdeck.windows` for persistent data
and a separate `latest-windows.json` on official releases. The app verifies
the update signature before offering to install it.

To test a specific commit, download the **labdeck-windows-x64-test** artifact
from its successful **Desktop apps** run. Extract the ZIP to find the NSIS installer.

## Check with a server

Check login persistence on the same port, Korean IME composition, Ctrl+C in
the terminal, file drag and drop, a Sunlight session, external links and
PDF popups. Disconnect, test a dropped SSH session, then close the main
window with settings open and check that its SSH process exits.
