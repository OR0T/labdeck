# Review tools

The Pages (페이지) screen lists running paper and slide review servers: HTML for `html-mcp-web`, TeX for `tex-mcp-web`, and a group for each custom tool you define. Each row shows the folder, port, state, and open comment count, and opens the tool inside labdeck.

On a wide screen or in a desktop window, other documents from the same tool appear as tabs above the document (TeX with TeX, HTML with HTML). As with terminal tabs, the tab row collapses to an edge under a mouse and its pin keeps it visible; documents and terminals keep separate pin states.

## Port forwarding and relay

Open labdeck at `http://labdeck.localhost:8770` (or `http://localhost:8770`) to forward only labdeck's port. Each review tool is then relayed through labdeck under a dedicated hostname (`p<port>-<pass>.labdeck.localhost:8770`) given only to a signed-in device.

Every `*.localhost` name resolves to the local machine automatically, so no DNS or hosts setup is needed. Because browsers treat `labdeck.localhost` as a separate origin from `localhost`, sign in once under `labdeck.localhost`.

In browsers that do not resolve `*.localhost`, each tool opens directly at its own port, which you must also forward over SSH:

```bash
ssh -L 8770:localhost:8770 -L 8774:localhost:8774 you@server
```

The Pages screen tells you which port needs forwarding.

## Saved layouts

labdeck stores each tool's `localStorage` state (such as `tex-mcp-web`'s split view, translation toggle, and panel sizes) per tool regardless of port and restores it whenever you reopen the tool. Reloads, restarting a tool on a different port, switching browsers, or Safari clearing frame storage all restore the saved layout.

## Adding or changing a tool

Each tool is described by a single TOML file specifying its process names, the endpoint that lists its items, the response fields to read, and the URL to open. Setting `whole = true` under `[list]` treats a server as a single row (its folder), opened at `/` with the combined open comment count of all its items, for tools that manage item tabs themselves.

- Built-in definitions live in [`server/tools/`](../server/tools/).
- Placing a file with the same `name` in `~/.config/labdeck/tools/` overrides the built-in definition; any other TOML file in that folder adds a new tool.
- Restart labdeck after editing tool definitions; no rebuild is needed.
