# Settings

Per-account and per-machine settings live in `~/.config/labdeck/config.toml`. On first install, `scripts/install.sh` copies [`config.example.toml`](../config.example.toml) there with every line commented out. Existing files are never overwritten.

```toml
port = 8770
home = "~"                    # where the file browser starts
papers = "~/papers"           # the paper library
disks = ["/", "~"]            # folders whose disks the server screen reports
```

[`config.example.toml`](../config.example.toml) lists all remaining options: `tmux`, `public_host`, `tool_ports` (see [Access and security](access.md#fixed-address-with-tailscale)), the programs labdeck runs (`nvidia_smi`, `getent`, `agy`, `cloudflared`, and `xpra` for [Programs](programs.md)), `update`, `sunlight`, and shared cloud pods: `[pods]` with `dir`, `name` and [`[pods.hide_after]`](server.md#shared-cloud-pods).

## Precedence and validation

- Precedence order: command-line option, then environment variable, then `config.toml`, then defaults.
- Supported environment variables: `LABDECK_TMUX`, `LABDECK_PAPERS`, `LABDECK_NVIDIA_SMI`, `LABDECK_AGY`, `LABDECK_CLOUDFLARED`, `LABDECK_XPRA`, and `LABDECK_PUBLIC_HOST`.
- `LABDECK_XPRA_HTML` names the folder of xpra's HTML5 client.
- Set `LABDECK_CONFIG=/path/to/file` to read a different settings file.
- An unknown or misspelt key stops the server at startup and prints the line number, so the server never runs silently with mistyped settings.
- Run `labdeck config` to print the resolved settings and where each value came from. Restart labdeck after editing settings.

## Paths

labdeck contains no hardcoded user names, home directories, or host names.

- Settings file: `~/.config/labdeck/config.toml`
- Custom review tool definitions: `~/.config/labdeck/tools/`
- Server state (password hash, signed-in devices, saved commands, attachments): `~/.local/share/labdeck/`
- Supervisor and server log: `~/.local/state/labdeck/labdeck.log`
