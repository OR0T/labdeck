# Native editors in html-mcp-web: Word, Hangul and PowerPoint files edited in place

## Intent

The owner receives Word (`.docx`), Hangul (`.hwpx`, `.hwp`) and PowerPoint (`.pptx`) files and
must hand them back in their own format with their layout intact. PR 3 of the documents work
(spec `2026-12-15-html-mcp-documents-design.md`) made a received file into HTML the agent edits,
and wrote the changes back into the file. The owner now wants to edit these files himself the way
Word and Hangul edit them ("Word, 한글 수준의 편집"), PowerPoint too, on the same page where the
agent edits the same file, built on the best open-source editors, fast, stable and complete.

The owner delegated every design decision. The rulings are in "Calls", each with its reason and
what it costs if it is wrong. The owner reviews this design later.

## Goals

- A received docx, hwpx or hwp (phase 1) and pptx (phase 3) opens on the review page in an editor
  that draws and edits the file itself: pages as Word or Hangul lays them out, typing with Korean
  input, tables, fields, check boxes, formats, undo.
- The agent edits the same file through MCP tools at the same time, and the open editor shows its
  edits within a second.
- Every save, by the owner or the agent, keeps the bytes of everything the edit did not reach.
  Untouched zip entries stay byte-identical; inside a changed part only the changed elements move.
- Comments, Call agent and listen keep working on these artifacts (phase 1), with tracked changes
  and in-file comments in phase 2.
- Everything runs offline once installed: no CDN, no web fonts, no telemetry.

## Non-goals

- No new file formats beyond docx, hwpx, hwp (read) and pptx. No xlsx.
- No `.hwp` output. A received `.hwp` is converted to hwpx once, at import, as PR 3 does, and
  comes back as hwpx.
- No real-time collaboration between several people. One owner, one or more agents, one server.
- No editing of charts, OLE objects, equations or drawing shapes in phase 1. They stay in the
  file and show as the editor draws them.
- No conversion between formats (docx to hwpx or back).

## Anti-goals

- Never write a file the editors or the agent changed in a way the splicer cannot place. Such a
  save is refused with a message naming the block; the file on disk stays as it was.
- Never write an hwpx that fails python-hwpx's `validate_editor_open_safety`, or a docx that
  python-docx cannot reopen.
- Never load AGPL code, eigenpal Pro, `@docx-editor.dev/editor-api`, `docx-to-pdf`, telemetry or
  any package under the EigenPal Pro Evaluation Licence.
- Nothing here changes slides, reports, new documents or how PR 3's HTML-imported artifacts
  behave, unless the owner converts one.

## Constraints

- Upstream is MiiKiyoshi/html-mcp-web, worked on `main` only (`AGENTS.md`); PRs come from the OR0T
  fork's `main`, and we merge them ourselves after CI passes on Linux, macOS, Windows and Safari.
- html-mcp-web is a Python package installed by `git clone` and `pip install -e` (INSTALL.md); it
  needs Python 3.10+ and Chrome today.
- `html_mcp_web/shared/`, `html_mcp_web/static/shared/`, `tests/chrome.py` and the shared plugin
  hooks are copied from tex-mcp-web and hash-locked by their MANIFEST files; this work does not
  edit them.
- No raster fixtures outside `docs/` (`tests/test_repository_is_neutral.py`). Test files are
  generated in the tests.
- Picks, binding: rhwp (MIT) for hwp and hwpx; eigenpal `@docx-editor.dev/core` and `/react`
  (Apache-2.0) for docx; eigenpal `@pptx-editor.dev/core` and `/react` (Apache-2.0) for pptx;
  Pagus (MIT) for pptx chart previews. Exact versions pinned. Spike versions: `@rhwp/core` and
  `@rhwp/editor` 0.9.2 (rhwp commit `c200afa55c4a`), `@docx-editor.dev/core` and `/react` 2.46.0,
  `@pptx-editor.dev/core` and `/react` 0.9.1, `@pagus-kit/core` and `/renderer` 0.1.1.
- Node.js becomes a run-time requirement: the headless hosts run in Node, and eigenpal's packages
  declare `node: ^20.16.0 || >=22.3.0`.

## Approaches

The spike (`~/.cache/editor-spike/REPORT.md`, 2026-12-20) measured each candidate by editing one
word and comparing the saved file with the received one.

1. **Keep PR 3's HTML path and add a better HTML editor.** Cheap, but the page would still draw
   HTML, not the file: no Word or Hangul pagination, no faithful tables, fields or numbering.
   Rejected: the owner asked for Word and Hangul level editing.
2. **Let the editors write the file.** Every pick re-serialises: rhwp renumbers every `hp:p` id,
   drops lineseg caches, `fieldBegin@zorder` and `paraPr@textDir`, and splits runs around
   controls (1,814 changed lines for one word on the 23-page sample); eigenpal rewrites every part
   and drops `xml:space` on runs (8,846 changed lines on the same sample in docx). Rejected by the
   byte rule.
3. **Editors render and edit; html-mcp's splicer writes.** The editor's output is compared with
   what the same editor writes for the file before the edit, and only the elements that differ are
   spliced into the file's own bytes. Chosen.

For approach 3 the plan spike (2026-12-20, prototype on PR 3's `PartEdit`) compared two ways of
finding what changed:

| Pair | Editor output against the received file | Two trees: received and editor output, with an ignore list | Three trees (below) |
|---|---|---|---|
| rhwp studio, typed 한글 (hangul sample) | 119 lines in 3 parts, 2 parts added | 29 lines | 7 lines, one paragraph |
| rhwp studio, typed then undone | 117 lines in 3 parts, 2 parts added | not run | 0 lines |
| eigenpal React, typed (word sample) | 123 lines in 9 parts | 2 lines | 2 lines |
| eigenpal headless, one word (hard docx) | 8,846 lines in 9 parts | 8 lines (two `<w:t>` emptied) | 2 lines (no-edit output from the React editor) |
| rhwp headless, one word (hard hwpx) | 1,814 lines in 3 parts | 8 lines (a run split, a table height) | not run (no same-host no-edit output) |
| rhwp headless, the seven PR 3 edits (hangul sample: two texts, a cell, a 누름틀, a new row, a bold word) | 182 lines in `section0.xml` | 107 lines | 112 lines, 4 elements written whole |

Lines are counted as the spike's `diffzip.py` counts them, the XML split at `><`; the splice
columns count `section0.xml` or `document.xml` alone, every other part keeping its bytes.

An ignore list against the received file must name every serialiser habit and still lets some
through. Comparing the editor with itself does not: whatever the editor changes on every save is
in both of its outputs and cancels out. The typing and one-word pairs collapse to the edit. The
seven-edit batch did not in the prototype, which had neither the item-level paragraph rebuild nor
the edit classes below: it wrote the 누름틀 paragraph whole (losing `zorder`), the table whole
(rhwp's width of 3,000 and renumbered cell paragraph ids) and the rows' paragraphs. PR 3's
splicer writes the same seven edits as 6 blocks; that is the bar for this design.

## Design

### The three-tree splice

Every write to a file goes through one function, `splice(O, N0, N1)`:

- `O` is the file on disk, the source of truth.
- `N0` is what the same editor writes for `O` before the edit: its export right after loading, or
  its previous save.
- `N1` is what it writes after the edit.

Per zip part: a part whose `N0` and `N1` bytes are equal keeps `O`'s bytes. Otherwise the three
trees are walked together. Where `N0` and `N1` are equal (canonically, below), `O`'s element and
its bytes stay. Where they differ, the walk descends while the three trees keep the same shape
(same child tags in the same order) and writes at the smallest element that differs:

- An attribute is merged three ways: `O`'s value where `N0` and `N1` agree, else `N1`'s.
  rhwp dropping `zorder` (absent in both `N0` and `N1`) keeps `O`'s `zorder`.
- Children are aligned between `N0` and `N1` by canonical form; inserted children are copied from
  `N1`, deleted ones removed from `O`, paired ones walked.
- A paragraph is compared as its flattened item sequence (canonical form, below), not as its
  runs. When `O`, `N0` and `N1` have the same items where they did not change, the paragraph is
  rebuilt from `O`'s own elements: unchanged items keep `O`'s element and bytes, changed items are
  merged three ways down to their attributes, new items are copied from `N1`, and an item whose
  character shape changed, or a new one, goes into `O`'s run of that shape beside it or a new run
  split from it. rhwp regrouping the runs around a 누름틀 therefore keeps `O`'s `zorder`, `id` and
  run bytes everywhere but at the typed text.
- Only where `O` and `N0` differ in items too (the editor dropped or added an item on its own) is
  the paragraph written whole from `N1`, with the ids the editor renumbers (`hp:p@id`,
  `w14:paraId`, `w14:textId`) restored from `O` at the same paths and new ids made unique within
  the part.
- The edited tree is written by PR 3's `PartEdit` (`received/splice.py`), which moves only the
  changed elements' bytes and checks the result against the tree as canonical XML.

Canonical form for comparison ignores what no reader sees: in docx `w14:paraId`, `w14:textId`,
`w:rsid*`, `xml:space` on a `w:t` whose text has no edge space; in hwpx `hp:p@id` and
`hp:linesegarray`. It also treats a Hangul paragraph's runs as one sequence of
(character shape, item) pairs, so rhwp moving a control into a run of its own is no change, and
it ignores a run's character shape for items that draw no text (`hp:secPr`, and `hp:ctrl` except
`autoNum`, `footNote` and `endNote`, which are drawn in their run's shape). A blank line is an item
of its own: an empty `hp:run` equals a run holding an empty `hp:t` of the same shape, and a different
shape is an edit. Adjacent `hp:t` are joined only when their attributes are equal.

The same function serves four callers, which pass different trees:

| Caller | O | N0 | N1 | Mode |
|---|---|---|---|---|
| Owner's save from an editor | file at the editor's base revision | editor's previous output | editor's new output | editor |
| Agent batch | file now | host's export before the batch | host's export after it | editor |
| Undo of an agent batch | file now | file right after the batch | file right before it | file |
| A late save rebased (below) | file now | file at the editor's base | that save spliced onto its base | file |

In file mode all three are html-mcp's own files, so `O` differing from `N0` at a place `N0` to
`N1` changes is a conflict, and the splice refuses naming the block. In editor mode `O` always
differs from `N0` by the editor's habits, so it checks shapes, not equality.

A written element that is canonically equal to the element at the same path in the received
file (the pristine copy) is written with the received bytes. Typing a word and undoing it,
even across a save, gives the received bytes back.

### What the splicer accepts

Each change found between `N0` and `N1` falls in one class:

| Class | Examples | What is written |
|---|---|---|
| Copied | run text, run splits and run formats, paragraph format references, new and deleted paragraphs, cell text, new and deleted rows, field results, content-control values, header and footer paragraphs | `N1`'s elements at the smallest place, attributes merged three ways |
| Rewritten | a docx check box (eigenpal writes a checked box as `w:sym`); a Hangul check box (rhwp has no check-box call); a Hangul table that gained or lost rows (rhwp recomputes `hp:sz` width from the cells: 42,520 became 3,000 in the spike) | The state in `O`'s own form, by PR 3's writers (`docx_patch` check box, `hp:checkBtn@value`); `hp:tbl@rowCnt` and `hp:sz@height` from `N1`, `hp:sz@width` from `O` |
| Referenced | a new character shape, paragraph shape, border fill, numbering, style, relationship, media part, content type | Appended to `O`'s table or package (below) |
| Refused | anything else: section settings, drawings, charts, OLE objects, equations, page setup, a changed existing style or shape definition | Nothing; the save is refused |

A refusal names the class and the block ("the editor changed the section settings of paragraph
1, '지역혁신 연구사업…', which html-mcp cannot write into the file yet; nothing was saved"). The
page shows it with Undo last change and Reload file.

Phase 2 adds tracked changes and in-file comments to Copied and Referenced. Phase 3 adds pptx.

### Reference tables and the package

- hwpx `Contents/header.xml`: rhwp rewrites every `hh:charPr` (`shadeColor` none became
  `#FFFFFFFF`) and reuses an existing id when a look matches (the spike's bold run took
  `charPrIDRef="1"`). An `N1` id that `N0` also has keeps `O`'s entry. An id new in `N1` is
  appended to `O` as a copy of the `O` entry the run used before, with only the properties that
  differ set, as PR 3's patcher does, under the next free id and `itemCnt` raised; the grafted
  references are rewritten to that id. An existing entry that changed from `N0` to `N1` is refused.
- docx `styles.xml`, `numbering.xml`: new `w:style`, `w:abstractNum`, `w:num` appended with ids
  remapped when they clash; changed existing ones refused.
- docx relationships and `[Content_Types].xml`: new relationships appended with the next free
  `rId` (references in grafted elements rewritten), new overrides and defaults appended. New parts
  (`media/…`, later `comments.xml`) are added as new zip entries after the received ones.
- After the splice every reference in a written element must resolve in the written package
  (`charPrIDRef`, `paraPrIDRef`, `borderFillIDRef`, `r:id`, `r:embed`, `w:numId`, `w:rStyle`,
  `w:pStyle`), or the save is refused.
- The package is written as PR 3's export writes it (`keep_zip_info`), checked by
  `project_byte_splice` to have kept every untouched part's payload, and then by
  `validate_editor_open_safety` (hwpx) or python-docx's reopen (docx).

### The artifact

A received file imported after phase 1 becomes a native document artifact. Its folder holds:

- `received.<ext>`: the received file, never written (PR 3's record and its sha256 still guard it).
- `document.<ext>`: the working file, the source of truth, written only by the splicer, atomically.
- `content.html`: a projection of `document.<ext>`, made by PR 3's importer. It is the Read view
  and the text comments anchor to. Nobody edits it; the source pane shows it read-only. Writing it
  makes the server build the page, so it is not on the save path: it is made again 30 s after the
  last revision, and at once when the Read view opens, a comment is made or Call agent is pressed.
- `received.json` gains `mode: "native"`.

Revisions are numbered. Each write appends to `.html-mcp-web/revisions/<alias>/log.jsonl`
(revision, time, who: `owner`, `agent` or `disk`, the batch id, the changed blocks) and keeps the
file's bytes as `<revision>.<ext>`. The last 100 revisions are kept, or fewer when they pass 500
MB, never the first.

An artifact PR 3 imported as HTML keeps working as it does. Its ⋯ menu offers Edit as file,
which writes its pending HTML edits into the file with PR 3's export, makes that `document.<ext>`
and switches it to native. There is no way back.

Export DOCX or HWPX of a native artifact downloads `document.<ext>` as it is.

A change to `document.<ext>` the server did not make (the owner copied a file over it) is taken as
a revision by `disk` if it opens and passes the checks, and otherwise reported on the page and
left for the owner, with the last good revision still served.

### The editors on the page

Each editor runs in an iframe served by the review server under `/_editors/`, from the installed
editors bundle (below). The page talks to it by `postMessage` with one protocol for both:

- page to editor: `load {bytes, revision, name}`, `flush` (answer with the bytes now), `lock` and
  `unlock` (read only while the agent edits), `find {quote, prefix, suffix, block}` (select and
  show it), `highlight {blocks}` (mark what an agent batch changed), `view {block, offset}`;
- editor to page: `ready`, `loaded {revision, baseline}` (its export right after load),
  `dirty`, `save {bytes, base}`, `selection {quote, prefix, suffix, block}`, `failed {message}`.

The hwp editor is rhwp-studio built from rhwp's source at the commit of `@rhwp/core` 0.9.2 with
`RHWP_DISABLE_EXTERNAL_WEBFONTS=1`, embedded through `@rhwp/editor` with `studioUrl` pointing at
`/_editors/hwp/studio/`. The docx editor is a small app around `@docx-editor.dev/react` with the
fonts from `@docx-editor.dev/fonts` and the CJK package, and `googleFonts` off.

Saving: the editor saves 1.5 s after the last input, when the page is hidden or loses focus, on
Ctrl+S, and when the server asks for a flush. A save sends `N1` and its base revision; `N0` is the
editor's previous output, which the server keeps by hash for the session, and asks for once when
it has lost it. The bar above the editor says Saved, Saving, or why not.

The artifact tab gets an Edit | Read switch. Edit is the native editor; Read is the projection,
read only, light, and the view a device falls back to. Desktop opens in Edit. A touch device
opens in Read and loads the editor on the first tap on Edit. Before loading an editor the page
writes a marker to `sessionStorage` and clears it once the editor is ready; a page that starts
with the marker set (iPad Safari killed the tab while the WebAssembly loaded) opens in Read and
says why.

### The agent

Two MCP tools, backed by headless hosts in a Node child process:

- `read_document(artifact, find?, blocks?)` returns the revision and the document as numbered
  blocks in a compact markup: `b12 ¶ [Heading 1] 서론`, runs with `**bold**` and `*italic*`,
  tables as `t3` with cells `t3.r2.c1`, fields `{field 성명: 홍길동}`, check boxes
  `{checkbox 동의: off}`, locked objects `{picture}`, `{chart}`. `find` returns only blocks holding
  the text, `blocks` a range.
- `edit_document(artifact, revision, ops)` applies a batch of operations, all or nothing, fenced by
  the revision `read_document` gave. Operations: `replace_text {block, find, with, nth}`,
  `set_text {block, text}`, `insert_paragraph {after, text}`, `delete_block {block}`,
  `set_cell {cell, text}`, `insert_row {table, after, cells}`, `delete_row {table, row}`,
  `set_field {name, value}`, `set_checkbox {name, checked}`, `format {block, find, bold, italic,
  underline, color, size}`. It returns the new revision and what changed, or the refusal.

Block refs are made by one walker in the Node host from the file at that revision, so read and
edit agree on them. A batch holds at most 200 operations and runs at most 60 s.

The host job opens the file, exports `N0`, applies the operations, exports `N1`, and the server
splices them. One job runs at a time per server, like PR 3's worker (`received/worker.py`); the
Python side of the splice runs in that worker too, since the hwpx check takes up to 3.5 GiB on
large files.

With an editor open, an agent batch runs as: the server asks the editor to flush and lock; the
editor saves its pending edits and turns read only (3 s at most, then the server goes on); the
batch runs; the server writes the revision and tells the page; the editor reloads the file,
keeps the view at the same block, highlights what changed for a few seconds, and unlocks. A bar
under the editor lists the batch ("Agent changed 3 paragraphs and filled 1 field") with Undo.

`guide()` for a native artifact names the edit tools and a short guideline,
`templates/NATIVE.md`. `layout()` declines native artifacts (their layout is the file's).
`image()` renders native pages in headless Chrome with the editor's view mode. The plugin hook
that gates edits also refuses direct writes to `document.*` and `received.*`.

### Undo, conflicts and versions

- The owner's undo within a session is the editor's own (Ctrl+Z). Saves do not clear it.
- An agent batch is undone from its bar or from Versions by the file-mode splice that takes the
  batch back; places changed since are refused by name.
- A save whose base is older than the file (an iPad tab asleep during a batch) is rebased: its
  changes are spliced onto its base, then that result onto the current file in file mode. Disjoint
  changes go in; a conflict refuses the save, keeps the editor's bytes in
  `.html-mcp-web/conflicts/<alias>-<time>.<ext>`, and the page offers them for download and
  reloads the file.
- Versions in the ⋯ menu lists revisions; Restore writes an old revision's bytes as a new one.

### Comments

Phase 1 uses the comments that exist. A selection in the editor becomes the text anchor
(`comments.TextAnchor`) of the same words in the projection: quote, prefix and suffix from the
editor, the DOM position found in the projection by the block and the quote. Opening a comment
asks the editor to `find` its quote. No new anchor kind, so `static/shared/` does not change.
Call agent and listen work unchanged; the agent reads the thread and finds the words with
`read_document(find=…)`.

Phase 2 adds a `native` anchor kind (block ref, offsets, quote) through tex-mcp-web's shared
comment code, so a thread follows its words through edits by ref rather than by quote. It also shows the file's own comments and tracked changes, lets the agent propose tracked
changes in docx (`proposeReplacement` as author "Agent"), gives the owner Accept and Reject in a
review panel of ours, and writes threads into the file as comments on request.

### The editors bundle

The built editors (rhwp-studio dist about 47 MB with `rhwp_bg.wasm` 28 MB, the docx app about
7 MB, harfbuzz, CJK fonts about 16.5 MB, the Node hosts) are not in git. A workflow,
`.github/workflows/editors.yml`, builds them from `editors/` (package.json and lockfile with
exact versions, the rhwp commit, the build scripts) into one `html-mcp-web-editors-<n>.tar.gz`
and uploads it to a release `editors-<n>` of the upstream repository. `html_mcp_web/native/
editors.json` names the release, its URL and its sha256. The server and
`html-mcp-web editors fetch` download it once into the user's cache
(`$XDG_CACHE_HOME/html-mcp-web/editors/<sha256>/`, `~/Library/Caches/…` on macOS,
`%LOCALAPPDATA%\html-mcp-web\editors\…` on Windows), check the sha256 and unpack it. Without it,
or without Node, native artifacts open in Read only, and the page says what to run.

A bump: the asset is built (by the workflow, or by `editors/build.mjs` and `pack.mjs` on the
builder's machine for the first one, before the workflow is on upstream's `main`), uploaded as
`editors-<n+1>` with `gh release create --repo MiiKiyoshi/html-mcp-web` by the OR0T account, which
holds write access since we merge, and the PR commits its sha256. CI then tests the asset users
will download, not a rebuild. Should upstream refuse the release, it goes on the OR0T fork's
releases and `editors.json` names that URL.

## Phases

1. **Hangul and Word files edited in place**, as two PRs that each ship alone:
   1a. the three-tree splicer, the editors bundle, the Node hosts, native artifacts, revisions and
   the agent tools (the page shows the Read view);
   1b. the editors on the page, saving, live agent edits, comments from the editor, Versions.
2. **Review**: in-file comments and tracked changes shown and edited, agent proposals as tracked
   changes, our review panel.
3. **PowerPoint**: pptx native slides artifacts on `@pptx-editor.dev`, chart previews by Pagus,
   pptx in the splicer, agent tools for slides.

## Testing

- Splicer unit tests on hand-written trees, and round trips through the real hosts on files the
  tests write with `tests/received.py`, measured as the spike measured: parts same and changed,
  changed lines, changed blocks. Bars for one word: one part changed, at most one block.
- Every host operation on hwpx and docx: the result reopens, passes the format's check, and
  changes only the blocks the operation names.
- Browser tests in the repository's Selenium harness on Chrome (Linux, macOS, Windows) and Safari
  (macOS): load, type, save, reload on an agent batch, comment from a selection. Korean input
  through CDP `Input.imeSetComposition` in Chrome.
- Builder checks outside CI with Playwright: WebKit with iPad emulation and touch, memory of a
  23-page hwpx in WebKit.
- The owner checks, once per phase, in one list: the phase's sample outputs in Hangul and Word on
  his Mac, and editing on his iPad in Safari.

## Calls

Each ruling, why, and what it costs if it is wrong.

1. **Three-tree splice for every write, with paragraphs rebuilt item by item.** The typing and
   one-word pairs collapse to the edit (table above); an ignore list against the received file
   does not. The seven-edit batch needs the item-level rebuild and the edit classes to reach PR 3's
   6 blocks; a test holds it to that. If wrong (an editor that writes the same
   element differently in two saves), those saves write more than the edit, still canonically
   right; the round-trip bars in CI catch it.
2. **Edit classes: copy, rewrite, reference, refuse.** Copying the editor verbatim imports its
   defects (table width, `w:sym` check boxes). If the refuse class is too wide, owners meet
   refusals for edits they expect to work; each is one rule to add.
3. **The file is the truth; `received.*` stays pristine; `document.*` is written; `content.html`
   is a projection.** PR 3's record and sha256 check keep their meaning, the pristine file is the
   undo base, and the Read view and comments reuse PR 3's importer. Cost: one extra copy of each
   file.
4. **New imports are native; PR 3 artifacts stay HTML until the owner converts them, one way.**
   No artifact changes behaviour by itself. Cost: two paths kept for received files.
5. **Bundle as a sha256-pinned release asset, fetched once into the user's cache.** Committing
   47 MB-plus build output grows every clone by that at each bump; building at install needs a
   sparse clone of rhwp's 12 GB repository and 5 minutes of Vite. Cost: a first install needs the
   network once, and a bump needs a release upload before its PR.
6. **Node 20.16+ at run time**, found on PATH or named as `node:` in the config. Required by the
   binding and eigenpal's engines. Without it, Read only. Cost: one more thing INSTALL.md checks
   and offers.
7. **Live agent edits by flush, lock and reload, for both editors.** rhwp's live command
   (`applyTextCommand` v1) covers only plain body paragraphs, and eigenpal's live handles are
   names per host, so replaying a batch in the editor would drift from the file. Cost: the owner's
   in-session undo history restarts after each agent batch; agent batches have their own Undo.
8. **Autosave 1.5 s after the last input, with base-revision fencing and rebase of late saves.**
   Word and Hangul users expect nothing to be lost. Cost: more writes; each is a splice of one
   paragraph.
9. **Edit and Read views; touch devices start in Read; a crash marker falls back to Read.** iPad
   memory for a 28 MB WebAssembly module is unmeasured on a device. Cost: one tap on iPad.
10. **Phase 1 comments reuse text anchors on the projection; anchors on the editors' handles come
    in phase 2.** This departs from the brief, which anchors threads to the editors' handles. A new
    anchor kind needs `static/shared/` changes, which come from tex-mcp-web, and would hold phase 1
    back. The editors' block refs are used to show a comment (`locate`), not to store it. Cost: an
    anchor follows its quote, so two identical sentences can swap; phase 2 adds a `native` anchor
    kind (block ref, offsets, quote) through tex-mcp-web's shared comment code.
11. **Two agent tools, block refs from one Node walker, batches all or nothing.** Fewer tools keep
    the agent's guide short; refs must agree between read and edit. Cost: an op the tools lack
    waits for a release.
12. **Hangul check boxes and both formats' rewritten classes go through PR 3's writers.** rhwp has
    no check-box call; eigenpal's `w:sym` is not the form the file used. Cost: two code paths for
    check boxes.
13. **`.hwp` converted at import by python-hwpx with the owner's confirmation, as PR 3 does.**
    That path has a loss report and is tested; rhwp's own conversion was not compared. Cost: if
    rhwp converts better, imports of `.hwp` lose more than they must; switching is one function.
14. **Validation on every write.** Never writing a file Hangul or Word refuses outweighs the time
    (bounded by PR 3's cost test). Cost: saves of large hwpx files take seconds, not
    milliseconds; autosave runs them in the worker, off the page.
15. **Fonts: only what the picked packages ship under OFL, Apache or MIT, plus the system's.** No
    web fonts. Cost: pagination can differ from Hangul or Word where the file names a font
    neither ships; the owner's checks show how much.
16. **Each editor in a same-origin iframe under `/_editors/`, one postMessage protocol.** Keeps
    React and rhwp's styles away from the review page's vanilla code, and lets both editors be
    swapped. Cost: a page and two frames to keep in step.
17. **rhwp-studio built from source at the commit that matches `@rhwp/core` 0.9.2** in the bundle
    workflow. The npm package ships no studio, and its default `studioUrl` is rhwp's own site.
18. **CI uses the existing Selenium harness; Playwright stays a builder tool.** The four CI jobs
    already run Chrome and Safari through Selenium, and CDP reaches Chrome's IME from Selenium.
    Cost: iPad emulation and touch are checked by the builder per phase, not per commit.
19. **Revisions kept: the last 100, at most 500 MB per artifact, never the first.** Enough to undo
    a day's agent batches. Cost: disk.
20. **Phase 1 as two PRs, 1a server and 1b page.** Each is reviewable and useful alone: after 1a
    the agent edits files with full fidelity. Cost: the owner edits by hand only after 1b.
21. **Telemetry and network.** No telemetry package is installed; a browser test fails on any
    request the editors make outside the review server. eigenpal's evaluation-licence packages are
    absent from the lockfile, checked by a test.
22. **eigenpal licence drift.** If a later version moves the Apache automation protocol into Pro,
    we stay on the last Apache version and the splicer keeps us independent of its serializer.

## Left to the builder

- The exact look of the save bar, the refusal bar, the agent batch bar and the Edit | Read switch,
  within the page's existing styles.
- The bundle's internal layout and build scripts, within the pins.
- How the Node walker names blocks inside text boxes and footnotes, within the `b`, `t`, `r`, `c`
  scheme.
- The mapping of each agent operation to host calls where the probe (plan Task 0) finds more than
  one way.
