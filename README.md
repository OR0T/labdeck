# labdeck

[![tests](https://github.com/OR0T/labdeck/actions/workflows/tests.yml/badge.svg)](https://github.com/OR0T/labdeck/actions/workflows/tests.yml)
[![license](https://img.shields.io/github/license/OR0T/labdeck)](LICENSE)
[![release](https://img.shields.io/github/v/release/OR0T/labdeck)](https://github.com/OR0T/labdeck/releases/latest)
[![rust](https://img.shields.io/badge/rust-stable-orange?logo=rust)](server/Cargo.toml)
[![node](https://img.shields.io/badge/node-22-339933?logo=nodedotjs&logoColor=white)](web/package.json)
[![tmux](https://img.shields.io/badge/tmux-3.2%2B-1BB91F?logo=tmux&logoColor=white)](#requirements)
[![platform](https://img.shields.io/badge/platform-linux-lightgrey?logo=linux&logoColor=white)](#requirements)

A web app for working on a research server from a phone, a tablet or a desktop browser:
tmux sessions, a live terminal, and Claude Code conversations read as a chat.

The server is one Rust binary with the web app inside it. It listens on `127.0.0.1` only, so it
is reached through an SSH port forward.

![The desktop of labdeck in a browser. A command typed into a tmux session prints the epochs of a training run. The server screen opens in a second window, with meters for CPU, memory, disks, the AI subscription and two GPUs, and the two windows are then put side by side.](docs/images/desktop.gif)

## Quick start

1. On the server, build and start it (Rust and Node.js 22 are needed for the build):

   ```
   git clone https://github.com/OR0T/labdeck.git
   cd labdeck
   scripts/install.sh --cron
   ```

2. On the device you hold, forward the port and open the page:

   ```
   ssh -L 8770:localhost:8770 you@server
   ```

   then `http://localhost:8770` in a browser.

3. On the server, run `labdeck setup-code`, enter the code on the page and choose a password.

Nothing has to be set for your account: labdeck works from the home folder of whoever starts it
and finds tmux, Claude Code and the GPUs by itself. The sections below say what can be changed.

## What it looks like

The screens are named in Korean:

| Screen | | What you do there |
|---|---|---|
| 세션 (터미널 on a wide screen) | sessions | open a tmux session as a terminal, or read and answer the Claude Code that runs in it |
| 파일 | files | browse, view, download and upload |
| 서버 | server | watch CPU, memory, disks, GPUs, your jobs and your AI subscriptions |
| 페이지 | review | open the tex-mcp-web and html-mcp-web servers you have running |
| 논문 | papers | read the PDFs of `~/papers` and write on them |
| 설정 | settings | theme, layout, password, the authenticator app, the door outside |

On a phone each screen fills the display and the menu is along the bottom:

![Four screens of labdeck on a phone: the list of tmux sessions, a conversation with Claude Code about a training run that stopped, the terminal of the same session with a row of keys under it, and the server screen with its meters.](docs/images/phone.png)

A pane where Claude Code runs is read as a conversation, and what you write goes to it. Tool
calls are folded to one line each, and a new turn appears as it is written. "터미널" at the top
shows the same pane as a terminal.

<img src="docs/images/chat.gif" width="300" alt="A conversation with Claude Code on a phone. A new question appears, then the command Claude runs to answer it, then the answer.">

On a screen 600 px wide or more, a phone that unfolds and a tablet held upright among them, every
screen is a window, as in the first picture; see [Themes](#themes) for the windows and their keys.

## Requirements

- Linux, tmux 3.2 or newer
- To build: Rust (stable) and Node.js 22 (built and tested with 22.20)

## Build and install

```
scripts/install.sh            # build, copy to ~/.local/bin/labdeck, start
scripts/install.sh --cron     # the same, and start after every reboot
```

`--sunlight` also installs [Sunlight](#sunlight). `--port N` picks another port (default: the settings file's, else 8770), `--prefix DIR` another install location, and
`--no-start` only builds and copies. Without `--cron` the script prints the crontab line and
changes nothing.

If your tmux is not the first one on `PATH`, set `LABDECK_TMUX=/path/to/tmux`.

### Updates

Once installed, labdeck follows this repository by itself. Its supervisor asks GitHub for the
latest release a minute after it starts and every 6 hours after that. When the release is newer,
it downloads the program built for it (one static x86-64 Linux build, so it runs on any
distribution), checks its SHA-256 and that it runs here, puts it in place of
`~/.local/bin/labdeck` and starts again. Terminals live in tmux, so they stay; open pages
reconnect. What it did is in the log (`~/.local/state/labdeck/labdeck.log`, lines starting with
`supervise:`).

Nothing needs setting up. `update = false` in the settings file keeps the installed program. A
program built in a checkout (under `target/`) and a server started with `labdeck serve` are never
replaced. An installation older than 1.1.0 has no updater yet: pull and run
`scripts/install.sh` once.

## Settings

What differs from one account or machine to the next is in one file,
`~/.config/labdeck/config.toml`. The installer puts [`config.example.toml`](config.example.toml)
there the first time, with every line a comment; a file that exists is never touched.

```toml
port = 8770
home = "~"                    # where the file browser starts
papers = "~/papers"           # the paper library
disks = ["/", "~"]            # folders whose disks the server screen reports
```

The example file lists the rest (tmux, the name outside, the programs asked for GPU and AI
numbers, shared cloud pods). `labdeck config` prints what the server runs with and where it
read it from; restart labdeck after a change. A command-line option comes before an
environment variable (`LABDECK_TMUX`, `LABDECK_PAPERS`, `LABDECK_NVIDIA_SMI`, `LABDECK_AGY`,
`LABDECK_CLOUDFLARED`, `LABDECK_PUBLIC_HOST`), which comes before the file. A file with a
misspelt key stops the server with the line named, so it never runs with other settings
than were written. `LABDECK_CONFIG=/path/to/file` reads another file.

Nothing in labdeck names a user, a home folder or a host: the state is in
`~/.local/share/labdeck`, tool descriptions of your own in `~/.config/labdeck/tools`.

## First sign-in

1. Forward the port from the device you are on, keeping the same number on both sides:
   `ssh -L 8770:localhost:8770 you@server`. In Termius: Port Forwarding, local, 8770 to
   `localhost:8770`.
2. Open `http://localhost:8770`.
3. On the server, run `labdeck setup-code`. Enter the code on the page and choose a password of
   ten characters or more. The code works once, for ten minutes.

A forgotten password is reset the same way: "비밀번호를 잊었습니다" on the sign-in page, then a
new setup code.

The address has to be `localhost:<port>`, `127.0.0.1:<port>` or `labdeck.localhost:<port>`;
requests under any other host name are refused, except the one outside name you set (below).

## From outside, without a VPN

labdeck keeps listening on `127.0.0.1` only. To reach it from anywhere, it starts a Cloudflare
quick tunnel on request: `cloudflared` asks Cloudflare for an address of its own under
`trycloudflare.com` and carries requests for it to labdeck's port, over https. No Cloudflare
account and no domain are needed. The address is new every time the door is opened.

1. Put [`cloudflared`](https://github.com/cloudflare/cloudflared/releases) in `~/.local/bin`
   (or set `LABDECK_CLOUDFLARED=/path/to/cloudflared`) and restart labdeck.
2. Open labdeck the usual way (`localhost`), "설정", "인증 앱 등록": scan the code with an
   authenticator app and enter the six digits. Outside, sign-in asks for the password and the
   app's code, and the door does not open before an app is added.
3. "밖에서 열기" in the settings. A few seconds later the address is shown there; `labdeck status`
   on the server prints it too. "닫기" closes the door at once.

What to know:

- The door is closed whenever labdeck starts. After a restart or a reboot it has to be opened
  again from `localhost`, and the address is another one.
- Wrong sign-ins from outside are counted apart from those on the machine: five a minute and
  twenty an hour for everyone outside together, so guessing there cannot lock you out on
  `localhost`. A code works once.
- A phone that is lost: `labdeck setup-code` on the server sets a new password and takes the
  app off; add one again before opening the door.
- The review tools and Sunlight open outside as well. The first tunnel carries only the app's
  own name, so a tool opened from outside gets a quick tunnel of its own, started when it is
  opened (a few seconds) and handed to labdeck's port under the tool's relay name. Its pages
  stay another origin than the app, as on `localhost`. Know what this means: that address is
  the pass. Whoever has it reaches that one tool as you, without the password and the code,
  for as long as the tunnel is up. It is a new random name every time, is told only to your
  signed-in device, goes over https and is not sent on as a Referer. The tunnel ends after
  thirty minutes without use, when the device is signed out and when the door is closed; at
  most four are up at once.
  A tunnel takes ten seconds or more to come up, so it is asked for as soon as the tool is
  listed (the "페이지" screen, or search on a wide screen) and is there when the tool is opened.
- Cloudflare gives quick tunnels no promise of staying up. With a domain on a Cloudflare account
  the address can be one that does not change: run a named tunnel yourself
  (`cloudflared tunnel create`, `route dns`, a `config.yml` whose `ingress` sends your host name
  to `http://127.0.0.1:8770`) and install with `scripts/install.sh --public-host labdeck.example.com`.
  labdeck then answers under that name and has no door to open.

Check first that your institution allows a tunnel out of its network.

## Commands

| | |
|---|---|
| `labdeck supervise` | run the server and restart it if it stops; this is what the install script starts |
| `labdeck serve` | run the server in the foreground |
| `labdeck stop` | stop the supervisor and the server |
| `labdeck status` | say whether this installation answers on the port, and the address outside while that door is open |
| `labdeck setup-code` | print a one-time code for setting the password |

State (password hash, signed-in devices, saved commands) is in `~/.local/share/labdeck`. The log
is `~/.local/state/labdeck/labdeck.log`, rotated at 10 MB with one older file kept. Passwords,
cookies, terminal input and conversation text are not logged.

## Files

Anyone signed in can browse, view, download and upload files anywhere the server's user can
read or write, the same reach as the terminal. The app has no delete, rename or move.

- An upload goes to the folder on screen, up to 2 GiB, and asks before replacing a file.
- A file attached to a Claude message is stored under `~/.local/share/labdeck/attachments` and
  its path is written into the message. Attachments are limited to 100 MiB each and removed
  after 30 days.
- Typing `/` in a message suggests the commands and skills of the pane's project, of
  `~/.claude`, and of installed plugins.
- When a session starts waiting for an answer, the app shows a notice and counts waiting
  sessions in the page title. It sends no notifications while it is closed.

File names and contents are not logged.

## Server status and jobs

The "서버" screen shows CPU, memory, swap (where the machine has any), disk (`/` and your home, or the folders `disks` names in the settings) and GPU use, totals per user, and your own jobs. A
job is one process group of yours: the commands running in tmux panes, and heavy groups outside
them. Other users' command lines are never read.

- Nothing is measured unless the screen is open; then `/proc` and `nvidia-smi` are read every
  second. CPU and memory have a line for the last minute, and each user has bars for their part
  of the machine's CPU, memory and GPU memory. Set `LABDECK_NVIDIA_SMI=/path/to/nvidia-smi` if it is not on `PATH`, or to an
  empty value to leave GPUs out.
- "AI 사용량" shows how much of your Claude Code, Codex and Antigravity (Gemini) limits is used,
  per five hours and per week, with the time until each resets. The numbers are read where the
  tools themselves tell them. Claude Code hands its limits to its status line command, so
  make labdeck that command once, in `~/.claude/settings.json`:
  `"statusLine": {"type": "command", "command": "labdeck claude-status"}`. To keep a status
  line you already have, put its command after `--` (`labdeck claude-status -- your-command`):
  it gets the same input and its line is the one shown. Codex's limits are read from its
  newest conversation under `~/.codex`, with nothing to set up. Antigravity's come from
  `agy /usage`, asked at most every five minutes while the screen is open. A tool you do not use has no
  row. Set `LABDECK_AGY=/path/to/agy`, or to an empty value to never ask it. Account names and
  what was said in a conversation are not read out.
- Shared cloud pods are shown when the settings name a folder for them (`[pods] dir`, and
  `name` for the heading): CPU, memory, every GPU (use, memory, temperature and whose jobs are
  on it) and each user's part. labdeck measures nothing there itself; it reads the `pod*.json`
  files a monitor of your own leaves in that folder, and a pod the monitor could not reach says
  so. Command lines in those files are not passed on. Without the setting there is no such part.
- EDA license seats are shown from the `lic.json` the same monitor leaves in that folder: for
  each license server, every tool with the seats taken of all, the seats left, and who of the
  lab holds them, the lab's own first. A server that did not answer says so. Where the license
  servers are is not passed on. "서버 화면의 라이선스 좌석" in "설정" hides them on that device.
- "알림" on a job tells you, while the app is open, when that job has ended.
- Jobs are not stopped from the app; use the pane's terminal.

## Paper and slide review

The "페이지" screen lists the review servers you have running in two groups, "HTML" for
html-mcp-web and "TeX" for tex-mcp-web, then one group for each other `kind` a tool description
names, under that tool's title, with each one's folder, port, state and open comments, and opens
one inside the app. Sunlight is opened from the "논문" screen and is never part of
this list, its tabs or its windows.

Open the app as `http://labdeck.localhost:8770` (or `http://localhost:8770`) and only labdeck's port has to be forwarded: each
tool is then reached through labdeck under a name of its own,
`p<port>-<pass>.labdeck.localhost:8770`, which only a signed-in device is given. Every `*.localhost` name is the device itself, so nothing has to be
set up for these names. Sign in once more under this address; it is another site to the browser
than `localhost:8770`.

Opened as plain `localhost:8770`, or in a browser that does not know `*.localhost` names, each
tool is opened at its own port, which has to be forwarded as well, for example
`ssh -L 8770:localhost:8770 -L 8774:localhost:8774 you@server`. When a port is not forwarded,
the screen says which one.

What a tool's page keeps in the browser's localStorage, such as tex-mcp-web's split, its
translation and the sizes of its panels, labdeck keeps for that tool, whatever its port, and puts
back when the page is opened through labdeck again. A reload, a tool started again on another
port, another browser, or Safari keeping little of a frame's storage then still finds it as it
was left.

What labdeck knows about a tool is one TOML file: its process names, the address that lists its
items, the fields of the answer and the address to open. With `whole = true` under `[list]` the
server is one row, its folder, opened at `/` with the open comments of all its items together, for
a tool whose own page has its items as tabs. The three built-in descriptions are in
`server/tools/`. A file of the same `name` in `~/.config/labdeck/tools/` replaces the built-in
one, and any other file there adds a tool; restart labdeck after changing one. So when a tool
renames its command or a field, copy its description there and edit it. No rebuild is needed.

## Papers

The "논문" screen walks the folders under `~/papers` (`LABDECK_PAPERS` picks another folder), four
folders deep, newest first in each, and searches the whole library by name. A paper opens in a reader where an Apple Pencil, a mouse or, when
"손가락" is on, a finger writes on the pages with a pen, a pencil, a highlighter and an eraser,
each in four colours and three widths, with undo and redo. A Pencil writes even while the hand is
chosen, with the tool it wrote with last, and its pressure shapes the line (the pen is drawn with
[perfect-freehand](https://github.com/steveruizok/perfect-freehand), MIT). The pencil leaves
grains of graphite, darker the harder it presses; laid on its side it shades a broad, light band
the way it leans. A Pencil that hovers above the page (on iPads that sense it) shows where it
would write.

![A paper open in the reader. The handwriting palette is unfolded, a highlighter is drawn over a sentence of the abstract, and a pen circles the heading and leaves a check mark in the margin.](docs/images/paper.gif)

The palette starts folded into two buttons, "필기" to unfold it and "지우개", which swaps between
the eraser and the tool held before it in one press. A Pencil's double tap does that in a notes
app, but Safari does not tell a web page about it.

Two fingers, and a trackpad's pinch (Chrome's, Edge's and Safari's), zoom the paper from 50% to
400% around the point between them; the browser does not zoom the whole app. While they move the
pages are only scaled on screen, and they are drawn anew at the new size when they let go. The −
and + buttons step through 50, 75, 100, 150, 200, 300 and 400%. A second finger on a page that a
finger is writing on makes it a pinch, and the stroke is dropped.

A PDF opened from the "파일" screen is drawn the same way, every page, without handwriting.

The notes of `name.pdf` are saved as `name.notes.json` beside it; the PDF is never changed. If
two devices write on the same paper, the later one loads the other's notes and puts its own
unsaved strokes on top of them. A notes file that cannot be read is renamed to `name.notes.json.bad`
before new notes are saved, never written over.

### Sunlight

Translation, summaries and questions about a paper come from
[Sunlight](https://suffier1.github.io/sunlight/#linux), which uses the Claude Code, Codex or
Gemini signed in on the server. Install its Linux release once:

```
scripts/sunlight.sh
```

`scripts/install.sh --sunlight` does the same while it installs labdeck. The script downloads the
package the Sunlight site lists, checks its SHA-256 and runs its installer: the program goes to
`~/.local/opt/sunlight`, its command to `~/.local/bin/sunlight` and the library to
`~/.local/share/sunlight`. Run with Sunlight already there, it runs `sunlight update`. Sunlight
also says by itself when there is a new version.

Sunlight answers only its own account, and only requests that carry the secret it writes at every
start. labdeck runs as the same account and reads that secret to send papers. Sunlight's pages
go into another page only where its `config.ini` names that page, so list labdeck's addresses in
`~/.local/share/sunlight/config.ini` (Sunlight 1.8.10 or later) and run `sunlight restart`:

```
frame_ancestors=http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770
```

Sunlight then opens in its window in labdeck, through the relay, which signs it in with the
secret. Opened at an address not on that line, as from outside, it opens in a tab of its own: its
window has a "Sunlight 열기" button that makes an address for one sign-in and opens the paper
there. The port is the one `sunlight status` shows; forward it too (`ssh -L <port>:127.0.0.1:<port> ...`).

From then on it is part of the "논문" screen:

- Opening the screen starts Sunlight when none is running, and so does a window of Sunlight
  that the desktop kept from last time. It keeps running when labdeck restarts.
- "Sunlight로 열기" in the reader sends the PDF and opens it there. It asks the first time,
  because Sunlight then starts translating with your subscription. A paper that was sent is
  marked "Sunlight" in the list and opens there directly; "원본" beside it is labdeck's own reader.

How Sunlight is started and where its pages are is in its description (`server/tools/sunlight.toml`,
`[start]`, `[session]` and `[launch]`); copy it to `~/.config/labdeck/tools/` to change either.

## Themes

"설정" has a theme for the app (the device's setting, light, dark or warm) and one for the
terminal (the same as the app, light, dark or warm). "디자인" chooses between labdeck's own look
and "Mac 그대로": the system's own fonts (SF, SF Mono), small corners, plain greys and a black
terminal with colours like iTerm's, so the app looks like the Mac tools beside it. All three are
kept per device.

A screen 600 px wide or more is a desktop, laid out as a Mac's: a menu bar along the top,
windows, and a Dock. "화면 구성" in "설정" goes back to one screen at a time ("기본"): with the menu
at the side on a wide screen, 900 px or more, and along the bottom under that. The bare
address shows the wallpaper alone, which "배경화면" in "설정" chooses or takes from a picture put
up. Every screen of the app opens in a window that fills the space at first. A window is moved by
its title bar and resized by either side or any corner, each drawn on the window; a finger, as wide
as the title bar and the edge over it together, moves it by that edge too. Its three lights
at the left close it, put it away and fill the space; a double click on its title bar fills the
space too. A window moved by its title bar stays under the pointer, past the edges too, and keeps
a piece of its title bar in the space to take it by again. Let go with the pointer at the left or
right edge it takes that half, at a corner a quarter and at the top all of it, or the upper half
when a window has the lower one; the part it would take is shown while the pointer is there.
Windows side by side share the line between them, and dragging the line resizes both, each
keeping the least a window can be used at, or a third of the space where that is less. Each window
is at a place of its own, so a terminal, a file and a paper stay open side by side. A link to a session, a file or a paper
opens its window in front.

- The Dock has the applications, each named under its mark, at the bottom, the left or the right
  edge, as "Dock 위치" in "설정" says, or where the screen has room for it while that is left at
  "자동". A press on an icon opens another window of that application,
  and a dot under it says a window of it is open. The pointer on an icon, or a right click, lists
  its windows, to bring one forward or close it. A finger cannot rest on an icon, so its first
  press lists the windows and the next opens another.
- The Dock has no row or column of its own: the windows have the whole screen below the menu bar,
  and the Dock waits past its edge and slides out over them. With a mouse it comes out when the
  pointer reaches that edge or goes out of the page across it, and goes back when the pointer
  comes over the windows again. A finger calls it out with the name "labdeck" at the left of the
  menu bar, and it goes back once a window is opened from it, at a press anywhere else, or at the
  name again.
- "자동" has the Dock at the bottom, and on a touch screen wider than it is tall at the left.
- The menu bar is a line of its own along the top: the "창" menu, the desktops, how busy the
  server is, the AI subscriptions, all windows at once, search, the whole screen and the clock.
- The "창" menu closes, puts away and fills the window in front, opens a second window of its
  application and lists every window. Its keys are held with Control and Alt: N new window, W close,
  M minimise, F fill, ← and → the halves, ↑ all windows at once, K search, and a number shows
  that desktop.
- Windows live on desktops. The menu bar has a button for each, which a double click names, and a
  plus for another; the "창" menu adds, names and removes them and moves the window in front to
  another.
- All windows at once shows the windows of the desktop shown, under a strip of every desktop, as
  Mission Control does. A press brings a window forward; a window dropped on a desktop of the strip
  goes there, and on its plus to a new one.
- The whole-screen button in the menu bar gives labdeck the browser's whole screen and gives it back.
  Escape stays the terminal's where the browser lets the page keep it.
- A session on a wide screen, or in a window, has every tmux session as a tab over the terminal; the plus at the
  end of the tabs makes a new session. Command with a number is left to the browser's own tabs.
  A tab is found as it was left: its window, its pane, and whether the window
  was shown whole. The tab line also has the chat/terminal switch and the session menu. With a
  mouse it is a thin edge until the pointer is on it or on the window's title bar.
- On a wide screen the keyboard types into the terminal itself, and the keys and the line to
  write in under it are left out, for one pane and for a window shown whole. "터미널 아래 키 줄"
  in "설정" brings them back.
- Search finds applications, open windows, sessions, papers and what the review tools have open.
  What is reviewed carries HTML or TeX after its name, in search, in its window's title and over
  its page, as the same paper can be under both tools.
- A document under review has the other documents of its tool as tabs over it on a wide screen
  or in a window:
  TeX with TeX, HTML with HTML. Command with a number stays with the browser.
- The menu bar shows how busy the server is (CPU, memory, GPU); its menu has the disks too and
  opens the server screen.
- The menu bar shows the fullest AI subscription window; its menu has every tool's numbers.
- The windows, their places and what each shows are kept on the server per account, so another
  device continues where this one stopped.

## What labdeck does to tmux

- A terminal opened in "fit" mode resizes that tmux window to the browser's size, like attaching
  a smaller terminal would. "원본 크기" (the ↔ button) views without resizing.
- A split window is shown as tmux lays it out ("전체"), every pane at its place; this is what a
  wide screen starts with. The line between two panes is dragged to give one more room, which
  is tmux's own `resize-pane`. Picking one pane zooms it in tmux while it is open and unzooms it
  afterwards. A zoom you made yourself in tmux is left alone.
- Typing on the terminal, or in the line below it, goes through a text field of labdeck's own,
  so Hangul arrives as whole syllables.
- tmux's prefix keys work on the terminal as in an attached one: `prefix %` and `prefix "` split,
  `prefix c` makes a window, `prefix o` and the arrows move, and so on for whatever your own
  `prefix` table binds, read from tmux when the key is pressed. The "tmux" button in the key row
  is the prefix for a keyboard without Ctrl. A command runs on the pane the keys go to, and the
  screen then follows tmux's own active window and pane.
  - `prefix q` puts a number on every pane; a digit or a tap picks one.
  - `prefix d`, `prefix w` and `prefix s` go to the session list.
  - A binding that asks first (`prefix x`, `prefix &`) asks in a dialog.
  - Copy mode, the command prompt and tmux's menus need a terminal of tmux's own; labdeck says
    so and does nothing.
- It never changes tmux options and never ends a session unless you delete it in the app or
  with a tmux key of your own.

## Development

```
scripts/build.sh                       # web app, then the release binary
cargo test -p labdeck                  # server tests; they use a private tmux socket
cd web && npx vitest run               # unit tests
cd web && npx playwright install chromium   # once
cargo build -p labdeck && (cd web && npm run build && npx playwright test)
```

The browser tests start the debug binary on a spare port with their own tmux server and made-up
Claude Code files. They do not read `~/.claude` or touch your tmux sessions. On Ubuntu 20.04
Playwright is pinned to 1.58, the last version with a Chromium build for it.

Measurements and how to repeat them are in `docs/perf/`.

The pictures of this file are taken from a server with made-up sessions, jobs and papers:

```
cargo build -p labdeck && cd web && npm run build
npx playwright test -c tour.config.ts && python3 tour/gif.py     # needs Pillow
```

## Contributors

| | | |
|---|---|---|
| [@OR0T](https://github.com/OR0T) | Junghyun Yoon | labdeck: the server and the web app |
| [@gyum-lab](https://github.com/gyum-lab) | Gyumin Kim | [tmux-mobile](https://github.com/q-mini/tmux-mobile): tmux from a phone, the idea labdeck started from |
| [@MiiKiyoshi](https://github.com/MiiKiyoshi) | MiiKiyoshi | [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web): the paper and slide review servers behind the "페이지" screen |
| [@suffier1](https://github.com/suffier1) | Won | [Sunlight](https://github.com/suffier1/sunlight): the paper reader behind translation, summaries and questions on the "논문" screen |

## Credits

labdeck puts other people's tools on one screen and owes its shape to them.

- [tmux-mobile](https://github.com/q-mini/tmux-mobile) by Gyumin Kim: tmux from a phone, the
  idea labdeck started from. No code of it is in this repository.
- [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and
  [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web) by MiiKiyoshi (MIT): the paper and
  slide review servers labdeck lists and opens. They run as their own programs; labdeck talks
  to them over HTTP.
- [Sunlight](https://github.com/suffier1/sunlight) by Won: the paper reader labdeck sends PDFs
  to. It is its author's program and is not part of this repository; `scripts/sunlight.sh`
  installs the release its author publishes.

Problems with one of these tools belong with its own project.

## License

[MIT](LICENSE)
