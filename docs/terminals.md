# Terminals and tmux

## Sessions and chat

The Sessions (세션, or 터미널 in a desktop window) screen opens tmux sessions as live terminals or as a chat view when a pane runs Claude Code or Codex.

### Codex

Run `codex` in a Linux tmux pane, or [attach it to a program](programs.md#agents). Sign in and finish any project trust prompt in **터미널**. In **대화**, send a message or attach a file. The attachment appears as a server path. The slash button lists common Codex commands. Use the terminal for pickers, free-form prompts and choices that cannot be confirmed in chat. A recognized numbered prompt is checked again before a choice is submitted.

The first message starts a conversation. You can draft the next message while you wait. If you start with a command such as `/model` or `/status`, Labdeck opens the terminal to show the result. Return to **대화** when you finish. After a reconnect or a change of conversation, **이전 Codex 초안 불러오기** lets you review a draft from the same pane and process. Check the terminal before resending anything marked **전송 미확인**.

Labdeck follows the foreground CLI and its local app server through Linux `/proc`. Before the first turn, there may be no conversation file yet. Once the CLI opens a rollout under `~/.codex/sessions`, chat reads its visible messages, tool calls, patches and results. Another conversation in the same folder is never used as a fallback. If process details are inaccessible or multiple primary threads are open, use the terminal. Remote app-server sessions and custom storage paths are outside this integration.

The browser saves unfinished messages on this device. Signed-in devices can see command arguments, tool outputs and patches. Keep secrets out of these. Raw model context, private reasoning and external image paths are excluded. Individual rollout records over 4 MiB are skipped. Use the CLI for items absent from the saved history.

### Claude Code

When a pane runs Claude Code, labdeck displays it as a conversation and sends what you type to that pane. Each tool call folds to one line, and new turns stream in as they are written. Clicking Terminal (터미널) at the top switches the same pane back to a terminal view.

<img src="images/chat.gif" width="300" alt="A conversation with Claude Code on a phone. A new question appears, then the command Claude runs to answer it, then the answer.">

For file attachments, `/` command suggestions, and waiting-session notices, see [Files](files.md#attachments-and-messages).

### Sending messages

- A small ring marks a message while it waits for the conversation history to catch up. If the server refuses it, the editor shows the reason and returns the text ahead of your next draft.
- If a connection drops, check the conversation and the terminal for the original message. In an empty editor, use **전송 미확인 글 불러오기** or **이전 Codex 초안 불러오기** to recover the text. Review it before pressing Send. Reloading the page never sends a message again.
- If the CLI is in the background, waiting for a choice, or already has a draft, switch to **터미널** to check its input. After a server upgrade, reload an old chat tab before sending.
- A message can be up to 100,000 characters. Messages are pasted into the pane one at a time.

### Questions and permission prompts

- When Claude Code asks a question or for permission, the choices on its screen appear under the conversation as buttons, including check boxes and several questions in a row.
- Direct input (직접 쓰기) answers with your own text, up to 10,000 characters.
- If the screen changed since the page read it, the answer is not sent and the current choices are shown.
- Answer in the terminal (터미널에서 답하기) is there for anything the buttons cannot do.

## Tabs and input

- On a wide screen or in a desktop window, each tmux session appears as a tab above the terminal, with a `+` button at the end to create a new session. Returning to a tab restores its window, pane, and whether the whole split window was shown. The tab row also holds the chat/terminal switch and the session menu.
- Rename session (세션 이름 바꾸기) in the session menu gives the tmux session another name. The programs in it keep running, and every screen that shows it follows the new name, also when the session is renamed in tmux itself.
- With a mouse, the tab row collapses into a thin edge until the pointer touches it or the window title bar. The pin button keeps it visible; each device remembers its pin state across all terminal windows.
- On a wide screen, typing goes directly to the terminal and the on-screen key row and input line stay hidden. Turn on Key row under the terminal (터미널 아래 키 줄) in Settings (설정) to show them.
- A file Claude hands over is a card in the conversation, with a picture shown in it, that opens the file or downloads it. In the terminal a picture handed over also comes up small in the corner for 8 seconds; press it to see it whole.
- Files named in an answer open over the conversation when they are pressed.
- Names of files in the terminal are links, whole (`/home/me/plot.png`), from `~`, or from the pane's folder (`src/main.rs:12`): a click or a tap opens the file over the terminal, and closing it leaves the terminal as it was. A name is underlined under the mouse when there is such a file. Web addresses open in the browser.
- Text input passes through labdeck's own text field so Hangul arrives as complete syllables.
- A terminal keeps 2,000 lines of scrollback. Opening a pane loads up to the last 2,000 lines tmux holds.
- The terminal draws with WebGL when the browser has a GPU for it. Without one (WebGL only in software, or a browser that does not say what draws it), or once the browser takes the GPU back, as an iPad short of memory does, it draws with the page's own elements and goes on. Drawn with WebGL, the text is not in the page, so the browser's find in page does not find it. To choose on one device, set `labdeck.terminal-renderer` in the browser's local storage to `dom` or `webgl` (`localStorage.setItem("labdeck.terminal-renderer", "dom")` in the console).

## Pictures

- Pictures Claude Code shows in its output (a pasted screenshot, an image it read) appear in the terminal.
- Inside tmux, Claude Code draws them only when tmux can name an outside terminal that reads them, and tmux names none for labdeck. Sessions and windows made in labdeck therefore start with `CLAUDE_CODE_FORCE_TERMINAL_IMAGES=1`. For a session made elsewhere, run `tmux set-environment -t <session> CLAUDE_CODE_FORCE_TERMINAL_IMAGES 1` and start Claude Code again in a new window.
- A terminal attached by hand that cannot draw kitty pictures shows blank boxes where they are.
- labdeck takes PNGs of up to 4 MiB, 8,192 pixels a side and 32 million pixels. It keeps up to 12 MiB and 64 million pixels of pictures per pane, 48 MiB and 192 million pixels in all, draws no more than 64 million pixels at once, and sends each picture's bytes once per connection. A picture command still open after 2 seconds, or longer than 4 MiB, is dropped and the output after it shows again.

## Sizing, splits, and tmux prefix keys

- Fit mode resizes the tmux window to match the browser viewport, like attaching a smaller terminal. Original size (원본 크기, the `↔` button) displays the terminal without resizing it.
- A split window renders as tmux lays it out (전체), with every pane in place. Drag the border between two panes to resize them using tmux's `resize-pane`. Selecting a single pane zooms it in tmux while open and unzooms it afterward; a zoom you triggered yourself is left untouched.
- tmux prefix keys work as in an attached client: `prefix %` and `prefix "` split panes, `prefix c` creates a window, `prefix o` and arrow keys switch panes, and any other bindings in your `prefix` table run as configured. The tmux button in the key row sends the prefix on keyboards without Ctrl.
- `prefix q` numbers every pane; press a digit or tap a pane to select it.
- `prefix d`, `prefix w`, and `prefix s` return to the session list.
- Bindings that prompt for confirmation (`prefix x`, `prefix &`) open a confirmation dialog.
- Copy mode, the tmux command prompt, and tmux menus require a native tmux client; labdeck reports this and takes no action.
- labdeck never changes tmux options and never kills a session unless you delete it in the app or run a tmux keybinding yourself.
