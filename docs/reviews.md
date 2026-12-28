# Review tools

The Pages (페이지) screen lists running review servers: HTML for `html-mcp-web`, TeX for `tex-mcp-web`, the projects of [datadeck](#datadeck), and a group for each custom tool you define. Each row of a review server shows the folder, port, state, and open comment count, and opens the tool inside labdeck.

On a wide screen or in a desktop window, other documents from the same tool appear as tabs above the document (TeX with TeX, HTML with HTML). As with terminal tabs, the tab row collapses to an edge under a mouse and its pin keeps it visible; documents and terminals keep separate pin states.

Only tools of your own account are listed. With `shared_pages = true` in `~/.config/labdeck/config.toml`, the `tex-mcp-web` and `html-mcp-web` pages other accounts on the machine share with you are listed too, marked with their owner. labdeck cannot see which port such a page has, so it then asks every loopback port of each account that runs one of these tools.

A tool that is slow to answer does not hold up the list: its row shows what it last told until it answers again.

## Port forwarding and relay

Open labdeck at `http://labdeck.localhost:8770` (or `http://localhost:8770`) to forward only labdeck's port. Each review tool is then relayed through labdeck under a dedicated hostname (`p<port>-<pass>.labdeck.localhost:8770`) given only to a signed-in device.

Every `*.localhost` name resolves to the local machine automatically, so no DNS or hosts setup is needed. Because browsers treat `labdeck.localhost` as a separate origin from `localhost`, sign in once under `labdeck.localhost`.

In browsers that do not resolve `*.localhost`, each tool opens directly at its own port, which you must also forward over SSH:

```bash
ssh -L 8770:localhost:8770 -L 8774:localhost:8774 you@server
```

The Pages screen tells you which port needs forwarding.

## datadeck

[datadeck](https://github.com/OR0T/datadeck) keeps worksheets and graphs that you and an agent both edit. One server serves all your projects, and the Pages screen lists one row for each project it has opened.

- labdeck [keeps it running](#tools-labdeck-keeps-running) from `~/.local/bin/datadeck`, and also starts it when the Pages screen opens and no datadeck runs. It goes on when labdeck stops or restarts.
- datadeck listens on port 7380. If another account's program holds that port, datadeck cannot start and the Pages screen does not list it.
- datadeck answers only requests that carry the token it keeps in `~/.local/share/datadeck/session.json` in a header, or the page key its sign-in link sets as a cookie. The page key is made from the token and opens datadeck's page, never `/mcp` or `/api/launch`.
- The relay reads that file and adds the token to each request to your own datadeck, never to another account's page shared with you. So you reach datadeck through labdeck's port and forward no other port.
- Under its relay name, or its tunnel address from outside, datadeck answers as you, like any relayed tool. Its page lists, opens and changes your projects, and a client that is not a browser page reaches its agent endpoint `/mcp` as well.
- datadeck refuses `/mcp` and `/api/launch` to any request a browser page makes (one with `Origin` or `Sec-Fetch-Site`), and the relay refuses `/api/launch` to any client. Agents on the server reach `/mcp` on datadeck's own port with the token.

## Saved layouts

labdeck stores each tool's `localStorage` state (such as `tex-mcp-web`'s split view, translation toggle, and panel sizes) per tool regardless of port and restores it whenever you reopen the tool. Reloads, restarting a tool on a different port, switching browsers, or Safari clearing frame storage all restore the saved layout.

## Adding or changing a tool

Each tool is described by a single TOML file specifying its process names (and, for one started with `python -m`, its `modules`), the endpoint that lists its items, the response fields to read, and the URL to open. Setting `whole = true` under `[list]` treats a server as a single row (its folder), opened at `/` with the combined open comment count of all its items, for tools that manage item tabs themselves.

- Built-in definitions live in [`server/tools/`](../server/tools/).
- Placing a file with the same `name` in `~/.config/labdeck/tools/` overrides the built-in definition; any other TOML file in that folder adds a new tool.
- Restart labdeck after editing tool definitions; no rebuild is needed.

## Tools labdeck keeps running

`labdeck serve` (and so `labdeck supervise`) starts every tool whose description has a `[start]` section, today datadeck and Sunlight, when it starts and none of the tool runs, and starts it again when it stops. A tool counts as running while a process of your account runs under one of its `commands` names (the first 15 characters, as Linux keeps a process's name), or while the program labdeck started for it has not ended, whatever its name. Another account's datadeck or Sunlight on the same machine does not count, and a second copy is never started.

- A tool that stops is started again within a few seconds. One that keeps stopping soon after it starts waits 2 seconds, then twice as long each time, up to 5 minutes. After 10 minutes up it is answered at once again. Once it waits 5 minutes, its stops and starts are logged at most once an hour.
- A tool whose program is not there is skipped and reported once. It is kept from the moment it is installed.
- While labdeck installs or updates Sunlight, it waits. Sunlight started this way is not updated first; the regular update check does that.
- The tools run on their own: stopping or restarting labdeck leaves them running.
- With `sunlight = false` in the settings file, Sunlight is never started this way.

The log says when a tool is started, when it stopped and when its next start waits (lines from `labdeck::keep`). To have labdeck never start a tool, copy its description to `~/.config/labdeck/tools/` without the `[start]` section.
