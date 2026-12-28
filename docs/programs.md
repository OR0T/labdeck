# Programs (X11 through xpra)

The Programs (프로그램) app runs server-side X11 GUI programs such as KLayout, Virtuoso, Calibre, and waveform viewers inside labdeck without XQuartz or `ssh -X`.

## The screen

The first screen lists the workspaces with their open windows, memory, agent and folder. 새 작업 공간 (new workspace) opens one at once. Below are your favourites, each with a button that opens a new workspace with its line at the prompt.

A workspace shows a terminal and, beside it, the windows of the programs you start there.

- **Wide** (its own window 900 px or more): the terminal and the agent are at the left, as two tabs or one above the other, and the programs at the right. Drag the line between them; the sizes change when you let go. Either side can be folded away. This device remembers the width, the stacking and how you left the last workspace.
- **Narrow**: three tabs, 터미널, 툴 창 and 에이전트. A dot on a tab says that something changed there while you were elsewhere. A new window never changes the tab you are on.
- **Keyboard**: it goes to the terminal, the agent or the programs, whichever you clicked last. A new window does not take it. While the programs' screen is away, what you type for them goes nowhere, not into the terminal.
- **Connection**: the programs' screen connects when you first look at it, and connects again by itself after sleep, a lost network or a restart of labdeck.
- **Two devices**: xpra shows a display in one place at a time. The device that opens it last has it, and the other one says so, with a button to take it back.
- **Favourites** (★): each puts its line at the terminal's prompt without Enter. When a program is running there, it says so and leaves the terminal alone. You add and remove them here or on the first screen.
- **Closing** asks first and names the programs with open windows. When the terminal was closed elsewhere, the workspace stays and offers a new terminal.

## How it works

The app holds workspaces. A workspace is one terminal, one display on which the programs started in that terminal open their windows, and an agent beside you when you start one.

- **Terminal**: a tmux session of its own, with a window `terminal`. You start programs by typing, as in any terminal. It is in the terminal app's list too.
- **Display**: a private seamless `xpra` session on an `Xvfb` of its own. The terminal has its number in `DISPLAY`, its key file in `XAUTHORITY` and the workspace's folder in `LABDECK_WORKSPACE`. Anyone attaching to the session, `ssh -X` included, does not change them.
- **Both outlive labdeck**: programs keep running when you close the tab, put the Mac or iPad to sleep, or restart or update labdeck. A workspace ends when you close it: its agent, terminal, display and every program on it.
- **When xpra ends**, the X server and its programs stay, and starting the display again shows them again. When the X server ends, its programs are gone. In both cases the display comes back at the same number, so the terminal goes on working. If another program took the number meanwhile, labdeck says so, and a new terminal gets a new number.
- **When the display does not come up**, the terminal still opens, with an empty `DISPLAY`, and the page says why.
- Everything on a display is shown in one viewer. Keeping the windows in one coordinate space puts dialogs, tooltips and menus at the right place.

Each workspace has a folder, `~/.local/share/labdeck/xpra/w/<id>/`, with `workspace.json`, the display's `session.json`, socket, key file and log. An idle workspace takes about 170 MB.

labdeck changes one thing in xpra 6 as it starts it, with `python/sitecustomize.py` in that folder; the installed xpra is not touched. xpra answers a program that asks for a size before its window is shown twice, and the late second answer now and then left an `xterm` one letter wide. A display that was already running keeps the old behaviour until it is started again.

Before workspaces there was one session shared by all programs. If it still runs after the update, the page lists it as 예전 프로그램 화면 (the earlier shared display) until you close it.

## Agents

Open **프로그램 → 새 작업 공간** and start your program in its terminal. You can use it without an AI. When you want help, choose **AI 연결** or the **에이전트** tab, check the folder and select an installed CLI.

To switch, save any work in the AI terminal and choose **변경** beside the AI's name. Labdeck checks that the new process is running before closing the previous AI terminal. Complete sign-in and trust prompts in **터미널**. The main terminal, display and programs started there stay open. The new agent does not inherit the previous conversation.

If an ended AI's terminal still has input or its prompt has changed, Labdeck leaves the text alone. Save your input and return to an empty prompt or close that shell. If another program takes the display number, **새 터미널** opens a shell on a new display. The previous terminal stays in the tmux session.

You can start `claude`, `agy` or `codex` in a workspace when it is on the `PATH` of your login shell. It runs in a second window, `agent`, of the same tmux session, started by your own shell with your own settings and account.

- It is told in a short text (`server/src/desk_tool/guide.md`) what the workspace is and how to behave in it.
- `claude` gets the workspace's tools as an MCP server from `mcp.json` in the workspace's folder. Only the tools that look (`windows`, `look`, `shell`, `wait`) are allowed without asking.
- `agy` uses the same tools on the command line, `labdeck tool …`.
- `codex` gets the MCP server through per-launch `-c mcp_servers.labdeck…` options. Its tool guide travels in the MCP initialization reply. Connecting sends no opening prompt and leaves the account's configuration and approval policy alone.
- While there is an agent, or its tools were used in the last five minutes from anywhere, a line over the programs says what it does with them, with the 멈춤 button. On a phone the line is over all three tabs.
- **Stopping it**: 멈춤 (pause) refuses every further action of the agent's tools at once and sends Escape to the agent. It holds until you press 계속 (go on), also over a restart of labdeck. When the server does not answer, the line says that the agent may still be moving.
- Claude Code and [Codex](terminals.md#codex) have conversation and terminal views. Antigravity uses the terminal. When an agent ends, its last output stays, and you can start one again there.
- **Your hands come first**: the viewer tells labdeck when you use the mouse, the keyboard or touch in it, and the terminal when you type there. Text the viewer puts on the clipboard counts too, because Hangul goes to a program that way. The agent's tools wait then. [`labdeck tool`](tool.md) describes them.

## Security

On a shared multi-user server, no part of an xpra or its X display is exposed to other accounts:

- **Unix socket only**: each xpra binds only a `0600` Unix domain socket inside its workspace's folder (`0700`). It opens no TCP, WebSocket, SSH, or mDNS listening ports.
- **Private Xauthority**: `Xvfb` starts with `-nolisten tcp` and a per-session `0600` Xauthority file populated over `xauth` stdin with a random 128-bit MIT-MAGIC-COOKIE-1 (no `-ac`, and no secret ever appears on a command line or in a log). Local X11 connections without that file are refused.
- **Relay authentication**: labdeck relays HTTP and WebSocket traffic to the Unix socket under `xpra-<pass>.labdeck.localhost:<port>`, using a pass derived from the signed-in device's secret and the workspace. Two workspaces are two origins, and the page of one cannot reach the other. Unauthenticated requests get `401`, cross-origin requests get `403`, wildcard CORS headers are stripped, strict `Content-Security-Policy` (`frame-ancestors`) is enforced, and active WebSockets close when the device signs out. The pass ends with the workspace. Outside access uses labdeck's normal authenticated tunnel flow.
- **Disabled features**: OpenGL, hardware video encoders (`--opengl=no --video-encoders=none --csc-modules=none`), mDNS, file transfer, printing, open-url, remote start-new-commands, audio/PulseAudio, webcam, dbus, notifications, system tray, bell, and multi-client sharing are all off. The shared GPU is never opened by xpra.
- **Only its own processes**: labdeck ends a display by the process numbers it wrote down, each with the moment the process started. A number that belongs to another process since is left alone.

## Keyboard, Hangul IME, clipboard, and iPad

- **EN / 한 layout toggle**: Switches the xpra XKB layout between `us` and `kr`.
- **⌘→⌃ toggle**: Maps Command to Control for copy/paste and common shortcuts on macOS (on by default on Mac).
- **Clipboard**: Bidirectional text clipboard works automatically in supported browsers. A built-in Clipboard bar lets you send or paste text (including Korean) directly into the focused X11 window and copy text received from X11.
- **Hangul**: type it with your own input method. A finished syllable goes to the program through its clipboard and a paste (Ctrl+V, or Shift+Insert in terminals), as X11 has no keys for whole syllables; keys and clicks that come meanwhile wait for it. The syllable you are still composing is shown by labdeck where you last clicked, not inside the program. Your own clipboard is left as it is, but the program's now holds that syllable.
- **iPad touch**: Single tap clicks, single-finger drag moves/selects, two-finger drag scrolls, long press (500 ms) right-clicks, and the keyboard button (`⌨`) opens the iPadOS on-screen keyboard.
- **Sharpness (`1x` / `2x`)**: Encodings use lossless-when-still WebP/PNG (`--encodings=webp,png,rgb,jpeg --min-quality=80 --auto-refresh-delay=0.15`) with `crisp-edges` rendering so text and thin layout lines stay sharp. On Retina screens, `1x` keeps legacy X11/Motif EDA tools at readable size, and the `1x`/`2x` button switches to true 2x physical Retina density when wanted.

## Requirements and configuration

Requires `xpra` 5.0+ (on Ubuntu 20.04, system `/usr/bin/xpra` 5.1.4 fails under Python 3.8; install xpra 6.2.2 in micromamba or conda-forge with Python 3.9+), `xpra-html5` (`/usr/share/xpra/www`), `Xvfb`, and `xauth`.

When a program opens before anyone connects to its screen, the agent uses `xpra control` to show the window. On distributions that package this command separately, install `xpra-client` alongside `xpra-server`. The graphical desktop client is optional.

Set the path in `~/.config/labdeck/config.toml` or via `LABDECK_XPRA` if needed:

```toml
xpra = "~/workspace/tools/micromamba/envs/xpra/bin/xpra"
```

Displays are numbered from `:250` to `:299`. `LABDECK_XPRA_DISPLAY_BASE` sets another first number.
