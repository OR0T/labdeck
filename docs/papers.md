# Papers and Sunlight

## Paper library and handwriting reader

The Papers (논문) screen browses folders under `~/papers` (or the directory set by `LABDECK_PAPERS` or `papers` in `config.toml`), four levels deep, newest first, and searches the full library by name.

Opening a paper launches a PDF reader with handwriting support for an Apple Pencil, a mouse, or a finger when Finger (손가락) is enabled.

![A paper open in the reader. The handwriting palette is unfolded, a highlighter is drawn over a sentence of the abstract, and a pen circles the heading and leaves a check mark in the margin.](images/paper.gif)

- Tools: pen, pencil, highlighter, and eraser, each with four colours, three widths, and undo/redo. Pencil pressure shapes the line (the pen uses [perfect-freehand](https://github.com/steveruizok/perfect-freehand), MIT). The pencil draws graphite grain that darkens with pressure and shades a broad light band when tilted.
- An Apple Pencil writes with its last-used tool even while the hand tool is selected. On iPads with hover support, holding the Pencil above the page shows where it will draw.
- The palette starts folded into two buttons: Write (필기) unfolds the palette, and Eraser (지우개) toggles between the eraser and the previous tool in one tap (replacing the Pencil double-tap, which Safari does not expose to web pages).
- Pinch with two fingers or a trackpad (Chrome, Edge, and Safari) to zoom between 50% and 400% around the midpoint. The `-` and `+` buttons step through 50, 75, 100, 150, 200, 300, and 400%. Placing a second finger on the page while drawing converts the gesture into a pinch and discards the stroke.
- Notes on `name.pdf` are stored beside it in `name.notes.json`; the PDF itself is never modified. When two devices write on the same paper, the later save loads the other device's notes and layers its own unsaved strokes on top. An unreadable notes file is renamed to `name.notes.json.bad`, never overwritten.
- PDFs opened from the Files (파일) screen use the same reader without handwriting.

## Sunlight

[Sunlight](https://suffier1.github.io/sunlight/#linux) adds translation, summaries, and Q&A for papers using the Claude Code, Codex, or Gemini session signed in on the server. labdeck installs it when the Papers screen first needs it, then [keeps it running](reviews.md#tools-labdeck-keeps-running) and updates it.

- If Sunlight is not installed for this user, labdeck downloads the package listed on Sunlight's site, checks its SHA-256 checksum, and runs the built-in installer (`scripts/sunlight.sh`). The package installs to `~/.local/opt/sunlight`, its command to `~/.local/bin/sunlight`, and its library to `~/.local/share/sunlight`. The first install takes a minute or two; if it fails, the screen shows the error and retries the next time Papers opens.
- If Sunlight is installed but not running when the Papers screen opens, labdeck runs `sunlight update` before starting it.
- 10 minutes after labdeck starts and every 6 hours after that, labdeck runs `sunlight update` when a newer version is listed and Sunlight has no work in progress (with work in progress it looks again in 30 minutes). That restarts a running Sunlight, and a page open in it loads again.
- labdeck adds its own addresses to `frame_ancestors` in `~/.local/share/sunlight/config.ini` so Sunlight can open inside a labdeck window:

  ```ini
  frame_ancestors=http://localhost:8770 http://labdeck.localhost:8770 http://127.0.0.1:8770
  ```

  If Sunlight was already running before this update, restart it (`sunlight restart`) as prompted in its window.
- A system-wide Sunlight at `/usr/local/bin/sunlight` is started as installed.
- To install or update Sunlight ahead of time, run `scripts/sunlight.sh` or `scripts/install.sh --sunlight`. With `sunlight = false` in `config.toml`, labdeck neither installs nor updates Sunlight and does not keep it running (the Papers screen still starts an installed one).
- Sign in once in a server terminal for the AI tools Sunlight uses (`claude auth login`, `codex login --device-auth`, or Gemini).

### Relay and usage in Papers

Sunlight accepts requests only from its own user account with the per-start session secret it writes on launch. Because labdeck runs as the same user, it reads that secret and signs Sunlight in through its relay.

When labdeck is opened at an address not on that `frame_ancestors` line (such as from outside), Sunlight opens in its own browser tab via the Open Sunlight (Sunlight 열기) button, which generates a one-time sign-in URL. When using direct port forwarding in that case, also forward Sunlight's port (shown by `sunlight status`):

```bash
ssh -L <port>:127.0.0.1:<port> you@server
```

Once configured:

- labdeck starts Sunlight when it starts and again whenever it stops. Opening the Papers screen or restoring a Sunlight window also starts it if it is not running. Sunlight keeps running when labdeck restarts.
- Open in Sunlight (Sunlight로 열기) in the reader sends the PDF to Sunlight. It asks for confirmation the first time because Sunlight starts translating using your subscription.
- Papers sent to Sunlight are marked Sunlight in the list and open there directly; Original (원본) beside the entry opens labdeck's own reader.

Sunlight's start command, session secret, and launch endpoints are configured in [`server/tools/sunlight.toml`](../server/tools/sunlight.toml) (`[start]`, `[session]`, and `[launch]`). Copy it to `~/.config/labdeck/tools/` to customize it.
