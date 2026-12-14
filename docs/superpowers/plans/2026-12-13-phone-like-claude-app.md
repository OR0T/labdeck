# Phone like the Claude app: plan

Spec: `docs/superpowers/specs/2026-12-13-phone-like-claude-app-design.md`. Each task: failing
test first, then code, `cargo test` / `vitest` / Playwright (phone and tablet) green, one commit.

1. Answer menus from the conversation tab.
   - `server/src/claude/menu.rs`: `parse(screen) -> Option<Menu>` with `Menu { title, context: Vec<String>, options: Vec<Choice { number, label, hint, checked: Option<bool>, typed }>, next: bool }`; unit tests on the captured screens (one question, two questions, check boxes, Submit, permission, folder trust, an answer's numbered list).
   - `GET /api/panes/{pane}/menu` → `{menu}`; `POST /api/panes/{pane}/menu` `{number, label}` or `{next: true}` → re-reads under its own `answering` lock, sends the digit or `Right`, waits, returns the next `{menu}`; mismatch → 409 `needs_terminal`.
   - Web: `session/MenuSheet.tsx` replaces the waiting composer: title, context, one button per choice, 다음 for check boxes, 터미널에서 답하기 below. e2e with a shell script that draws a menu and records the keys it gets.
2. Session list: state word and last line per session (`snapshot` agent `state`, `summary`).
3. Conversation: finished consecutive tools in one fold; copy on code blocks and messages; the answer on a question card (`answers` from `toolUseResult`, server); light code block background.
4. Composer: send icon inside the field; 중단, 모드, 첨부 as icons with their names.
5. (Held back from 1.3.9; on the `mobile-push` branch.) Push: store tables, VAPID, `push.rs` (encrypt with RFC 8291 Appendix A vector test, send, drop on 404/410), poll without listeners while subscribed, visibility over the socket, `public/sw.js`, Settings section, `/api/push/*`.
