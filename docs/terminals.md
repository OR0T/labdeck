# Terminals and tmux

## Sessions and Claude Code view

The Sessions (세션, or 터미널 in a desktop window) screen opens tmux sessions as live terminals or as a chat view when a pane runs Claude Code.

When a pane runs Claude Code, labdeck displays it as a conversation and sends what you type to that pane. Each tool call folds to one line, and new turns stream in as they are written. Clicking Terminal (터미널) at the top switches the same pane back to a terminal view.

<img src="images/chat.gif" width="300" alt="A conversation with Claude Code on a phone. A new question appears, then the command Claude runs to answer it, then the answer.">

For file attachments, `/` command suggestions, and waiting-session notices in Claude Code panes, see [Files](files.md#attachments-and-claude-messages).

## Tabs and input

- On a wide screen or in a desktop window, each tmux session appears as a tab above the terminal, with a `+` button at the end to create a new session. Returning to a tab restores its window, pane, and whether the whole split window was shown. The tab row also holds the chat/terminal switch and the session menu.
- With a mouse, the tab row collapses into a thin edge until the pointer touches it or the window title bar. The pin button keeps it visible; each device remembers its pin state across all terminal windows.
- On a wide screen, typing goes directly to the terminal and the on-screen key row and input line stay hidden. Turn on Key row under the terminal (터미널 아래 키 줄) in Settings (설정) to show them.
- Text input passes through labdeck's own text field so Hangul arrives as complete syllables.

## Sizing, splits, and tmux prefix keys

- Fit mode resizes the tmux window to match the browser viewport, like attaching a smaller terminal. Original size (원본 크기, the `↔` button) displays the terminal without resizing it.
- A split window renders as tmux lays it out (전체), with every pane in place. Drag the border between two panes to resize them using tmux's `resize-pane`. Selecting a single pane zooms it in tmux while open and unzooms it afterward; a zoom you triggered yourself is left untouched.
- tmux prefix keys work as in an attached client: `prefix %` and `prefix "` split panes, `prefix c` creates a window, `prefix o` and arrow keys switch panes, and any other bindings in your `prefix` table run as configured. The tmux button in the key row sends the prefix on keyboards without Ctrl.
- `prefix q` numbers every pane; press a digit or tap a pane to select it.
- `prefix d`, `prefix w`, and `prefix s` return to the session list.
- Bindings that prompt for confirmation (`prefix x`, `prefix &`) open a confirmation dialog.
- Copy mode, the tmux command prompt, and tmux menus require a native tmux client; labdeck reports this and takes no action.
- labdeck never changes tmux options and never kills a session unless you delete it in the app or run a tmux keybinding yourself.
