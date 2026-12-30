# labdeck

labdeck is a single-binary web console for a Linux research server that puts tmux terminals,
Claude Code and Codex chats, GPU and job monitoring, files, papers, and review servers on one page.

[![tests](https://github.com/OR0T/labdeck/actions/workflows/tests.yml/badge.svg)](https://github.com/OR0T/labdeck/actions/workflows/tests.yml) [![release](https://img.shields.io/github/v/release/OR0T/labdeck)](https://github.com/OR0T/labdeck/releases/latest) [![license](https://img.shields.io/github/license/OR0T/labdeck)](LICENSE)

![labdeck desktop showing a tmux training run beside the server screen with CPU, memory, disk, AI usage, and GPU meters](docs/images/desktop.gif)

## What it does

The web interface is in Korean. On phones each screen fills the display with a bottom bar; on
screens 600 px or wider each tool opens as a window on a desktop with a Dock and menu bar.

- In [Terminals](docs/terminals.md) (세션), open tmux sessions with tabs, splits, and prefix keys.
  Switch a Claude Code or [Codex](docs/terminals.md#codex) pane to live chat to reply and inspect tool calls.
- Server and jobs (서버): watch CPU, memory, disks, GPUs, your jobs, Claude Code / Codex /
  Antigravity limits, shared cloud pods, and EDA license seats.
- Files (파일): browse, manage, preview, edit, search, download, and upload files (up to 2 GiB
  each), and attach files to Claude Code or Codex messages.
- Review tools (페이지): open local `tex-mcp-web`, `html-mcp-web` and
  [datadeck](https://github.com/OR0T/datadeck) servers inside labdeck over one forwarded port,
  keeping saved layouts across restarts.
- Programs (프로그램): run X11 programs on the server, such as KLayout or a waveform viewer,
  inside labdeck. Needs `xpra` on the server.
- [Agents](docs/agents.md) (에이전트) shows what Claude Code and Codex are working on and which
  sessions need your reply.
- Papers (논문): browse and search `~/papers`, write on PDFs with an Apple Pencil, mouse, or
  finger (`name.notes.json` beside the PDF), and send papers to Sunlight for translation and Q&A.

![Four labdeck phone screens: tmux sessions, Claude Code chat, terminal with key row, and server meters](docs/images/phone.png)

![PDF paper reader with the handwriting palette open, highlighted abstract text, and pen annotations](docs/images/paper.gif)

## Quick start

The [Windows x64 app](#windows-app) can install and start labdeck on an x86-64 Linux server.

To build the server yourself, use Linux with tmux 3.2+, stable Rust and Node.js 22.

1. Build, install, and start under the supervisor (`--cron` starts again after reboots):

   ```bash
   git clone https://github.com/OR0T/labdeck.git
   cd labdeck
   scripts/install.sh --cron
   ```

2. Forward port `8770` from your device and open `http://localhost:8770`:

   ```bash
   ssh -L 8770:localhost:8770 you@server
   ```

3. Generate a one-time setup code on the server, enter it on the sign-in page, and set a password:

   ```bash
   labdeck setup-code
   ```

Installed servers check GitHub releases every 6 hours and update automatically. See
[Install and update](docs/install.md) for options, CLI commands, and update settings.

## Windows app

Download `labdeck_<version>_x64-setup.exe` from the
[latest stable release](https://github.com/OR0T/labdeck/releases/latest).
Choose your SSH host, then **서버 확인** to check your account. If labdeck is missing,
choose **설치하고 실행**. The app manages the SSH tunnel. See the
[Windows guide](mac/WINDOWS.md) for SSH setup, first sign-in and updates.

## Mac app

Download `labdeck-mac-<version>.dmg` (about 8 MB) from the
[latest release](https://github.com/OR0T/labdeck/releases/latest) and drag labdeck to
Applications. It shows labdeck in a WebKit window, runs system `ssh` using `~/.ssh/config`
(reusing an existing port `8770` forward when present), never stores passwords or keys, and
updates from GitHub releases.

Because it is ad-hoc signed, allow the first launch in System Settings under Privacy & Security
(Open Anyway). See [Install and update](docs/install.md#mac-app) and
[mac/README.md](mac/README.md) to build from source.

## Remote access and security

labdeck binds to `127.0.0.1` only and refuses unknown host names. Local access uses an SSH port
forward and a password (10+ characters) set with a 10-minute one-time setup code.

From your own phone and laptop, use Tailscale: `tailscale serve` gives labdeck a fixed HTTPS
address, and review tools and Sunlight open at the same address. To connect without a VPN, install
`cloudflared` and open an on-demand Cloudflare quick tunnel in Settings, or run a named tunnel with
`--public-host`. Outside sign-in requires both your password
and a 6-digit authenticator app code, with separate external rate limits (5 per minute, 20 per
hour). See [Access and security](docs/access.md).

## Documentation

Full guides live in [docs/](docs/README.md):

| Guide | Topics |
|---|---|
| [Install and update](docs/install.md) | Requirements, `install.sh` flags, CLI commands, auto-updates, Windows and Mac apps |
| [Settings](docs/settings.md) | `config.toml`, environment variables, precedence, paths |
| [Access and security](docs/access.md) | Signing in, devices, Tailscale, Cloudflare tunnels, TOTP, tool ports and tunnels |
| [Terminals and tmux](docs/terminals.md) | Session tabs, Claude Code and Codex chat, pane resizing, prefix keys |
| [Files](docs/files.md) | Browsing, uploads, previews, editing, attachments, `/` commands, waiting notices |
| [Server and jobs](docs/server.md) | Metrics, jobs, AI limits, cloud pods, EDA license seats |
| [Review tools](docs/reviews.md) | Pages screen, `*.labdeck.localhost` relay, layouts, custom TOMLs |
| [Papers and Sunlight](docs/papers.md) | PDF reader, handwriting, zoom, Sunlight auto-setup and relay |
| [Desktop and windows](docs/desktop.md) | Layouts, themes, window tiling, Dock, menu bar, shortcuts |
| [Programs](docs/programs.md) | X11 programs through xpra, `DISPLAY`, keyboard, iPad, requirements |
| [Agents](docs/agents.md) | Claude Code and Codex progress, subagents and waiting questions |
| [Development](docs/development.md) | Builds, server/unit/Playwright tests, benchmarks, tour images |

## Figures for reviewed documents

[figma-figures](https://github.com/OR0T/figma-figures) is an optional Claude Code plugin that draws
the figures of your HTML and LaTeX documents in Figma. Install it in Claude Code on the server, with
the [Figma MCP server](https://developers.figma.com/docs/figma-mcp-server/) connected:

```
/plugin marketplace add OR0T/figma-figures
/plugin install figma-figures@figma-figures
```

Claude in labdeck's terminals can then use it, with nothing to set up in labdeck.

## Development

```bash
scripts/build.sh              # build web app and release binary
cargo test -p labdeck         # server tests (uses a private tmux socket)
cd web && npx vitest run      # web unit tests
```

Playwright end-to-end tests, performance notes (`docs/perf/`), and image recording scripts are in
[docs/development.md](docs/development.md).

To contribute, see [CONTRIBUTING.md](CONTRIBUTING.md).

## Contributors

| GitHub | Name | Work |
|---|---|---|
| [@OR0T](https://github.com/OR0T) | Junghyun Yoon | labdeck: server, web app, and Mac app |
| [@gyum-lab](https://github.com/gyum-lab) | Gyumin Kim | [tmux-mobile](https://github.com/q-mini/tmux-mobile): phone tmux idea labdeck started from |
| [@MiiKiyoshi](https://github.com/MiiKiyoshi) | MiiKiyoshi | [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web): review servers behind Pages |
| [@suffier1](https://github.com/suffier1) | Won | [Sunlight](https://github.com/suffier1/sunlight): paper reader behind translation and Q&A on Papers |

## Credits

- [tmux-mobile](https://github.com/q-mini/tmux-mobile) by Gyumin Kim: the phone-tmux idea labdeck
  started from (none of its code is in this repository).
- [tex-mcp-web](https://github.com/MiiKiyoshi/tex-mcp-web) and
  [html-mcp-web](https://github.com/MiiKiyoshi/html-mcp-web) by MiiKiyoshi (MIT): external review
  servers labdeck talks to over HTTP.
- [Sunlight](https://github.com/suffier1/sunlight) by Won: external paper reader installed from
  its author's site and not part of this repository or labdeck's releases.
- [Night Owl and Light Owl](https://github.com/sdras/night-owl-vscode-theme) by Sarah Drasner (MIT):
  the colours of the 올빼미 themes.

Report issues with these tools to their own repositories.

## License

[AGPL-3.0-only](LICENSE) for versions after v1.4.0. A commercial licence without the AGPL's terms
is available from the author; see [NOTICE](NOTICE). v1.4.0 and earlier remain under the MIT
License, and parts contributed under MIT keep their notice in [NOTICE](NOTICE).
