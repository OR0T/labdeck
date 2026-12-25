# `labdeck tool`: a tool's windows and prompt for an agent

An agent that runs in a workspace of the Programs app sees and uses the X11 programs there with `labdeck tool <command>`, or with the same commands as an MCP server on stdio, `labdeck tool mcp`. You see every step in the same windows and the same terminal.

`LABDECK_WORKSPACE` names the workspace's folder. labdeck sets it in the workspace's terminals. The commands go to labdeck through `tool.sock` in that folder, which only your account can use. While labdeck restarts, a command waits up to 20 seconds for it. A command that was sent is never sent again.

## Windows

| Command | What it does |
|---|---|
| `windows` | Lists the windows: number, program, kind, title, size, process and terminal pane |
| `look [window]` | Takes a picture of all windows of one program |
| `click x y`, `double x y`, `right x y`, `move x y` | Mouse work at a place of the picture |
| `drag x1 y1 x2 y2 …` | Drags over the points. `--slow` spreads the drag over time, for a program that ignores a quick one |
| `scroll x y dx dy` | Wheel steps to the right and down; negative is left and up |
| `type "text"` | Types text of any language |
| `key ctrl+s` | Presses a key: `enter`, `escape`, `f5`, `shift+home` |

Mouse commands take `--mods ctrl,shift` and `--look <picture>`; `type` and `key` take `--window <number>`.

Coordinates are those of the picture, by default the last one this agent got. `type` and `key` go to the window of the last click, or to the one named, and the answer says which. Pictures are PNG files in the workspace's `pictures/` folder, at most 2,000 pixels wide or high; the last 50 are kept. Each action answers with a new picture, with the windows that opened or closed, with "nothing changed" when that is so, and says when the program is still at work.

If another program covers the place, the click still goes to the right one.

An action is sent only while what the agent saw is still so. Otherwise nothing is sent, and the answer says why and has a new picture. This happens when, since the agent's last picture:

- you used the mouse or the keyboard in the display,
- a window, menu or dialog of the program opened, closed or moved, or another agent used the program,
- what is shown right at the place of a click changed. A second click at a place that keeps moving is sent,
- the display or xpra was started again.

It is also refused while any program holds the keyboard or the mouse for itself, as a window that asks for a passphrase does. An open menu of the program is fine when it is in the agent's picture. An agent that has no picture yet has to `look` first. A command that comes within 0.7 seconds of an answer was decided on before that answer, and is held against the picture before it.

## Terminal

| Command | What it does |
|---|---|
| `shell` | Shows the last lines and what the terminal waits for |
| `run "line"` | Gives a line to the prompt and waits for it. Long output comes as its first 15 and last 20 lines, with a file that has all of it. `--no-wait` comes back at once |
| `answer "text"` | Answers a program that asks something |
| `wait` | Waits for the line that runs now, or with `--window <title>` or `--text <regex>` for a window or for text. `--seconds` is 30 unless given, 120 at most |

`run` is refused while something stands at the prompt, while the line there is unfinished (an open quote or loop), and while a program reads something that is not a prompt. `run` and `answer` are both refused at a password prompt, which only you can answer. When you typed in the terminal since the agent last saw it, it gets the last lines instead.

## You and the agent

- Your hands come first. The agent waits until you have not touched the tool for a second, up to 30 seconds. When you take the mouse during a slow drag, the drag ends and the button is released.
- While the agent is paused, everything but looking is refused, and it is told to stop.
- Text goes through the clipboard when the keyboard has no keys for it, when it is longer than 500 characters, or while Caps Lock is on. Only the agent's program gets that text; every other one gets what you had copied, in a program or in the browser, and your browser's clipboard does not change.
- When you close the last page that shows the display with a mouse button down, the button is released.
- An action is refused while a program has not answered for 3 seconds. Nothing was sent then, and trying again is fine.
- When labdeck ends or the workspace is closed during a drag, the button is released first. If labdeck is killed during a drag, the button stays pressed until labdeck runs again and releases it.
