# Shared review pages: several accounts on one server comment on one project

## Why

Lab members log in to the same Linux server. A review page of tex-mcp-web or html-mcp-web
belongs to one account, the owner, whose Claude Code session listens for Call agent. Today the
page cannot tell who is looking at it: every comment is `human`, and with the page token on
(html-mcp-web PR #4, tex-mcp-web `page_token`) nobody but the owner gets in at all.

The owner wants teammates on the same server to comment on the owner's paper or slides, to see
who wrote each comment, and to press Call agent themselves. The owner's Claude does all the
work, because one agent keeps the context of the project; several agents editing the same
files would not know what the others decided and would collide.

## Goals

- The page knows which account each request comes from, without passwords or tokens.
- The owner names the accounts the page is shared with. Other accounts are refused.
- Every comment and reply records its writer's account, and the page shows it.
- Teammates may comment, reply, resolve, press Call agent, edit and save the source, and apply
  or reject suggestions (decided by the owner on 2026-12-11).
- Call agent always reaches the owner's listening session. The agent sees who wrote each
  comment and who pressed.
- labdeck lists the review pages other accounts shared with its user, and opens them.

## Non-goals

- No accounts or sign-in of the tools' own. The Linux account is the identity.
- No sharing across machines. Only accounts on the same server.
- No second agent per teammate. The agent lanes of `agents:` stay as they are.
- macOS and Windows keep today's behaviour.

## Anti-goals

- A teammate's action must never run with the teammate's Claude, or reach a session other than
  the owner's.
- An account not on the list must not read the page, its files or its comments.
- Nothing about the owner's Overleaf identity may be used by a teammate (see Permissions).

## How the page knows the account

A request to the page arrives on a loopback TCP connection. Linux lists every TCP socket in
`/proc/net/tcp` (IPv4) and `/proc/net/tcp6` (IPv6, also IPv4-mapped) with the uid that owns it.
The server takes the connection's peer address and port, finds the socket whose local address
is that peer, and reads its uid. Tested on this server: a test connection's socket reported the
connecting account's uid. `/proc` is mounted without `hidepid`.

Who opens the connection in each way of reaching the page:

| Way | Process that connects | uid seen |
|---|---|---|
| labdeck relay | the viewer's own labdeck (one per account) | viewer |
| `ssh -L` forward | the viewer's sshd session child | viewer |
| browser on the server | the viewer's browser | viewer |
| the owner's agent tools, waiter, headless Chrome | owner's processes | owner |

The lookup is done once per connection (cached by the transport) and on every WebSocket
upgrade. A connection whose socket cannot be found (another network namespace, such as a
container) is refused while sharing is on. root can connect as anyone; that is accepted.

## Configuration

A new key in `.tex-mcp-web.yaml` and `.html-mcp-web.yaml`:

```yaml
share: [ghpark, kms7273]
```

- Absent: today's behaviour, no account check.
- Present (an empty list included): on Linux, only the owner (the uid the server runs as) and
  the listed accounts are answered; others get 403. On other systems the key is refused with
  an error saying sharing needs Linux.
- Names are Linux account names, resolved to uids when the config loads and again on reload.
- `page_token` still works where `share` is absent. With both set, the account check decides
  and the token is not asked for, since a teammate cannot hold the owner's token file.
- `do tex init` and `do html init` ask whether to share the page and with whom, after the page
  token question.
- Pages show the account name only (decided by the owner on 2026-12-11). There are no
  shown names, and the GECOS field is not read.

### Choosing teammates

Account names such as `ghpark` or `kms7273` are what people type to log in, but an owner may
not remember a teammate's. The owner picks them in Settings, under **Share**, shown only to the
owner:

- every account on the server with a home folder (uid 1000 to 59999, 19 accounts here), with
  the ones logged in now and the ones running labdeck or a review tool marked, so a teammate
  who is at work right now is easy to find;
- a check box for each;
- Save writes `share` into the config, which applies at once.

Teammates are never added by default. A teammate's labdeck also shows a line "ghpark's page,
shared with you", so both sides can see the sharing.

## Comments

- Each human thread entry gains the writer's account name in the existing `name` field that
  tex-mcp-web already uses for Overleaf co-authors (`ThreadEntry.name`). The shared comment
  card already shows `entry.name ?? entry.author`, and search already knows `from:<name>`.
- The page is told the viewer's own account name, so `from:me` and "me" mean the viewer.
- Without `share`, entries carry no name, as today.
- A writer may edit only their own entries (`edit_entry` compares account names as well as
  `author`).
- Overleaf co-authors' names and local account names live in the same field. A local account
  name is shown with a mark that tells it from an Overleaf name (detail for the builder).

## Call agent

- Any shared account may press. The press goes to the owner's listener exactly as today.
- The waiter's `[review]` line names who pressed, for example `[review] 3 comments, pressed by
  ghpark`.
- `read_comments` gives each entry's writer. The guide text tells the agent: comments come
  from the owner and from teammates the owner shared the page with; answer each in its thread,
  addressed to its writer; a teammate's request is followed like the owner's, under the owner's
  guideline and rules.
- The owner's Claude usage pays for every press.

## Permissions

| Action | Owner | Teammate |
|---|---|---|
| Read the page, files, comments | yes | yes |
| Comment, reply, resolve, archive, Undo | yes | yes |
| Call agent | yes | yes |
| Save the source, apply or reject a suggestion | yes | yes |
| Files panel: upload, rename, move, delete | yes | yes (builder's call, same trust as saving the source) |
| Send to Overleaf, accept or reject Overleaf edits, the Overleaf cookie, Connect | yes | no |
| Settings that change the server (Overleaf sync, translation command), Update | yes | no |
| Share: who the page is shared with | yes | no |
| Browser-only settings (theme, text size, layout) | yes | yes, kept in their own browser |

Every write is done by the owner's server process, so files stay owned by the owner. The
server checks the role on each endpoint; the page hides what the viewer may not do.

## labdeck

- `reviews::find` today keeps only processes of the user's own uid. It also keeps review
  servers of other accounts, found the same way through `/proc` (readable without `hidepid`).
- labdeck asks each such server for its summary through its own connection, which the server
  sees as the labdeck user's account. A server that does not share with that account answers
  403 and is left out.
- The list shows the owner's account beside a shared page. Opening it uses the existing relay.

## Where the code goes

The comment panel, the waiter, listening and the server helpers are written in tex-mcp-web
and copied into html-mcp-web (`shared/`, `static/shared/`, checked by hash). So:

1. tex-mcp-web pull request: the account lookup (a new shared module, e.g.
   `shared/accounts.py`), `share` in the config, the middleware, names on entries, the viewer's
   name for the page, roles on endpoints, the waiter line, the guide text, init, docs, tests.
2. html-mcp-web pull request, once the maintainer has copied the shared files: html's own
   server, config, init and docs.
3. labdeck: the other accounts' review pages in the list.

## Approaches considered

- Account from the socket's uid (chosen). Nothing to leak, works through labdeck and SSH,
  Linux only.
- Per-teammate tokens, each opening its own link. Works everywhere, but tokens are copied
  around, a cookie reaches every port on localhost, and the server cannot prove which account
  holds a token.
- A name the viewer types into the page. No protection at all; anyone can type any name.

## Left to the builder

- How a local account name is marked apart from an Overleaf name on the card.
- The exact 403 text, and how labdeck words the owner beside a shared page.
- Test design, including a second test account or a faked `/proc/net/tcp`.
