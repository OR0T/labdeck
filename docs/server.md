# Server and jobs

The Server (서버) screen displays CPU, memory, swap (when present), disks (`/` and your home directory, or the folders listed in `disks`), GPUs, per-user totals, and your own jobs. A job is one of your process groups: commands running inside tmux panes and heavy process groups outside them. Other users' command lines are never read.

## Metrics and job notifications

- Nothing is polled unless the Server screen is open. While open, labdeck reads `/proc` and `nvidia-smi` every second.
- CPU and memory plots show the last minute, and each user has bars for their share of CPU, memory, and GPU memory.
- Set `LABDECK_NVIDIA_SMI=/path/to/nvidia-smi` (or `nvidia_smi` in `config.toml`) if `nvidia-smi` is not on `PATH`, or set it to an empty value to hide GPU metrics.
- Notify (알림) on a job alerts you while the app is open when that job finishes.
- Jobs cannot be stopped from the Server screen; stop them from the pane's terminal.

## AI usage

AI usage (AI 사용량) shows 5-hour and weekly usage limits and reset times for Claude Code, Codex, and Antigravity (Gemini). Tools you do not use have no row. Account names and conversation text are never read.

- Claude Code reports its limits to its status-line command. Configure it once in `~/.claude/settings.json`:

  ```json
  "statusLine": {"type": "command", "command": "labdeck claude-status"}
  ```

  To keep an existing status line, pass it after `--` (`labdeck claude-status -- your-command`); it receives the same input and its output is displayed.
- Codex limits are read automatically from the newest conversation under `~/.codex`, with no setup required.
- Antigravity limits come from `agy /usage`, polled at most every 5 minutes while the screen is open. Set `LABDECK_AGY=/path/to/agy` (or `agy` in `config.toml`), or set it to an empty value to disable polling.

## Shared cloud pods

Shared cloud pods appear when `[pods]` in `config.toml` sets `dir` (and optionally `name` for the section heading). The view shows CPU, memory, every GPU (utilization, memory, temperature, and whose jobs are on it), and each user's share.

labdeck does not measure the pods itself; it reads `pod*.json` files written to that folder by an external monitor of your own. Pods that the monitor could not reach are marked as unreachable. Command lines inside those files are not shown.

## EDA license seats

EDA license seats are read from `lic.json` written by the same monitor. For each license server, it lists every tool with seats taken and remaining, and who in the lab holds them (with lab members listed first). Unreachable license servers are marked accordingly. License server addresses are not shown.

Turn off License seats on the server screen (서버 화면의 라이선스 좌석) in Settings (설정) to hide this section on the current device.
