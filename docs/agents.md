# Agents

The Agents (에이전트) screen groups the running Claude Code and Codex sessions of your Linux account. Open a session to respond. The list itself is read-only.

For [Codex](terminals.md#codex), the card uses the visible request, plan updates, tool calls and subagent activity saved by the CLI. Only recorded activity can appear. A session outside tmux has no live terminal prompt here. The Claude-specific files described below are optional when using Codex alone.

Sessions come in three groups, in this order. The list at the left shows one group at a time.

| Group | Sessions |
|---|---|
| Needs an answer (답 필요) | Claude asked a question, wants a permission, or has a plan to approve. The card shows what it asks, and Go and answer (답하러 가기) opens the conversation. |
| Working (진행 중) | A turn is going on, or something the session began in the background still runs. The session you asked last comes first. |
| Resting (쉬는 중) | The turn is over. The card shows your last request. |

A session outside tmux is shown too, marked Outside tmux (tmux 밖), but labdeck cannot open it.

## Steps

The steps of a session are its task list. Claude Code keeps one when this is in `~/.claude/settings.json`:

```json
"env": {"CLAUDE_CODE_ENABLE_TODO_TOOLS": "true"}
```

It holds for sessions started after that, and Claude makes a list when the work has several steps. A session without a list shows your last request (마지막 요청) and what it does now. A list that is done gives way to your next request. Of more than six steps, the five round the current one are shown.

Over the steps stands the goal given with `/goal`, or else the request that the list was made for.

## Subagents

Subagents at work come first, then those that ended in the turn still going on or in the last 30 minutes, up to eight in all. A subagent that waits for its own background work counts as working.

## What is read

Only files under `~/.claude` are read: `sessions`, `tasks`, and the conversations of running sessions and their subagents under `projects`. Links that lead out of the folder are not followed. Nothing is read while no page shows the screen. While one does, labdeck looks every two seconds and reads only what was added since. After labdeck starts, the first look goes through the last 16 MB of each conversation, or 64 MB when your last request is further back.
