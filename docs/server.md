# Server and jobs

The Server (서버) screen displays CPU, memory, swap (when present), disks and their I/O (`/` and your home directory, or the folders listed in `disks`), GPUs, per-user totals, and your own jobs. A job is one of your process groups: commands running inside tmux panes and heavy process groups outside them. Other users' command lines are never read.

## Metrics and job notifications

- Nothing is polled unless the Server screen is open. While open, labdeck reads `/proc` and `nvidia-smi` every second.
- CPU and memory plots show the last minute, and each user has bars for their share of CPU, memory, and GPU memory.
- Set `LABDECK_NVIDIA_SMI=/path/to/nvidia-smi` (or `nvidia_smi` in `config.toml`) if `nvidia-smi` is not on `PATH`, or set it to an empty value to hide GPU metrics.
- Disk I/O (디스크 입출력) shows, for each listed disk, how fast it is read and written and the part of the time it is busy (for a RAID, its busiest disk), and how much of the last ten seconds something waited for a disk (디스크 대기, from `/proc/pressure/io`). Jobs show their own reads and writes. Only what reaches the disks counts, not what the page cache answers. A disk that is not on this machine, such as a network folder, has no row.
- Linux tells each user only the reads and writes of their own processes. To see the other users too, let a monitor that runs as root write their rates to a file, and link it as `user-io.tsv` in labdeck's state folder (`labdeck config` prints it as `state`). The file has a line `# scanned_at_unix=<time>`, then `<user><TAB><bytes read per second><TAB><bytes written per second>` lines. Numbers older than 30 seconds are ignored.
- Home directories (홈 디렉토리) shows how much of the disk each account's home takes up. Adding them up looks at every file, so it runs at most once a day, when the Server screen is open, at the lowest priority; 다시 재기 counts again at once, and the last result is kept across restarts. Folders you may not read and other disks mounted inside a home are left out of the sum and named under it (`≥` marks a sum with unreadable folders). Accounts come from `getent passwd` (UID 1000 and up); set `LABDECK_GETENT` (or `getent` in `config.toml`) to an empty value to turn it off.
- Notify (알림) on a job alerts you while the app is open when that job finishes.
- Jobs cannot be stopped from the Server screen; stop them from the pane's terminal.

## AI usage

AI usage (AI 사용량) shows 5-hour and weekly usage limits and reset times for Claude Code, Codex, and Antigravity (Gemini). Tools you do not use have no row. The usage response leaves out account names and conversation text.

- Claude Code reports its limits to its status-line command. Configure it once in `~/.claude/settings.json`:

  ```json
  "statusLine": {"type": "command", "command": "labdeck claude-status"}
  ```

  To keep an existing status line, pass it after `--` (`labdeck claude-status -- your-command`); it receives the same input and its output is displayed.
- Codex needs no setup. Labdeck checks the last 256 KiB of each of the five most recently modified rollouts in `~/.codex/sessions/YYYY/MM/DD`, including resumed sessions in older folders. It follows no symbolic links below `sessions` and shows the latest recorded limits it finds. If none of those tails contains limits, Codex has no row.
- Antigravity limits come from `agy /usage`, polled at most every 5 minutes while the screen is open. Set `LABDECK_AGY=/path/to/agy` (or `agy` in `config.toml`), or set it to an empty value to disable polling.

## Shared cloud pods

Shared cloud pods appear when `[pods]` in `config.toml` sets `dir` (and optionally `name` for the section heading). The view shows CPU, memory, every GPU (utilization, memory, temperature, and whose jobs are on it), and each user's share.

labdeck does not measure the pods itself; it reads `pod*.json` files written to that folder by an external monitor of your own. Pods that the monitor could not reach are marked as unreachable. Command lines inside those files are not shown.

A pod that is going away can be given its last day. It is shown through that day, in the server's time zone, and not from the day after. The monitor and its files are left as they are. A day that cannot be read is logged when labdeck starts and hides nothing.

```toml
[pods]
dir = "/var/cache/pods"

[pods.hide_after]
"pod-1" = "2026-12-31"
```

## EDA license seats

EDA license seats are read from `lic.json` written by the same monitor. For each license server, it lists every tool with seats taken and remaining, and who in the lab holds them (with lab members listed first). Unreachable license servers are marked accordingly. License server addresses are not shown.

Turn off License seats on the server screen (서버 화면의 라이선스 좌석) in Settings (설정) to hide this section on the current device.
