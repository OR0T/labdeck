# Shared review pages Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Accounts the owner names in `share` can open the owner's tex-mcp-web / html-mcp-web review page on the same Linux server, comment under their account name, edit, and press Call agent, which always reaches the owner's session; labdeck lists pages shared with its user.

**Architecture:** The review server finds the uid of each loopback connection in `/proc/net/tcp{,6}` and answers only the owner and the `share` accounts. Comments carry the writer's account in `ThreadEntry.name`. Owner-only endpoints check the role. The account code is written in tex-mcp-web's `shared/` and `static/shared/` (copied to html-mcp-web by the maintainer's `scripts/share_page.py`). labdeck finds other accounts' review ports through the uid column of listening sockets.

**Tech Stack:** Python 3.10+, aiohttp, pytest (+ selenium browser tests) in tex-mcp-web and html-mcp-web; Rust (axum, tokio) and React/TypeScript in labdeck.

**Spec:** `docs/superpowers/specs/2026-12-11-shared-review-pages-design.md`

## Global Constraints

- Config key: `share: [<account>, ...]` (list of Linux account names only; no shown names, GECOS never read).
- `share` absent: behaviour identical to today. `share` present (even `[]`): on Linux only the owner uid and the listed uids are answered, others get 403. On non-Linux, `share` is a config error saying sharing needs Linux.
- With `share` set, `page_token` is not asked for.
- Teammates may: read, comment, reply, resolve, archive, Undo, Call agent, save source, apply/reject suggestions, files panel actions, browser-only settings. Owner only: everything under `/overleaf/*`, `POST /update`, server-changing settings (translation model/command), the Share setting.
- Call agent always goes to the owner's listener; the press line names the presser.
- Pages show account names only.
- Code shared between the tools is edited only in tex-mcp-web (`shared/`, `static/shared/`); html-mcp-web copies are never edited by hand.
- Commits: author `orot <87887802+OR0T@users.noreply.github.com>`, no Claude trailers; PR bodies without a Claude footer.
- Do not push or open PRs without the user's go-ahead for that phase; the user approved the design on 2026-12-11.

## Review Focus

- A browser that reaches `localhost` over IPv6 (`::1`) or IPv4-mapped addresses must resolve the same account as IPv4 (test in Task 1).
- A keep-alive connection or a WebSocket opened before the owner removes an account from `share` must stop being answered: the next request is refused and the open WebSocket is closed on config reload (test in Task 3).
- The owner's own programs (agent tools, waiter, monitor, headless Chrome if any) connect as the owner and must keep working with `share` set (test in Task 3).
- A connection whose socket is not in `/proc/net/tcp*` (another network namespace) is refused, not treated as the owner (test in Task 1).
- labdeck's relay connects as the viewer's account, so a page not shared with that viewer answers 403 and stays out of the list (test in Task 9).

---

## Phase 1: tex-mcp-web pull request

Work in a clone of `MiiKiyoshi/tex-mcp-web` with remote `fork` = `OR0T/tex-mcp-web`, branch `shared-pages` from `origin/main`. Test venv: `python3 -m venv .venv && .venv/bin/pip install -e ".[dev]"`. Run the full suite once on `origin/main` first and record the failures as the baseline.

### Task 1: Account of a connection

**Files:**
- Create: `tex_mcp_web/shared/accounts.py`
- Test: `tests/test_shared_accounts.py`

**Interfaces:**
- Produces:
  - `peer_uid(peer: tuple, proc_net: Path = Path("/proc/net")) -> int | None`: uid owning the socket whose local address equals the request's peer address (`request.transport.get_extra_info("peername")`); reads `tcp` for IPv4, `tcp6` for IPv6 and IPv4-mapped; None when not found.
  - `uid_of(name: str) -> int` (ValueError naming the account when unknown), `name_of(uid: int) -> str` (falls back to `str(uid)`).
  - `only_shared(owner: int, shared: Callable[[], frozenset[int] | None]) -> aiohttp middleware`: when `shared()` is None, passes everything and sets nothing; otherwise sets `request["account"]` (name) and `request["owner"]` (bool) for the owner and listed uids, else raises `HTTPForbidden` with text naming the owner and saying the page is shared only with the accounts the owner chose. The uid is looked up once per transport (cache keyed by `id(transport)`, dropped when the connection closes).
  - `is_owner(request) -> bool`: True when sharing is off or `request["owner"]`.

- [ ] **Step 1: Write failing tests** with a fake `proc_net` folder: `test_ipv4_peer_resolves_to_its_socket_uid` (line `0100007F:8A3C ... uid 1002` → 1002 for peer `("127.0.0.1", 0x8A3C)`), `test_ipv6_loopback_and_mapped_peers_resolve` (`::1` and `::ffff:127.0.0.1` in `tcp6`), `test_unknown_peer_is_none`, `test_real_connection_is_this_account` (open a real loopback connection, assert `os.getuid()`), and middleware tests with aiohttp's test client and `peer_uid` monkeypatched: owner → 200 with `request["owner"]`, listed → 200 with name, other → 403, None (not found) → 403, `shared()` None → 200 with no `account` key.
- [ ] **Step 2:** `.venv/bin/python -m pytest -n 0 tests/test_shared_accounts.py -v` → FAIL (module missing).
- [ ] **Step 3:** Implement `accounts.py` (Linux only; the hex address and port parsing follows `/proc/net/tcp`'s little-endian 32-bit words, IPv6 as four such words).
- [ ] **Step 4:** Same command → PASS.
- [ ] **Step 5:** Commit "The review page can tell which account a connection comes from".

### Task 2: `share` in the configuration

**Files:**
- Modify: `tex_mcp_web/config.py` (Config field, `from_dict`, `to_dict`, allowed keys)
- Test: `tests/test_config.py`

**Interfaces:**
- Consumes: `accounts.uid_of`.
- Produces: `Config.share: list[str] | None` (None = absent), `Config.shared_uids() -> frozenset[int] | None`.

- [ ] **Step 1: Failing tests:** `test_share_lists_accounts` (`share: [<this account>]` → `["<name>"]`, `shared_uids()` == `{os.getuid()}`), `test_share_absent_is_none`, `test_share_empty_list_is_kept` (`to_dict` writes `share: []`), `test_share_rejects_unknown_account` (ValueError naming it), `test_share_must_be_a_list_of_names` (mapping or number → ValueError), `test_share_needs_linux` (monkeypatch `sys.platform` to `"darwin"` → ValueError "sharing needs Linux").
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement; resolve uids at load so a reload re-resolves.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit.

### Task 3: The server answers only the owner and the shared accounts

**Files:**
- Modify: `tex_mcp_web/server.py` (`_build_app` middlewares; `_only_with_its_token` skips when `config.share` is not None; owner-only checks; WebSocket handler; config reload; new `GET /account`)
- Test: `tests/test_server.py`

**Interfaces:**
- Consumes: Task 1 `only_shared`, `is_owner`; Task 2 `Config.shared_uids()`.
- Produces: `GET /account` → `{"account": str | null, "owner": str, "owner_view": bool, "sharing": bool}`; a decorator or helper `self._owner_only(request)` raising 403 "Only <owner> can do this." used by every `/overleaf/*` handler, `POST /update` (wrap `self.update` routes through a sub-app or check in a middleware by path prefix), `POST /translation/model`, `POST /translations/again`, and Task 6's `/share` routes.

- [ ] **Step 1: Failing tests** (monkeypatch `accounts.peer_uid`): `test_without_share_any_account_is_answered`, `test_shared_account_reads_and_comments`, `test_unshared_account_gets_403_on_every_route` (`/`, `/ws`, `/comments`, `/pdf`), `test_teammate_saves_source_and_applies_a_suggestion`, `test_teammate_presses_call_agent`, `test_overleaf_and_update_are_owner_only` (teammate → 403 with "Only <owner>"), `test_page_token_not_asked_when_sharing`, `test_removing_an_account_closes_its_websocket` (rewrite config without the account → open `/ws` closes, next GET → 403), `test_owner_tools_still_work_with_share` (`/review-request`, `/wait-review`, `/comments` as owner uid).
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. Keep `only_its_own_pages` first, then `only_shared`, then the token middleware. On config reload, close every WebSocket whose `request["account"]` is no longer shared.
- [ ] **Step 4:** Run → PASS, then the full suite → baseline failures only.
- [ ] **Step 5:** Commit "A page shared with accounts on this machine answers them and no other".

### Task 4: Comments carry their writer's account

**Files:**
- Modify: `tex_mcp_web/comments.py` (`add`, `reply`, `edit_entry`, `delete_entry` take `name: str | None`), `tex_mcp_web/server.py` (comment handlers pass `request.get("account")`), `tex_mcp_web/mcp_server.py` (`read_comments` output names each human entry's writer)
- Test: `tests/test_comments.py`, `tests/test_server.py`, `tests/test_mcp_server.py`

**Interfaces:**
- Consumes: `request["account"]` from Task 1.
- Produces: human `ThreadEntry.name` = account name while sharing, None otherwise (Overleaf entries keep their Overleaf names; a local entry also stores `local: true` so the card can mark it apart).

- [ ] **Step 1: Failing tests:** `test_comment_by_teammate_names_them`, `test_reply_by_owner_names_owner_when_sharing`, `test_no_name_without_share` (unchanged JSON), `test_only_the_writer_edits_or_deletes_an_entry` (teammate editing owner's entry → 403), `test_read_comments_names_the_writers` (the agent's text shows `ghpark:` before the entry).
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit.

### Task 5: The press names who pressed, and the agent is told about teammates

**Files:**
- Modify: `tex_mcp_web/shared/calls.py` (`_handle_press` keeps `self.pressed_by = request.get("account")`), `tex_mcp_web/server.py` (`_review_line` appends `, pressed by <account>` when sharing and the presser is not the owner), the guide text the agent reads (`tex_mcp_web/agent/` file that explains Call agent)
- Test: `tests/test_server.py`, `tests/test_shared_waiter.py`

- [ ] **Step 1: Failing tests:** `test_press_line_names_a_teammate` (`[review] ... pressed by ghpark`), `test_press_line_unchanged_for_owner_and_without_share`.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement; guide text adds: comments may come from the owner and from teammates the owner shared the page with; answer each in its thread, addressed to its writer; follow a teammate's request as the owner's, under the owner's guideline and rules.
- [ ] **Step 4:** Run → PASS.
- [ ] **Step 5:** Commit.

### Task 6: The page: who I am, owner-only controls, and Settings → Share

**Files:**
- Create: `tex_mcp_web/static/shared/share.js`, `tex_mcp_web/static/shared/share.css`
- Modify: `tex_mcp_web/server.py` (`GET /share/accounts`, `POST /share`, both owner-only), `tex_mcp_web/static/index.html` (Share section in Settings), the page script that builds the comment panel (`search.me` returns the account while sharing, else the Overleaf name), `tex_mcp_web/static/shared/comment-card.js` (an entry with `local: true` shows its account with a mark, class `entry-account`)
- Test: `tests/test_server.py`, `tests/test_browser.py`

**Interfaces:**
- Produces: `GET /share/accounts` → `[{"name": str, "online": bool, "tools": bool, "shared": bool}]` for uids 1000–59999 with a home folder, owner excluded, sorted by name; `online` from `psutil.users()`, `tools` = any process of that uid whose comm is `labdeck` or whose cmdline runs `tex_mcp_web`/`html_mcp_web`. `POST /share {"accounts": [names]}` writes `share` into the config file (same writer as `tex-mcp-web config`) and returns the new list.

- [ ] **Step 1: Failing tests:** server: `test_share_accounts_lists_people_not_the_owner`, `test_post_share_writes_the_config_and_applies_at_once`, `test_share_routes_are_owner_only`. Browser: `test_teammate_sees_their_name_on_their_comment_and_from_me_finds_it`, `test_teammate_page_hides_overleaf_and_update_and_share`, `test_owner_ticks_an_account_in_share_and_it_is_saved`.
- [ ] **Step 2:** Run → FAIL.
- [ ] **Step 3:** Implement. Settings → Share lists each account with a check box, a "logged in" mark and a "uses labdeck or a review tool" mark; Save posts the ticked names. Account names only.
- [ ] **Step 4:** Run → PASS; full suite → baseline only.
- [ ] **Step 5:** Commit.

### Task 7: Init, docs, PR

**Files:**
- Modify: `tex_mcp_web/agent/init.md` (after the page token question: "Will others on this machine work on this paper with you? Which accounts?"; writes `share` via `tex-mcp-web config`), `docs/configuration.md` (`share` row), `docs/reviewing.md` (a "Working with others on this machine" section: share, names, who may do what, Call agent reaches the owner's agent), `README.md` (one line under More)

- [ ] **Step 1:** Write the docs (plain English, no em dashes, no bold labels).
- [ ] **Step 2:** Full suite → baseline only.
- [ ] **Step 3:** Commit, then ask the user before `git push fork shared-pages` and `gh pr create -R MiiKiyoshi/tex-mcp-web` (no Claude footer).

## Phase 2: html-mcp-web pull request

Starts after the maintainer has run `scripts/share_page.py` into html-mcp-web with Phase 1 merged (check `html_mcp_web/shared/MANIFEST.json` names a tex commit that contains `accounts.py`). Branch `shared-pages` from `origin/main` of the existing clone `~/github/html-mcp-web`.

### Task 8: html-mcp-web wiring

**Files:**
- Modify: `html_mcp_web/config.py` (`share`, as Task 2), `html_mcp_web/server.py` (middleware, `/account`, owner-only `POST /update`, `/share` routes, press line, WebSocket close on reload), `html_mcp_web/comments.py` (`ThreadEntry` gains `name` and `local`, as tex's; add/reply/edit pass the account), `html_mcp_web/mcp_server.py` (`read_comments` names writers; guide text), `html_mcp_web/static/index.html` and the page script (Share section, `search.me`), `html_mcp_web/agent/init.md`, `README.md`
- Test: `tests/test_config.py`, `tests/test_server.py`, `tests/test_comments.py`, `tests/test_mcp_server.py`, `tests/test_browser.py`

- [ ] **Step 1:** Port Tasks 2–7's tests to html (no Overleaf routes; owner-only = `POST /update` and `/share`), run → FAIL.
- [ ] **Step 2:** Implement, run → PASS, full suite → baseline only.
- [ ] **Step 3:** Commit; ask the user before push and PR.

## Phase 3: labdeck

Can be built now; it shows nothing until a tool answers for a teammate (Phase 1 released).

### Task 9: Review pages other accounts shared

**Files:**
- Modify: `server/src/reviews.rs` (`listening` returns `HashMap<inode, (port, uid)>` for all uids; `find` returns `(tool, port, owner_uid)`; for uids other than the user's, a tool counts as present when some process of that uid has a tool's `comm` (readable in `/proc/<pid>/stat`), and each loopback listening port of that uid is asked for the tool's summary; ports that do not answer as the tool, or answer 403, are dropped), `server/src/relay.rs` (relays to found ports of any owner), `Review` gains `owner: Option<String>` (None for the user's own)
- Modify: `web/src/reviews/Reviews.tsx` (a shared page shows "<owner>'s page, shared with you"; strings in `web/src/strings.ts`)
- Test: `server/tests/reviews.rs` (or the existing reviews test file; fake `proc_dir` with a second uid's listening socket and a stub tool answering 200 / 403), `web/e2e/reviews.spec.ts`

- [ ] **Step 1: Failing tests:** `another_accounts_shared_page_is_listed_with_its_owner`, `another_accounts_page_that_answers_403_is_left_out`, `a_port_of_another_account_that_is_no_tool_is_left_out`, `the_relay_reaches_a_shared_page`; e2e `a page shared with you names its owner`.
- [ ] **Step 2:** `cargo test` / `npx playwright test reviews` → FAIL.
- [ ] **Step 3:** Implement. Probes run with the existing `ASK_WAIT` and the existing cache (`Projects`), so other accounts' ports are not asked on every request.
- [ ] **Step 4:** `cargo test`, `cargo clippy --all-targets`, web `tsc`, vitest, Playwright reviews → PASS.
- [ ] **Step 5:** Commit (no Claude trailers); push only when the user asks.
