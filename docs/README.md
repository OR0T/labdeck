# Documentation

The labdeck interface is in Korean. Throughout these pages, each button or menu item is named in English followed by the Korean label shown on screen, for example Settings (설정).

| Page | Covers |
|---|---|
| [Install and update](install.md) | Requirements, server installation, CLI commands, automatic updates, and the Mac app |
| [Settings](settings.md) | `config.toml`, environment variables, precedence, and data paths |
| [Access and security](access.md) | Port forwarding, signing in, Tailscale, Cloudflare tunnels, authenticator app, and rate limits |
| [Terminals and tmux](terminals.md) | tmux tabs, Claude Code chat view, pane resizing, and prefix keys |
| [Files](files.md) | Browsing, changing and uploading files, previews and editing, Claude message attachments, slash commands, and notices |
| [Server and jobs](server.md) | Host metrics, jobs, AI subscription limits, shared cloud pods, and EDA license seats |
| [Review tools](reviews.md) | Pages screen, `*.labdeck.localhost` relay, datadeck, saved layouts, custom tool TOML files, and tools labdeck keeps running |
| [Papers and Sunlight](papers.md) | Paper library, PDF handwriting reader, and Sunlight integration |
| [Desktop and windows](desktop.md) | Phone and desktop layouts, themes, window tiling, Dock, menu bar, and shortcuts |
| [Programs](programs.md) | Workspaces for X11 programs through xpra: terminal, display and agent, security, keyboard and iPad, requirements |
| [Agents](agents.md) | What every Claude Code session does: goal, steps, subagents, waiting questions |
| [`labdeck tool`](tool.md) | How an agent sees and uses the windows and the prompt of a workspace |
| [Development](development.md) | Building, unit and Playwright tests, performance notes, and recording README images |

Related files in the repository:

- [Configuration example](../config.example.toml)
- [Mac app build guide](../mac/README.md)
- [Performance measurements](perf/)
