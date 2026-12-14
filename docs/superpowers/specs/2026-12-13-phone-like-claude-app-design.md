# Using labdeck on a phone as one uses the Claude app

The owner reads and steers Claude Code sessions from a phone. Next to the Claude app, five
things made that slower: a question or a permission prompt could only be answered in the
terminal tab; nothing told a locked phone that a turn had ended or was waiting; the session
list showed no state or last line; the conversation repeated one row per tool, had no copy
buttons, hid the choice made on a question, and drew light code blocks on the card's own
white; the composer spent two rows of the screen on text buttons.

## Goals

1. Answer a question or a permission prompt from the conversation tab.
2. Push notifications when a turn ends or starts to wait, while no page of that device is
   being looked at.
3. The session list says each session's state and its last line.
4. The conversation groups finished tools, copies code and messages, shows the answer given
   to a question, and gives code blocks their own background in the light theme.
5. A compact composer: the send button inside the field, the actions as icons.

Non-goals: a native app; a tunnel of fixed address (the owner's choice; push is built for
any HTTPS address); caching pages offline.

## Decisions

Answering (1) is driven by the screen. The permission prompt's choices exist only on the
screen, and the question flow (several questions, check boxes, a Submit step) is a state
machine of Claude Code's. The server reads the numbered menu from a fresh `capture-pane`
(Claude Code 2.1.346, the shapes in `claude/menu.rs` tests), the page shows it as buttons,
and a tap sends `{number, label}`. Under its own `answering` lock, the server reads the screen again and
sends the digit only if that number still carries that label; otherwise it answers
`needs_terminal`, as today. After each key the page reads the menu again, so a second
question or a Submit step shows up as the next menu. "Next" of a check-box question is the
→ key, as on screen. "Type something else", menus without numbers (the folder-trust prompt)
and numbers past 9 are left to the terminal, whose link stays under every menu.

Push (2) runs on the server: `events::poll` lists tmux only while a page listens, so while
a subscription exists it also lists, every 10 s, without a page, and compares each pane's
agent state with the last listing. A pane going from working to done, question or
permission sends one push to every subscribed device that has no visible page open (pages
say `visible`/`hidden` over the event socket). Messages are encrypted per RFC 8291 and
signed per RFC 8292 with `web-push-native`, posted over rustls (ring, webpki roots). The
VAPID key is made once and kept in the store, with the subscriptions; a push service
answering 404 or 410 drops its subscription. Only https endpoints are taken. The service
worker only shows notifications and opens the session on a tap; it caches nothing.
Notifications are turned on from a tap in Settings, which says when they cannot work: not a
secure context, or on iPhone not opened from the home screen. With the quick tunnel, the
address changes each time it starts, so a phone subscribes again at the new address.

Push was built and then held back from 1.3.9 at the owner's word; its two commits are
kept on the `mobile-push` branch.

3 to 5 are web only. Tools are grouped only when finished and consecutive. Copy uses
`navigator.clipboard` where the page is a secure context and says it cannot otherwise. The
composer keeps its accessible names (메시지, 보내기, 중단, 모드, 첨부).

## Order

Each item is its own commit, push last, so it can be held back alone.
