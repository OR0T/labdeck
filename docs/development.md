# Development

## Building and running tests

```bash
scripts/build.sh                            # build the web app, then the release binary
node scripts/notices.mjs                    # after a dependency changes: the third-party notices a release carries
cargo test -p labdeck                       # server tests (uses a private tmux socket)
cd web && npx vitest run                    # web unit tests
cd web && npx playwright install chromium   # install Playwright Chromium once
cargo build -p labdeck && (cd web && npm run build && npx playwright test)
```

The Playwright browser tests launch the debug server binary on a spare port with its own private tmux server and synthetic Claude Code files. They never read `~/.claude` or touch your live tmux sessions. On Ubuntu 20.04, Playwright is pinned to 1.58, the last version shipping a compatible Chromium build.

### Codex

For the optional Codex integration test on Linux, run
`LABDECK_TEST_CODEX="$(command -v codex)" cargo test -p labdeck --test codex_cli -- --ignored`.
It starts the actual CLI in a private tmux server with a temporary home and a loopback Responses fixture. It needs neither a login nor paid inference. Run `npx playwright test --project=phone --project=tablet e2e/codex.spec.ts` in `web` for synthetic UI coverage.

To check a switch from a test Claude process to the npm Codex CLI, build the server and the web app first. From `web` on Linux, run
`LABDECK_TEST_CODEX="$(command -v codex)" npx playwright test e2e/codex-workspace.spec.ts --project=tablet --workers=1`.
The test checks that the terminal and its running process survive the switch, then exchanges English and Korean messages with a loopback fixture. Use an isolated test environment with no external network access. The test uses a temporary CLI home and reads the actual process table for its own panes.

## Performance measurements

Benchmarks and instructions for repeating them are in [`docs/perf/`](perf/).

`web/e2e/leaks.spec.ts` runs with the other browser tests. It opens and closes each screen many times and fails when page elements, listeners or memory stay behind. Add a screen that holds canvases, sockets or timers to its list.

## Recording README screenshots and GIFs

The images in `docs/images/` are captured against a server populated with synthetic sessions, jobs, and papers (requires Python with Pillow):

```bash
cargo build -p labdeck && cd web && npm run build
npx playwright test -c tour.config.ts && python3 tour/gif.py
```

## Building the Mac app

Build and packaging instructions for macOS are in [`mac/README.md`](../mac/README.md).
