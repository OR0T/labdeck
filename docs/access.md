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

You can reach labdeck without a VPN while it continues listening on `127.0.0.1` only. On request, labdeck starts a Cloudflare quick tunnel with an HTTPS address under `trycloudflare.com` that forwards to labdeck's local port. No Cloudflare account or domain is needed, and the address changes each time you open outside access.

Check first that your institution permits outbound tunnels.

1. Place [`cloudflared`](https://github.com/cloudflare/cloudflared/releases) in `~/.local/bin` (or set `LABDECK_CLOUDFLARED=/path/to/cloudflared`) and restart labdeck.
2. Open labdeck locally on `localhost`, go to Settings (설정), open Add authenticator app (인증 앱 등록), scan the QR code with an authenticator app, and enter the 6-digit code. Signing in from outside requires both your password and an authenticator code, so this step is mandatory.
3. Click Open from outside (밖에서 열기) in Settings. The address appears there after a few seconds, and `labdeck status` on the server prints it too. Click Close (닫기) to shut the tunnel immediately.

## Outside tunnel behavior and limits

- Outside access starts closed whenever labdeck starts, restarts, or reboots. Open it again from `localhost` to get a new address.
- Failed sign-in attempts from outside have their own rate limits (5 per minute and 20 per hour across all external requests combined), so outside guessing cannot lock you out locally.
- Each authenticator code works once.
- If you lose your phone, run `labdeck setup-code` on the server to set a new password and clear the authenticator app. Register a new authenticator app before opening outside access again.
- Review tools and Sunlight also work from outside. Each tool gets its own quick tunnel when listed or opened (startup takes 10 seconds or more). That URL acts as the access key: anyone holding it reaches that tool as you, without a password or authenticator code, while the tunnel is up. The URL is random each time, sent only to your signed-in device, served over HTTPS, and never sent as a `Referer`. A tool tunnel closes after 30 minutes of inactivity, when the device signs out, or when outside access is closed. At most 4 tool tunnels can run at once.

## Fixed address with a named tunnel

Cloudflare does not guarantee that quick tunnels stay up. With a domain on a Cloudflare account, you can run a named tunnel yourself for a fixed hostname:

1. Create and configure the tunnel with `cloudflared tunnel create`, `cloudflared tunnel route dns`, and a `config.yml` whose `ingress` routes your hostname to `http://127.0.0.1:8770`.
2. Install or update labdeck with that hostname:

   ```bash
   scripts/install.sh --public-host labdeck.example.com
   ```

   You can also set `public_host` in `~/.config/labdeck/config.toml` or `LABDECK_PUBLIC_HOST` in the environment.

labdeck then accepts requests on that hostname with no quick tunnel to open.
