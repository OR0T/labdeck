# labdeck for Windows x64

The app opens the server's page in WebView2 through Windows OpenSSH.
It uses the same server and web client as the [Mac app](README.md).

## Try a build

1. Use a Windows x64 machine with WebView2 Runtime and the Windows OpenSSH
   Client optional feature. Check that `ssh -V` works in PowerShell.
2. Set up the host in `%USERPROFILE%\.ssh\config` or use `user@host`.
   Connect once in a terminal, checking the server's host key. Check that
   `ssh -o BatchMode=yes <host> exit` works without a prompt. For a protected
   key, load it in ssh-agent. The app stores the host and remote port only.
3. Download the **labdeck-windows-x64-test** artifact from a successful
   **Desktop apps** run for the commit you want to test. Extract the ZIP and
   run the NSIS setup executable. It installs for the current user. Test
   builds have no Authenticode signature and may trigger SmartScreen.
4. Choose a host or type an alias. **서버 확인** checks the account, executable,
   selected and configured ports, and prerequisites over SSH without installing anything.
   The server checks that the instance belongs to this account. If the
   configured port differs, choose **확인한 포트 적용** before **연결**.
   Direct connection only checks that the remote service looks like labdeck.
   On shared servers, confirm your account's port before signing in.
5. If prompted, check the account and port. **서버 실행** starts the existing
   binary. **설치하고 실행** installs the official Linux x86-64 binary in
   `~/.local/bin` and starts it. Choose **연결** once the server responds.
   For first sign-in run `~/.local/bin/labdeck setup-code` on that server.
6. Open **도움말 → Windows 사용법** for the offline, searchable guide.
   Use **연결 → 서버 선택 및 상태…** to switch or
   disconnect. Relaunching brings back the first window. Closing the main
   window ends the app and its SSH job. Uninstall from Windows Settings.

The app starts its own forward. If localhost port 8770 is busy on either
loopback address, it tries another port. A different port is a different web
origin, so another login may be necessary. If SSH binds IPv4 only, the app
retries with its own dual-stack listener. Check for a conflicting
`LocalForward` in your SSH config if the app cannot verify its listeners.

## Server setup

The embedded `src-tauri/src/windows-server.sh` runs through the system SSH
client with strict host-key checking. Only an explicit action in the local
connection screen starts or installs anything. An offer expires in five minutes.
Check and setup both verify the server state. Setup requires a non-root account,
tmux 3.2+, setsid and nohup. A new install also needs curl, sha256sum and
outbound HTTPS to GitHub. The script pins the official v1.6.12 asset and SHA-256.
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
and a separate `latest-windows.json` on official releases. Until the
maintainer publishes the signed Windows update, use a new installer to
upgrade. A background check can download an update. Only the **도움말**
install action closes the app and starts the verified installer.

## Check with a server

Check login persistence on the same port, Korean IME composition, Ctrl+C in
the terminal, file drag and drop, a Sunlight session, external links and
PDF popups. Disconnect, test a dropped SSH session, then close the main
window with settings open and check that its SSH process exits.
