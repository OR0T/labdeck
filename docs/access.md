# Access and security

## Signing in locally

labdeck binds to `127.0.0.1` only. Reach it through an SSH port forward (or the [Mac app](install.md#mac-app)):

1. Forward the port from your device with the same port number on both sides:

   ```bash
   ssh -L 8770:localhost:8770 you@server
   ```

   In Termius, create a local port forward from `8770` to `localhost:8770`.

2. Open `http://localhost:8770` in a browser.
3. On the server, run `labdeck setup-code`. Enter the code on the sign-in page and set a password of at least 10 characters. Each setup code works once and expires after 10 minutes.

If you forget your password, click Forgot password (비밀번호를 잊었습니다) on the sign-in page and generate a new setup code on the server.

Settings (설정) lists signed-in devices under names guessed from their browsers, such as "iPad · Safari". Clicking Rename (이름 바꾸기) on the current device's row sets a custom name up to 40 characters; saving an empty name restores the guessed name.

The server accepts requests only for `localhost:<port>`, `127.0.0.1:<port>`, and `labdeck.localhost:<port>`. Any other host name is refused unless configured as an outside host below.

## Reaching labdeck from outside

labdeck keeps listening on `127.0.0.1` only. There are two ways in from outside:

| | Tailscale | Cloudflare tunnel |
|---|---|---|
| Suits | Your own devices, every day | A device where you cannot install a VPN app, or short use |
| Address | Fixed | New each time, or fixed with your own domain |
| Needs | The Tailscale app on each device | `cloudflared` on the server |
| Review tools and Sunlight | On ports of the same address | A tunnel each |

Both ask for your password and an authenticator code. Check first that your institution permits them.

## Fixed address with Tailscale

[`tailscale serve`](https://tailscale.com/docs/features/tailscale-serve) gives labdeck a fixed HTTPS address that only devices in your tailnet can open. The examples call it `labdeck.example.ts.net`.

1. Open labdeck on `localhost` and add an authenticator app in Settings (설정). Signing in at the new address requires its code.
2. On the server, set the address in `~/.config/labdeck/config.toml` and restart labdeck:

   ```toml
   public_host = "labdeck.example.ts.net"
   tool_ports = [8443, 8444, 8445, 8446]
   ```

3. On the machine that runs Tailscale, send the address and each tool port to labdeck. This is needed once; Tailscale keeps it across restarts.

   ```bash
   sudo tailscale serve --bg 8770
   for p in 8443 8444 8445 8446; do sudo tailscale serve --bg --https=$p 8770; done
   ```

4. Open `https://labdeck.example.ts.net` on a device with Tailscale on.

Review tools and Sunlight open at the tool ports, only on signed-in devices. labdeck picks the port, so a new tool needs no setup. Each device can have as many tools open as there are ports; one more takes the port unused for the longest. For more, add a port to `tool_ports` and serve it too. Without `tool_ports`, each tool opens through a Cloudflare tunnel.

Browsers send labdeck's cookies to every port of its host name. Do not serve anything you do not trust under the same name.

Sunlight allows the new address in its frame after a restart (`sunlight restart`). labdeck says so when it is needed.

### When the server cannot join your tailnet

On a shared server, run Tailscale on another machine of yours that is always on, such as a Raspberry Pi. It forwards port 8770 to the server over SSH, and steps 3 and 4 stay the same.

1. On that machine, make a key for this alone with `ssh-keygen -t ed25519 -N "" -f ~/.ssh/labdeck`.
2. On the server, add the public key to `~/.ssh/authorized_keys` with limits, so that it can only reach labdeck:

   ```
   restrict,port-forwarding,permitopen="localhost:8770",command="/bin/false" ssh-ed25519 AAAA...
   ```

3. Connect once by hand to check and accept the server's host key. Then keep the forward up with a service, such as `/etc/systemd/system/labdeck-forward.service`:

   ```ini
   [Unit]
   Description=Forward labdeck from the server
   After=network-online.target
   Wants=network-online.target

   [Service]
   User=you
   ExecStart=/usr/bin/ssh -N -i /home/you/.ssh/labdeck -o BatchMode=yes -o ExitOnForwardFailure=yes -o ServerAliveInterval=30 -L 127.0.0.1:8770:localhost:8770 you@server
   Restart=always
   RestartSec=10

   [Install]
   WantedBy=multi-user.target
   ```

4. Start it with `sudo systemctl enable --now labdeck-forward`.

## Temporary address with a Cloudflare quick tunnel

You can reach labdeck without a VPN while it continues listening on `127.0.0.1` only. On request, labdeck starts a Cloudflare quick tunnel with an HTTPS address under `trycloudflare.com` that forwards to labdeck's local port. No Cloudflare account or domain is needed, and the address changes each time you open outside access.

1. Place [`cloudflared`](https://github.com/cloudflare/cloudflared/releases) in `~/.local/bin` (or set `LABDECK_CLOUDFLARED=/path/to/cloudflared`) and restart labdeck.
2. Open labdeck locally on `localhost`, go to Settings (설정), open Add authenticator app (인증 앱 등록), scan the QR code with an authenticator app, and enter the 6-digit code. Signing in from outside requires both your password and an authenticator code, so this step is mandatory.
3. Click Open from outside (밖에서 열기) in Settings. The address appears there after a few seconds, and `labdeck status` on the server prints it too. Click Close (닫기) to shut the tunnel immediately.

## Outside tunnel behavior and limits

- Outside access stays as you left it. If it was open when labdeck stopped (an upgrade, a crash, a reboot), labdeck opens it again when it starts, without anyone signing in. If you closed it, it stays closed. When the network is not up yet, labdeck keeps trying, waiting longer each time up to five minutes, until it opens or you close it.
- The quick tunnel address is new each time. Settings and `labdeck status` show it. A tunnel that ends while labdeck runs is not started again until labdeck restarts. With an outside name set for good, without `cloudflared` or without an authenticator app, nothing is opened at the start.
- Failed sign-in attempts from outside have their own rate limits (5 per minute and 20 per hour across all external requests combined), so outside guessing cannot lock you out locally.
- Each authenticator code works once.
- If you lose your phone, run `labdeck setup-code` on the server to set a new password and clear the authenticator app. Register a new authenticator app before opening outside access again.
- Review tools and Sunlight also work from outside. Unless `tool_ports` is set, each tool gets its own quick tunnel when listed or opened (startup takes 10 seconds or more). That URL acts as the access key: anyone holding it reaches that tool as you, without a password or authenticator code, while the tunnel is up. The URL is random each time, sent only to your signed-in device, served over HTTPS, and never sent as a `Referer`. A tool tunnel closes after 30 minutes of inactivity, when the device signs out, or when outside access is closed. At most 4 tool tunnels can run at once.

## Fixed address with a Cloudflare named tunnel

Cloudflare does not guarantee that quick tunnels stay up. With a domain on a Cloudflare account, you can run a named tunnel yourself for a fixed hostname:

1. Create and configure the tunnel with `cloudflared tunnel create`, `cloudflared tunnel route dns`, and a `config.yml` whose `ingress` routes your hostname to `http://127.0.0.1:8770`.
2. Install or update labdeck with that hostname:

   ```bash
   scripts/install.sh --public-host labdeck.example.com
   ```

   You can also set `public_host` in `~/.config/labdeck/config.toml` or `LABDECK_PUBLIC_HOST` in the environment.

labdeck then accepts requests on that hostname with no quick tunnel to open.
