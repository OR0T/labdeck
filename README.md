# labdeck

[![tests](https://github.com/OR0T/labdeck/actions/workflows/tests.yml/badge.svg)](https://github.com/OR0T/labdeck/actions/workflows/tests.yml)
[![license](https://img.shields.io/github/license/OR0T/labdeck)](LICENSE)
[![release](https://img.shields.io/github/v/release/OR0T/labdeck)](https://github.com/OR0T/labdeck/releases/latest)
[![rust](https://img.shields.io/badge/rust-stable-orange?logo=rust)](server/Cargo.toml)
[![node](https://img.shields.io/badge/node-22-339933?logo=nodedotjs&logoColor=white)](web/package.json)
[![tmux](https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white)](#requirements)
[![server](https://img.shields.io/badge/server-linux-lightgrey?logo=linux&logoColor=white)](#requirements)
[![mac app](https://img.shields.io/badge/app-macOS-lightgrey?logo=apple&logoColor=white)](#mac-app)

labdeck lets you work on a research server from a phone, a tablet or a desktop browser. It shows
your tmux sessions as live terminals, the Claude Code running in them as a chat, and the server's
CPU, memory, GPUs, files, papers and paper review tools, all in one page.

The server is a single Rust binary with the web app built in. It listens on `127.0.0.1` only, so
you reach it through an SSH port forward (or the [Mac app](#mac-app), or an optional
[tunnel](#reaching-labdeck-from-outside)).

![The labdeck desktop in a browser. A command typed into a tmux session prints the epochs of a training run. The server screen opens in a second window with meters for CPU, memory, disks, the AI subscription and the GPUs, and the two windows are put side by side.](docs/images/desktop.gif)

**Contents:**
[Quick start](#quick-start) ·
[Screens](#screens) ·
[Mac app](#mac-app) ·
[Install and update](#install-and-update) ·
[Settings](#settings) ·
[Signing in](#signing-in) ·
[Reaching labdeck from outside](#reaching-labdeck-from-outside) ·
[Commands](#commands) ·
[Terminals and tmux](#terminals-and-tmux) ·
[Files](#files) ·
[Server and jobs](#server-and-jobs) ·
[Review tools](#review-tools) ·
[Papers](#papers) ·
[Desktop and windows](#desktop-and-windows) ·
[Development](#development)

## Quick start

1. On the server, build and start labdeck (the build needs Rust and Node.js 22):

   ```
   git clone https://github.com/OR0T/labdeck.git
   cd labdeck
   scripts/install.sh --cron
   ```

2. On your own device, forward the port:

   ```
   ssh -L 8770:localhost:8770 you@server
   ```

   and open `http://localhost:8770` in a browser.

3. On the server, run `labdeck setup-code`. Enter the code on the page and choose a password.

That is all. labdeck works from the home folder of whoever starts it and finds tmux, Claude Code
and the GPUs by itself. Everything below is optional.

## Screens

The interface is in Korean. In this README each button is given in English, followed by the label
you see on screen, for example Settings (설정).

| Screen | Label | What you do there |
|---|---|---|
| Sessions | 세션 (터미널 in a window) | open a tmux session as a terminal, or read and answer the Claude Code running in it |
| Files | 파일 | browse, view, download and upload files |
| Server | 서버 | watch CPU, memory, disks, GPUs, your jobs and your AI subscription limits |
| Pages | 페이지 | open the tex-mcp-web and html-mcp-web review servers you have running |
| Papers | 논문 | read the PDFs in `~/papers` and write on them |
| Settings | 설정 | theme, layout, password, authenticator app, access from outside |

On a phone each screen fills the display, with the menu along the bottom:

![Four labdeck screens on a phone: the list of tmux sessions, a conversation with Claude Code about a training run that stopped, the terminal of the same session with a row of keys under it, and the server screen with its meters.](docs/images/phone.png)

A pane that runs Claude Code is shown as a conversation, and what you type goes to it. Each tool
call is folded to one line, and new turns appear as they are written. Terminal (터미널) at the
top shows the same pane as a terminal.

<img src="docs/images/chat.gif" width="300" alt="A conversation with Claude Code on a phone. A new question appears, then the command Claude runs to answer it, then the answer.">

On a screen 600 px wide or more (a tablet, an unfolded phone, a laptop) every screen opens as a
window on a desktop, as in the first picture. See [Desktop and windows](#desktop-and-windows).

### On an iPhone or iPad

labdeck can live on the home screen like an app. In Safari, open labdeck, tap Share, then
Add to Home Screen. It then opens full screen, without the browser's address bar.

## Mac app

labdeck for macOS is a small app (about 8 MB) that shows labdeck in its own window, using the
Mac's built-in WebKit. It also manages the SSH tunnel for you.

- Download `labdeck-mac-<version>.dmg` from the
  [latest release](https://github.com/OR0T/labdeck/releases/latest) and drag labdeck to
  Applications.
- The app is not notarised by Apple. The first time, macOS blocks it: open
  System Settings → Privacy & Security and click Open Anyway.
- Pick a host from your `~/.ssh/config` and the app runs the system `ssh` for you, so your keys,
  `ssh-agent`, `ProxyJump` and Keychain work as they do in a terminal. Passwords and keys are
  never stored by the app.
- If port 8770 is already forwarded (for example by an `ssh` you opened yourself), the app uses
  that connection.

It does not include a terminal of its own yet; terminals are labdeck's own, inside the window.
Building it yourself is described in [`mac/README.md`](mac/README.md).

## Requirements

- Server: Linux and tmux 3.2 or newer.
- To build: Rust (stable) and Node.js 22 (built and tested with 22.20).

## Install and update

```
scripts/install.sh            # build, copy to ~/.local/bin/labdeck, start
scripts/install.sh --cron     # the same, and start again after every reboot
```

| Option | Effect |
|---|---|
| `--sunlight` | also install [Sunlight](#sunlight) now, instead of when the Papers screen first opens |
| `--port N` | use another port (default: the settings file's, else 8770) |
| `--prefix DIR` | install somewhere else |
| `--no-start` | build and copy only |

Without `--cron` the script only prints the crontab line and changes nothing. If your tmux is not
the first one on `PATH`, set `LABDECK_TMUX=/path/to/tmux`.

### Updates

An installed labdeck updates itself from this repository's releases.

1. One minute after it starts, and every 6 hours after that, it asks GitHub for the latest release.
2. If the release is newer, it downloads the build for it (one static x86-64 Linux binary that
   runs on any distribution), checks its SHA-256 and that it runs on this machine.
3. It replaces `~/.local/bin/labdeck` and restarts. Terminals live in tmux, so they keep running,
   and open pages reconnect.

The log (`~/.local/state/labdeck/labdeck.log`, lines starting with `supervise:`) says what it did.

To stop updates, put `update = false` in the settings file. A binary built in a checkout (under
`target/`) and a server started with `labdeck serve` are never replaced. Installations older than
1.1.0 have no updater: pull and run `scripts/install.sh` once.

The Mac app updates itself too, from the same releases. A minute after it starts and every 6
hours, it fetches `latest.json` from the latest release, downloads the new app, checks its
signature and puts it in place of the running one. The new version runs from the next start, or
at once with **labdeck → labdeck … 설치됨 — 다시 시작** (Restart). **labdeck → 업데이트 확인…**
(Check for updates) checks now. Mac apps older than 1.3.12 have no updater: install the `.dmg`
once.

## Settings

Everything that differs between accounts or machines is in `~/.config/labdeck/config.toml`. The
installer puts [`config.example.toml`](config.example.toml) there the first time, with every line
commented out. An existing file is never touched.

```toml
port = 8770
home = "~"                    # where the file browser starts
papers = "~/papers"           # the paper library
disks = ["/", "~"]            # folders whose disks the server screen reports
```

The example file lists the rest: tmux, the outside name, the programs used for GPU and AI numbers,
and shared cloud pods.

- `labdeck config` prints the settings in use and where each one came from. Restart labdeck after
  a change.
- Order of precedence: command-line option, then environment variable (`LABDECK_TMUX`,
  `LABDECK_PAPERS`, `LABDECK_NVIDIA_SMI`, `LABDECK_AGY`, `LABDECK_CLOUDFLARED`,
  `LABDECK_PUBLIC_HOST`), then the file.
- A misspelt key stops the server and names the line, so it never runs with settings you did not
  write. `LABDECK_CONFIG=/path/to/file` reads another file.

labdeck never names a user, home folder or host in its code. Its state is in
`~/.local/share/labdeck`, and your own tool descriptions go in `~/.config/labdeck/tools`.

## Signing in

1. Forward the port from your device, with the same number on both sides:
   `ssh -L 8770:localhost:8770 you@server`. In Termius: Port Forwarding, local, 8770 to
   `localhost:8770`.
2. Open `http://localhost:8770`.
3. On the server, run `labdeck setup-code`. Enter the code and choose a password of at least ten
   characters. The code works once, for ten minutes.

Forgot the password? Click Forgot password (비밀번호를 잊었습니다) on the sign-in page and use a
new setup code.

Settings (설정) lists the signed-in devices under names guessed from their browsers, such as
"iPad · Safari". Rename (이름 바꾸기) on this device's row gives it a name of your own, up to 40
characters; saving an empty name brings back the guessed one.

The address must be `localhost:<port>`, `127.0.0.1:<port>` or `labdeck.localhost:<port>`. Any
other host name is refused, except the outside name you set (below).

## Reaching labdeck from outside

You can reach labdeck from anywhere without a VPN. labdeck still listens on `127.0.0.1` only;
on request it starts a Cloudflare quick tunnel, which gets an https address under
`trycloudflare.com` and carries its requests to labdeck's port. You need no Cloudflare account and
no domain. The address changes every time you open it.

1. Put [`cloudflared`](https://github.com/cloudflare/cloudflared/releases) in `~/.local/bin` (or
   set `LABDECK_CLOUDFLARED=/path/to/cloudflared`) and restart labdeck.
2. Open labdeck as usual (on `localhost`), go to Settings (설정) → Add authenticator app
   (인증 앱 등록), scan the code with an authenticator app and enter the six digits. Signing in
   from outside asks for the password and the app's code, so this step is required.
3. Click Open from outside (밖에서 열기) in Settings. The address appears there after a few
   seconds, and `labdeck status` on the server prints it too. Close (닫기) shuts it at once.

Good to know:

- Access from outside is closed whenever labdeck starts. After a restart or reboot, open it again
  from `localhost`; the address will be new.
- Failed sign-ins from outside are limited separately from local ones (five a minute and twenty
  an hour for everyone outside together), so guessing from outside cannot lock you out locally.
  Each authenticator code works once.
- Lost your phone? `labdeck setup-code` on the server sets a new password and removes the
  authenticator app. Add one again before opening access.
- Review tools and Sunlight work from outside too. Each tool gets a quick tunnel of its own when
  it is listed or opened (it takes ten seconds or more to come up). That address is the key:
  anyone who has it reaches that one tool as you, without password or code, while the tunnel is
  up. It is random each time, only given to your signed-in device, served over https and never
  sent as a Referer. A tool's tunnel closes after thirty minutes without use, when the device signs
  out, or when outside access is closed. At most four are up at once.
- Cloudflare does not promise that quick tunnels stay up. With a domain on a Cloudflare account
  you can have a fixed address: run a named tunnel yourself (`cloudflared tunnel create`,
  `route dns`, and a `config.yml` whose `ingress` sends your host name to
  `http://127.0.0.1:8770`), then install with
  `scripts/install.sh --public-host labdeck.example.com`. labdeck then answers on that name and
  there is nothing to open.

Check first that your institution allows tunnels out of its network.

## Commands

| Command | What it does |
|---|---|
| `labdeck supervise` | run the server and restart it if it stops (what the install script starts) |
| `labdeck serve` | run the server in the foreground |
| `labdeck stop` | stop the supervisor and the server |
| `labdeck status` | say whether labdeck answers on its port, and the outside address while it is open |
| `labdeck setup-code` | print a one-time code for setting the password |
| `labdeck config` | print the settings in use and where each came from |

State (password hash, signed-in devices, saved commands) is in `~/.local/share/labdeck`. The log
is `~/.local/state/labdeck/labdeck.log`, rotated at 10 MB with one older file kept. Passwords,
cookies, terminal input and conversation text are never logged.

## Terminals and tmux

- On a wide screen or in a window, every tmux session is a tab above the terminal, and the plus
  at the end makes a new one. A tab comes back as you left it: its window, its pane, and whether
  the window was shown whole. The tab row also has the chat/terminal switch and the session menu.
- With a mouse, the tab row hides as a thin edge until the pointer touches it or the window's title
  bar. The pin button in the row keeps it shown. Each device remembers the pin, for all terminal
  windows.
- On a wide screen the keyboard types straight into the terminal, and the key row and input line
  under it are hidden. Settings → Key row under the terminal (터미널 아래 키 줄) brings them back.
- Typing goes through labdeck's own text field, so Hangul arrives as whole syllables.
- Fit mode resizes the tmux window to the browser, as attaching a smaller terminal would.
  Original size (원본 크기, the ↔ button) views it without resizing.
- A split window is shown as tmux lays it out (전체), every pane in place. Drag the line between
  two panes to resize them (tmux's own `resize-pane`). Picking one pane zooms it in tmux while it
  is open and unzooms it after. A zoom you made yourself is left alone.
- tmux prefix keys work as in an attached terminal: `prefix %` and `prefix "` split, `prefix c`
  makes a window, `prefix o` and the arrows move, and so on for whatever your `prefix` table binds.
  The tmux button in the key row is the prefix for keyboards without Ctrl.
  - `prefix q` numbers every pane; a digit or a tap picks one.
  - `prefix d`, `prefix w` and `prefix s` go to the session list.
  - Bindings that ask first (`prefix x`, `prefix &`) ask in a dialog.
  - Copy mode, the command prompt and tmux's menus need a real tmux client; labdeck says so and
    does nothing.
- labdeck never changes tmux options, and never ends a session unless you delete it in the app or
  with a tmux key of your own.

## Files

Anyone signed in can browse, view, download and upload files wherever the server's user can read
or write, the same reach as the terminal. There is no delete, rename or move.

- Uploads go to the folder on screen, up to 2 GiB each, and ask before replacing a file.
- Files attached to a Claude message are stored in `~/.local/share/labdeck/attachments` and their
  path is written into the message. Each may be up to 100 MiB; they are removed after 30 days.
- Typing `/` in a message suggests the commands and skills of the pane's project, of `~/.claude`
  and of installed plugins.
- When a session starts waiting for an answer, the app shows a notice and counts waiting sessions
  in the page title. It sends no notifications while closed.

File names and contents are never logged.

## Server and jobs

The Server (서버) screen shows CPU, memory, swap (if any), disks (`/` and your home, or the
folders named by `disks`), GPUs, totals per user, and your own jobs. A job is one process group of
yours: the commands running in tmux panes, and heavy groups outside them. Other users' command
lines are never read.

- Nothing is measured unless the screen is open. Then `/proc` and `nvidia-smi` are read every
  second. CPU and memory show a line for the last minute, and each user has bars for their share of
  CPU, memory and GPU memory. Set `LABDECK_NVIDIA_SMI=/path/to/nvidia-smi` if it is not on `PATH`,
  or to an empty value to leave GPUs out.
- AI usage (AI 사용량) shows how much of your Claude Code, Codex and Antigravity (Gemini) limits
  is used, per five hours and per week, and when each resets. A tool you do not use has no row.
  - Claude Code passes its limits to its status line command, so make labdeck that command once
    in `~/.claude/settings.json`:
    `"statusLine": {"type": "command", "command": "labdeck claude-status"}`. To keep a status line
    you already have, put its command after `--` (`labdeck claude-status -- your-command`); it gets
    the same input and its output is what you see.
  - Codex's limits are read from its newest conversation under `~/.codex`, with nothing to set up.
  - Antigravity's come from `agy /usage`, asked at most every five minutes while the screen is
    open. Set `LABDECK_AGY=/path/to/agy`, or to an empty value to never ask it.
  - Account names and conversation text are never read out.
- Shared cloud pods appear when the settings name a folder for them (`[pods] dir`, and `name` for
  the heading): CPU, memory, every GPU (use, memory, temperature, whose jobs are on it) and each
  user's share. labdeck measures nothing there; it reads the `pod*.json` files that a monitor of
  your own writes to that folder. A pod the monitor could not reach says so. Command lines in those
  files are not shown.
- EDA license seats come from the `lic.json` the same monitor writes: for each license server,
  every tool with seats taken and left, and who in the lab holds them, the lab's own first. A
  server that did not answer says so. Where the license servers are is not shown. Settings →
  License seats on the server screen (서버 화면의 라이선스 좌석) hides them on that device.
- Notify (알림) on a job tells you, while the app is open, when the job has ended.
- Jobs are not stopped from the app; use the pane's terminal.

## Review tools

The Pages (페이지) screen lists the paper and slide review servers you have running: HTML for
html-mcp-web and TeX for tex-mcp-web, then a group for each other tool you describe. Each row shows
the folder, port, state and open comments, and opens the tool inside labdeck. On a wide screen or
in a window, the other documents of the same tool are tabs above it (TeX with TeX, HTML with HTML).
As with terminals, the tab row hides as an edge under a mouse, and its pin keeps it shown;
documents and terminals each have their own pin.

**Which ports to forward.** Open the app as `http://labdeck.localhost:8770` (or
`http://localhost:8770`) and only labdeck's port needs forwarding. Each tool is then reached
through labdeck under a name of its own, `p<port>-<pass>.labdeck.localhost:8770`, which only a
signed-in device is given. Every `*.localhost` name is the device itself, so there is nothing to
set up, but sign in once more under `labdeck.localhost`: the browser treats it as another site.
In a browser that does not know `*.localhost` names, each tool opens at its own port, which you
must forward as well (`ssh -L 8770:localhost:8770 -L 8774:localhost:8774 you@server`). The screen
tells you which port is missing.

**Saved layouts.** What a tool's page keeps in localStorage (tex-mcp-web's split, its translation,
the sizes of its panels) labdeck keeps for that tool, whatever its port, and restores when you open
it again. A reload, a tool restarted on another port, another browser, or Safari clearing a frame's
storage all find it as you left it.

**Adding or changing a tool.** labdeck knows a tool from one TOML file: its process names, the
address that lists its items, the fields of the answer and the address to open. With
`whole = true` under `[list]`, a server is one row (its folder), opened at `/` with the open
comments of all its items together, for tools that show their items as tabs themselves. The three
built-in descriptions are in `server/tools/`. A file with the same `name` in
`~/.config/labdeck/tools/` replaces the built-in one, and any other file there adds a tool. Restart
labdeck after a change; no rebuild is needed.

## Papers

The Papers (논문) screen browses the folders under `~/papers` (`LABDECK_PAPERS` picks another),
four levels deep, newest first, and searches the whole library by name.

A paper opens in a reader where you can write on the pages with an Apple Pencil, a mouse, or a
finger when Finger (손가락) is on.

- Tools: pen, pencil, highlighter and eraser, each in four colours and three widths, with undo and
  redo. Pencil pressure shapes the line (the pen uses
  [perfect-freehand](https://github.com/steveruizok/perfect-freehand), MIT). The pencil leaves
  graphite grain, darker the harder you press, and shades a broad light band when tilted.
- An Apple Pencil writes even while the hand tool is chosen, with the tool it used last. On iPads
  that sense hover, a Pencil above the page shows where it would write.
- The palette starts folded into two buttons: Write (필기) unfolds it, and Eraser (지우개) swaps
  between the eraser and the previous tool in one press. (Safari does not tell web pages about the
  Pencil's double tap, so this button stands in for it.)
- Pinch with two fingers or a trackpad (Chrome, Edge and Safari) to zoom from 50% to 400% around
  the point between them; the − and + buttons step through 50, 75, 100, 150, 200, 300 and 400%. A
  second finger on a page while one is writing turns it into a pinch, and the stroke is dropped.

![A paper open in the reader. The handwriting palette is unfolded, a highlighter is drawn over a sentence of the abstract, and a pen circles the heading and leaves a check mark in the margin.](docs/images/paper.gif)

Notes on `name.pdf` are saved as `name.notes.json` beside it; the PDF is never changed. If two
devices write on the same paper, the later one loads the other's notes and puts its own unsaved
strokes on top. A notes file that cannot be read is renamed to `name.notes.json.bad`, never
written over.

A PDF opened from the Files (파일) screen is shown the same way, without handwriting.

### Sunlight

[Sunlight](https://suffier1.github.io/sunlight/#linux) adds translation, summaries and questions
about a paper, using the Claude Code, Codex or Gemini signed in on the server. You need not install
it: when the Papers screen opens and no Sunlight runs, labdeck sets it up and starts it.

- No Sunlight on the account: labdeck downloads the package the Sunlight site lists, checks its
  SHA-256 and runs its installer (`scripts/sunlight.sh`, built into labdeck). The program goes to
  `~/.local/opt/sunlight`, its command to `~/.local/bin/sunlight` and its library to
  `~/.local/share/sunlight`. This takes a minute or two the first time; if it fails, the screen
  says why and the next opening tries again.
- Sunlight installed but not running: labdeck runs `sunlight update` first. A running Sunlight is
  never updated or restarted by labdeck; Sunlight tells you itself when a new version is out.
- Either way, labdeck adds its own addresses to `frame_ancestors` in
  `~/.local/share/sunlight/config.ini`, so Sunlight opens inside labdeck's window. A Sunlight that
  was already running takes them when it starts again (`sunlight restart`), and its window says so.

```
frame_ancestors=http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770
```

Sunlight installed for every user (`/usr/local/bin/sunlight`) is started as it is. To install
Sunlight before the first opening, run `scripts/sunlight.sh` (or `scripts/install.sh --sunlight`).
`sunlight = false` in the settings file leaves Sunlight entirely to you. What labdeck cannot do for
you is sign in the AI tools Sunlight uses: do that once in a terminal on the server
(`claude auth login`, `codex login --device-auth`, or Gemini).

Sunlight only answers its own account and requests carrying the secret it writes at each start.
labdeck runs as the same account, reads that secret, and signs Sunlight in through its relay. At an
address not on that line (from outside, for example), Sunlight opens in a tab of its own instead:
its window has an Open Sunlight (Sunlight 열기) button that makes a one-time sign-in address. Then
forward its port as well (`sunlight status` shows it:
`ssh -L <port>:127.0.0.1:<port> ...`).

After that, Sunlight is part of the Papers screen:

- Opening the screen starts Sunlight if it is not running, and so does a Sunlight window kept from
  last time. It keeps running when labdeck restarts.
- Open in Sunlight (Sunlight로 열기) in the reader sends the PDF there. It asks the first time,
  because Sunlight then starts translating with your subscription. A paper that was sent is marked
  Sunlight in the list and opens there directly; Original (원본) beside it opens labdeck's reader.

How Sunlight is started and where its pages are is in `server/tools/sunlight.toml` (`[start]`,
`[session]` and `[launch]`); copy it to `~/.config/labdeck/tools/` to change it.

## Desktop and windows

A screen 600 px wide or more is laid out like a Mac: a menu bar on top, windows, and a Dock. To use
one screen at a time instead, choose Basic (기본) under Layout (화면 구성) in Settings: the menu is
then at the side on screens 900 px or wider and along the bottom on smaller ones.

**Look.** Settings has a theme for the app (follow the device, light, dark or warm) and one for the
terminal (same as the app, light, dark or warm). Design (디자인) switches between labdeck's own look
and Mac-like (Mac 그대로): the system fonts (SF, SF Mono), small corners, plain greys and a black
terminal with iTerm-like colours. Wallpaper (배경화면) picks a wallpaper or uses a picture you
upload. All of these are kept per device.

**Windows.**

- Every screen opens in a window that fills the space at first. A link to a session, file or paper
  brings its window to the front.
- Move a window by its title bar; resize it from any side or corner. With a finger, the edge above
  the title bar moves it too.
- The three lights at the top left close, minimise and fill. Double-clicking the title bar fills
  as well.
- Drop a window with the pointer at the left or right edge to take that half, at a corner for a
  quarter, at the top for the whole space (or the upper half when another window has the lower).
  The area it will take is shown first.
- Windows side by side share the line between them; drag it to resize both.
- Each window keeps its own place, so a terminal, a file and a paper can stay open side by side.

**Dock.**

- The Dock holds the applications, at the bottom, left or right edge (Dock position, Dock 위치, in
  Settings). Automatic (자동) puts it at the bottom, or at the left on a touch screen wider than it
  is tall.
- It hides past the edge of the screen and slides out over the windows. With a mouse, move the
  pointer to that edge. Tap or click labdeck at the left of the menu bar to keep it out over the
  windows, and again to let it hide by itself; each device remembers which.
- Pressing an icon opens a new window of that application; a dot under it means one is open.
  Hover or right-click an icon to list its windows. With a finger, the first tap lists the windows
  and the next opens a new one.

**Menu bar.** From left to right: the Window (창) menu, the desktops, how busy the server is, AI
subscription use, all windows at once, search, full screen and the clock.

- The Window menu closes, minimises or fills the front window, opens another window of its
  application and lists every window.
- Keyboard shortcuts use Control + Alt: N new window, W close, M minimise, F fill, ← and → halves,
  ↑ all windows, K search, and a number for that desktop. Command + number is left to the
  browser's own tabs.
- Desktops: each has a button in the menu bar (double-click to name it), and a plus adds one. The
  Window menu adds, names and removes desktops and moves the front window to another.
- All windows at once shows the current desktop's windows under a strip of every desktop, like
  Mission Control. Click a window to bring it forward, or drop it on a desktop (or its plus) to
  move it.
- The full-screen button gives labdeck the browser's whole screen. Escape stays with the terminal
  where the browser allows.
- Search finds applications, open windows, sessions, papers and what the review tools have open.
  Reviewed documents carry HTML or TeX after their name, since the same paper can be under both.
- The server and AI items show the busiest numbers; their menus show the rest and open the Server
  screen.

The windows, their places and what each shows are kept on the server for your account, so another
device continues where this one stopped.

## Development

```
scripts/build.sh                            # web app, then the release binary
cargo test -p labdeck                       # server tests; they use a private tmux socket
cd web && npx vitest run                    # unit tests
cd web && npx playwright install chromium   # once
cargo build -p labdeck && (cd web && npm run build && npx playwright test)
```

The browser tests start the debug binary on a spare port, with their own tmux server and made-up
Claude Code files. They do not read `~/.claude` or touch your tmux sessions. On Ubuntu 20.04,
Playwright is pinned to 1.58, the last version with a Chromium build for it.

Measurements, and how to repeat them, are in `docs/perf/`.

The pictures in this README are recorded from a server with made-up sessions, jobs and papers:

```
cargo build -p labdeck && cd web && npm run build
npx playwright test -c tour.config.ts && python3 tour/gif.py     # needs Pillow
```

## Contributors

| GitHub | Name | Work |
|---|---|---|
| [@OR0T](https://github.com/OR0T) | Junghyun Yoon | labdeck: the server, the web app and the Mac app |
| [@gyum-lab](https://github.com/gyum-lab) | Gyumin Kim | [tmux-mobile](https://github.com/q-mini/tmux-mobile): tmux from a phone, the idea labdeck started from |
| [@MiiKiyoshi](https://github.com/MiiKiyoshi) | MiiKiyoshi | [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web): the paper and slide review servers behind the Pages screen |
| [@suffier1](https://github.com/suffier1) | Won | [Sunlight](https://github.com/suffier1/sunlight): the paper reader behind translation, summaries and questions on the Papers screen |

## Credits

labdeck brings other people's tools onto one screen.

- [tmux-mobile](https://github.com/q-mini/tmux-mobile) by Gyumin Kim: tmux from a phone, the idea
  labdeck started from. None of its code is in this repository.
- [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and
  [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web) by MiiKiyoshi (MIT): the paper and
  slide review servers labdeck lists and opens. They run as their own programs; labdeck talks to
  them over HTTP.
- [Sunlight](https://github.com/suffier1/sunlight) by Won: the paper reader labdeck sends PDFs to.
  It is its author's program and not part of this repository or of labdeck's releases; labdeck
  installs the release its author publishes, from its author's site.

Report problems with one of these tools to its own project.

## License

[AGPL-3.0-only](LICENSE) from the version after v1.4.0. A commercial licence, for use without the AGPL's terms, is available from the author; see [NOTICE](NOTICE). v1.4.0 and earlier stay under the MIT License, and parts contributed under MIT keep their notice in NOTICE.
