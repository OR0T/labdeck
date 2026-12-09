# labdeck for macOS

A Mac app of labdeck, built and tested on the Mac itself. This document is for the agent that
builds it there; everything below "Decided" was settled with the user on 2026-12-09.

## Why

Today labdeck is used from the Mac in a browser tab over `ssh -L 8770:localhost:8770 server`.
The user wants it as an app of its own:

- light on memory, GPU and CPU, written in Rust;
- with a real terminal in it, Ghostty, which the user can point anywhere: a tmux session on the
  server, an ssh to any host, a local shell. labdeck's own terminal (xterm.js over tmux) stays
  for the browser and the iPad.

If the terminal does not sit well in the app, the app ships without it first. A terminal that
is awkward is worse than none.

## Decided

- macOS only. Apple Silicon first; Intel only if it costs nothing.
- Name: **labdeck**, the same as the web app.
- Approach A of three (below): a Tauri 2 app whose window is labdeck's own web UI in the
  system WebKit, and Ghostty, through its library, for the terminal.
- No paid Apple Developer account. The app is for the user's own Mac, built there, and signed
  ad hoc (the linker's or `codesign -s -`). Another Mac opens it once through System Settings,
  Privacy & Security, "Open Anyway". Notarization, and a signature with a Developer ID, can
  come later without changing the app.

### Approaches considered

| | A. Tauri + libghostty (chosen) | B. All native Rust UI | C. Tauri + Ghostty.app launched |
|---|---|---|---|
| Screens | labdeck's web UI in WKWebView | every screen drawn again (gpui or the like) | as A |
| Terminal | Ghostty's library in native windows of the app | as A | Ghostty.app started with `ssh -t server tmux attach -t <name>` |
| Cost | medium | very large; two UIs to keep | small |
| Why not | | doubles every screen of labdeck for a saving the web UI does not need | the terminal is another app, which is what the user wants to avoid |

## How labdeck works today (what the app has to meet)

- The server is labdeck (Rust, axum) on a Linux machine, listening on `127.0.0.1:8770` only.
  The web UI (React, Vite) is embedded in the server binary and served from `/`.
- A device signs in with a password (and outside, a code); its session is an HttpOnly cookie
  of `localhost:8770` (`server/src/auth.rs`, `server/src/api/auth.rs`). The app's web view is a
  device of its own, listed in labdeck's settings like any other.
- Review tools (tex-mcp-web, html-mcp-web) and Sunlight are relayed by labdeck under
  `http://p<port>-<pass>.labdeck.localhost:8770`, so only port 8770 has to be forwarded. They
  are shown in iframes. Every `*.localhost` name must reach 127.0.0.1 in the app's web view.
- Sunlight lets its pages into a frame only under the origins listed in its
  `config.ini` `frame_ancestors` (today `http://localhost:8770 http://labdeck.localhost:8770
  http://127.0.0.1:8770`). The app must load labdeck as `http://localhost:8770`, not from a
  `tauri://` origin, or Sunlight opens in a tab.
- The desktop (windows, Dock, menu bar) is drawn by the web UI: `web/src/shell/`. On a wide
  screen labdeck already looks like a Mac desktop; the app is its window, not a second desktop.
- The terminal screens: `web/src/session/`. A session's name and its tmux target are in
  `/api/sessions`.

## The app

1. **Connection.** The app keeps the tunnel itself: it runs the system `ssh -N -L
   8770:127.0.0.1:8770 <host>` with the user's `~/.ssh/config` (so keys, ProxyJump and
   ControlMaster work as in a terminal), restarts it when it drops, and shows its state. The
   host is chosen once in the app's settings. If 8770 is taken on the Mac, it uses another local
   port and says that Sunlight's `frame_ancestors` needs that origin too.
2. **Window.** One WKWebView at `http://localhost:<port>/`. Its website data persists, so a
   sign-in stays. Links to other sites open in the default browser. The app's own menu has
   what a Mac app has (Quit, Hide, Full Screen, Reload, the zoom keys); labdeck's menu bar
   inside the page stays as it is.
3. **Terminal (Ghostty).** Built from Ghostty's source (MIT): its macOS library, the one
   Ghostty.app itself embeds (`GhosttyKit`, from `zig build` with the macOS target), called
   from Rust over its C header (`ghostty.h`). Each terminal is a native NSWindow of the app,
   not an overlay on the web view. It is opened:
   - from the app's menu or a key: a local shell, or a command the user typed;
   - from labdeck's page, through a small bridge the app adds to the web view: a session's menu
     gets "Ghostty에서 열기", which opens `ssh -t <host> tmux attach -t <session>`. The page
     shows that item only when the bridge is there, so the browser does not change.
   The library's C interface is not a published, stable API. Pin a Ghostty commit, and keep
   the binding thin, so a change upstream touches one file.
4. **Updates.** Tauri's updater, from GitHub releases of this repository, with its own key (no
   Apple account involved). labdeck's server already updates itself; the app updates only the
   shell, since the screens come from the server.

## Order

1. App, tunnel and web view, without a terminal. This is releasable on its own.
2. A throwaway spike: one Ghostty surface in a window of a Tauri app, typing and resizing,
   running a local shell. It answers whether the library can be embedded without fighting it.
   If it cannot, stop here, ship 1, and report back.
3. The terminal windows and the bridge from labdeck's page.
4. Measure: memory and CPU of the app at rest and with labdeck's desktop open, against the
   same pages in a Safari tab. Write the numbers in the release notes.

## Where it lives

`mac/` in this repository: a Tauri project, the Ghostty binding as a crate of its own, and a
script that builds Ghostty's library at the pinned commit. The server and the web UI are not
changed except for the bridge item in step 3. Releases add `labdeck-mac-<version>.dmg`; the
Linux release is unchanged.

## Not to be done

- Do not draw labdeck's screens again natively, and do not fork the web UI for the app.
- Do not ship a terminal that is worse to type in than Ghostty.app itself.
- Do not store the user's password or ssh keys: ssh's own agent and config do that.

## Left to the builder

- How the Rust side talks to the Ghostty library (bindgen on `ghostty.h`, objc2 for the views),
  and how its build is cached.
- Whether WKWebView resolves `*.localhost` to 127.0.0.1 on the macOS in use. If it does not,
  the app answers those names itself (a custom resolver or a small local proxy on the tunnel's
  port).
- The app's icon, from labdeck's: the Figma file https://www.figma.com/design/C5ZF3rzmLUpo7knmacnoRo (frame "labdeck icon", 1024 px, full bleed), exported as `web/public/icon-512.png`.
