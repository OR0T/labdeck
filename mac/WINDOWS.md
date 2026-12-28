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
4. Select the host and connect. Use **연결 → 서버 선택 및 상태…** to switch or
   disconnect. Relaunching brings back the first window. Closing the main
   window ends the app and its SSH job. Uninstall from Windows Settings.

The app starts its own forward. If localhost port 8770 is busy on either
loopback address, it tries another port. A different port is a different web
origin, so another login may be necessary. For tools that require 8770, free
that port first. Check for a conflicting `LocalForward` or a forced
`AddressFamily` in your SSH config if the app cannot verify its listeners.

## Build from source

Use the [Tauri Windows prerequisites](https://v2.tauri.app/start/prerequisites/),
including Visual Studio **Build Tools** (C++ desktop workload and Windows SDK),
the stable x64 MSVC Rust toolchain, Node.js 22 or newer and npm. From `mac/`:

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-msvc"
npm.cmd ci
node --test scripts/connection.test.mjs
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
