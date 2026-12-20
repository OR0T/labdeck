# Native editors in html-mcp-web Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A received Word or Hangul file opens on the review page in rhwp or eigenpal's editor, the owner and the agent edit the same file, and every save writes only the changed elements into the file's own bytes (phase 1); review tools (phase 2) and PowerPoint (phase 3) follow.

**Architecture:** One splice function takes three trees (the file on disk, the editor's output before the edit, its output after) and writes, through PR 3's `PartEdit`, only the smallest elements that differ between the two outputs, with per-format rules for what may be copied, rewritten, referenced or must be refused. Editors run in same-origin iframes served from a sha256-pinned bundle fetched once; agent edits run on the same editors' headless hosts in a Node child process; a per-artifact coordinator orders editor saves and agent batches by revision, and reloads the open editor after each batch.

**Tech Stack:** Python 3.10+, lxml, python-hwpx 7.3.2, python-docx (reopen check), aiohttp, Node 20.16+, `@rhwp/core` and `@rhwp/editor` 0.9.2 with rhwp-studio built from rhwp `c200afa55c4a` (confirm it is the 0.9.2 commit in Task 0), `@docx-editor.dev/core` and `/react` 2.46.0, esbuild and Vite for the bundle, the repository's Selenium harness (Chrome, Safari), Playwright as a builder tool only.

**Spec:** `/home/users/orot/github/labdeck/docs/superpowers/specs/2026-12-20-html-mcp-native-editors-design.md`. Read it whole before Task 0, the "Calls" section most of all. The spike behind it: `/home/users/orot/.cache/editor-spike/REPORT.md` and its `gen/` scripts (`diffzip.py`, `blockdiff.py`, `rhwp_edits.mjs`, `eigen_edits.mjs`), which the tests port.

## Global Constraints

- Repository `/home/users/orot/github/html-mcp-web`; `origin` = MiiKiyoshi/html-mcp-web, `fork` = OR0T/html-mcp-web. Work on local `main`, no task branches (`AGENTS.md`). Start from `f71c977` or later. PRs go from the fork's `main`; we merge them ourselves once CI passes on every job (Linux, macOS, Windows, Safari).
- Commit with `git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "<message>"`. No Co-authored-by, no Claude lines, in commits or PRs. A message says in one sentence what now holds.
- Stage files by name; never `git add -A`, `git add .` or `git commit -a`. Never touch the untracked `*.pre-gemini-model-20261029` files, `html_mcp_web/shared/`, `html_mcp_web/static/shared/`, `tests/chrome.py`, the shared files in `plugin/hooks/`, `~/.local/share/html-mcp-web`, `~/.local/bin`, `~/.claude`, or ports 7380, 8770, 21003. No `pkill` or `killall`; stop only processes you started, by pid.
- Pins are exact (no `^`, no `~`) in `editors/package.json`, with `package-lock.json` committed. Never install `@docx-editor.dev/editor-api`, `@docx-editor.dev/pro`, `docx-to-pdf`, any `*telemetry*` package, SuperDoc, PPTist, or anything AGPL.
- Byte rule (spec Goals): untouched zip entries keep their exact bytes and ZipInfo; in a changed part only changed elements move; a save with no change returns the file's bytes unchanged.
- Fail closed (spec Anti-goals): a change the splicer cannot place raises `ReceivedFileError` naming the block by its ref and the first 40 characters of its text; nothing is written.
- Every written hwpx passes `hwpx.validate_editor_open_safety` (no new blocking errors, `reopen_ok`), every written docx reopens in `docx.Document`, as `received/export.py` checks today.
- Offline: no request leaves the review server at run time; no web fonts (`RHWP_DISABLE_EXTERNAL_WEBFONTS=1`, eigenpal without `googleFonts()`).
- Slides, reports, new documents and PR 3 HTML-imported artifacts behave exactly as before. `received/docx_patch.py`, `hwpx_patch.py`, `diff.py` and `markup.py` change only where a task names an extraction.
- No raster fixtures outside `docs/`. Received test files come from `tests/received.py` (`word_docx`, `hangul_hwpx`); the spike's `make_samples.py` shapes for the hard file are ported into `tests/received.py` as `hard_docx()` and `hard_hwpx()` in Task 1.
- Tests needing the editors bundle and Node are marked `needs_editors` from `tests/native.py` (Task 5; skip locally when absent, raise in CI). Browser tests keep `needs_browser` from `tests/html_chrome.py`.
- Run one test with `.venv/bin/python -m pytest -n 0 <path>::<name> -v`; the suite with `.venv/bin/python -m pytest -q`. Record baseline failures in Task 0 and compare against them.
- Prose in docs, UI strings and messages has no em or en dashes.

## Review Focus

- A paragraph holding a field, a footnote mark or a bookmark that the owner types into: rhwp rewrites the paragraph's runs, so `O` and `N0` differ in shape there. The splice writes that paragraph whole from `N1` with `O`'s `hp:p@id` and the `fieldBegin@zorder` that `N0` and `N1` both lack, and the neighbours keep their bytes (Task 2, `test_a_typed_field_paragraph_keeps_its_ids_and_dropped_attributes`).
- A save that arrives after an agent batch it did not see (an iPad tab woken from sleep): disjoint changes are rebased onto the new file; the same paragraph changed by both refuses, keeps a conflict copy, and the file stays as the agent left it (Task 8, `test_a_late_save_is_rebased_or_kept_as_a_conflict`).
- The owner types a word, the autosave writes it, then Ctrl+Z and autosave again: the file returns to the received bytes, not to the editor's serialisation of them (Task 2, `test_an_undone_edit_writes_the_received_bytes_back`).
- A new bold run in Hangul whose look the header lacks, typed twice in two saves: one `hh:charPr` is appended with the next id, the second save reuses it, and `itemCnt` counts it once (Task 3, `test_a_new_char_shape_is_appended_once`).
- Korean typed by IME into a table cell, then an agent batch that edits the same table's other cell while the editor is open: the flush writes the typed text before the batch, the reload shows both, and the cell's row keeps its `hp:sz@width` (Task 11 browser test `test_typing_in_a_cell_survives_an_agent_batch_on_the_table`).

---

## Phase 1a: splicer, bundle, hosts, native artifacts, agent tools

### Task 0: Pin, probe and baseline

Fixes every external name the later tasks use. Nothing in `html_mcp_web/` changes.

**Files:**
- Create: `editors/package.json`, `editors/package-lock.json`, `editors/rhwp.json` (`{"repo": "https://github.com/edwardkim/rhwp", "commit": "<40 hex>", "core": "0.9.2"}`), `editors/checks/probe.mjs`, `editors/checks/samples.mjs` (writes the probe's inputs from `tests/received.py` through a small Python call), `editors/.gitignore` (`node_modules/`, `dist/`, `out/`)
- Modify: `.gitignore` (`/editors/node_modules`, `/editors/dist`)

**Interfaces:**
- Produces: `editors/package.json` dependencies, exact: `@rhwp/core` 0.9.2, `@rhwp/editor` 0.9.2, `@docx-editor.dev/core` 2.46.0, `@docx-editor.dev/react` 2.46.0, `@docx-editor.dev/fonts` and the CJK fonts package at the version 2.46.0's peer range names (record the exact name and version the lockfile resolves), `react` and `react-dom` at the versions `/react` declares; devDependencies `esbuild`, `vite`, `@vitejs/plugin-react`, `playwright` (builder checks only). `"engines": {"node": "^20.16.0 || >=22.3.0"}`.
- Produces: `editors/checks/probe.mjs`, run as `node editors/checks/probe.mjs <out-dir>`, exiting 0 only when every assertion below holds, and writing `<out-dir>/probe.json` with what it found. Later tasks cite its keys.

- [ ] **Step 1: Baseline.** `cd /home/users/orot/github/html-mcp-web && git fetch origin && git merge --ff-only origin/main && .venv/bin/python -m pytest -q -rf 2>&1 | grep -E "^FAILED|^ERROR| passed| failed" > /home/users/orot/.cache/native-baseline.txt`. Keep the file for every later comparison.
- [ ] **Step 2: Install the pins** under `editors/` with `npm ci` after writing package.json and resolving the lock with `npm install --ignore-scripts`. `npm ls --all | grep -Ei "editor-api|/pro|docx-to-pdf|telemetry|superdoc|pptist"` prints nothing.
- [ ] **Step 3: Write `probe.mjs`** asserting, on the hangul and word samples `samples.mjs` writes (the PR 3 sample shapes) and on `hard_hwpx`/`hard_docx`:
  - rhwp (`HwpDocument`, with `globalThis.measureTextWidth` set as `gen/rhwp_roundtrip.mjs` sets it): `exportHwpx()` called twice on an unedited document gives byte-equal `Contents/section0.xml` and `Contents/header.xml` (record whether `Preview/PrvImage.png` differs); `insertParagraph(sec, i)` inserts before or after paragraph `i` (record `probe.hwp.insertParagraph`); `deleteParagraph`, `insertTableRow(sec, parentPara, controlIdx, row, below)`, `deleteTableRow`, `insertTextInCellByPath`, `deleteTextInCellByPath`, `getTextInCellByPath` work on the sample's table, recording the `path_json` shape; `applyCharFormat` with `{"bold": true}`, `{"italic": true}`, `{"underline": true}` and the colour and size keys rhwp accepts (record the key names); `setFieldValueByName("성명", "홍길동")` fills the 누름틀; `getStructure(mode)`: record the modes and which one lists paragraphs, tables and cells in order with their `(sec, para, control, path)` coordinates; no method name containing `check` sets an `hp:checkBtn` value (record `probe.hwp.checkbox = false`).
  - eigenpal (`createServerAutomationHost` from `@docx-editor.dev/core/automation`): `save()` twice on an unedited host gives byte-equal `word/document.xml`; a cell edit scoped to the table (`getTables` → `getTableRows` → `getTableCells` → `getTableCellBody` → `search` with `scope`) changes "D" and not "Dear" (the spike's `find('D')` hit "Dear"); row deletion: record which of `updateTable`, `deleteParagraph` on row content, or none removes a `w:tr` (`probe.docx.deleteRow`); `setFieldResult` on a legacy `FORMTEXT` field; `setContentControlValue` with `{kind: "text"}` and `{kind: "checkbox"}`; `setFont` keys for bold, italic, underline, colour and size; `insertParagraph` argument shape; the `expectedRevision` field rejects a stale batch with the code the protocol documents (record it).
  - `@rhwp/editor`: the `RhwpEditor` methods `loadFile`, `exportHwpx`, `getSelectionContext`, `focusTarget`, `onDocumentChanged`, and `commands.list()` output (record whether a find or select-range command exists, `probe.studio.find`).
  - `@docx-editor.dev/react`: the editor component's props for initial bytes, read-only, fonts and change events, and the method that exports bytes and the one that reads the selection (record names from its `.d.ts`).
  - rhwp-studio: clone `--filter=blob:none --sparse` at `editors/rhwp.json`'s commit into `/home/users/orot/.cache/native-build/rhwp`, build rhwp-studio against the installed `@rhwp/core` with `RHWP_DISABLE_EXTERNAL_WEBFONTS=1`, and record the dist size; confirm the commit is the one 0.9.2 was published from (tag or `package.json` version), else pick the commit that is and update `rhwp.json`.
- [ ] **Step 4: Run it.** `node editors/checks/probe.mjs /home/users/orot/.cache/native-build/probe`. Expected: exit 0. Where an assertion fails because the API differs, record the working alternative in `probe.json` and in this plan's later task (a one-line edit under the task's Interfaces), not in code yet.
- [ ] **Step 5: Commit** `editors/package.json editors/package-lock.json editors/rhwp.json editors/checks/probe.mjs editors/checks/samples.mjs editors/.gitignore .gitignore`: "The editors are pinned and a probe checks every call html-mcp makes of them".

### Task 1: Canonical forms per format

**Files:**
- Create: `html_mcp_web/received/canon.py`
- Modify: `tests/received.py` (add `hard_docx() -> bytes`, `hard_hwpx() -> bytes`, ported from the spike's `gen/make_samples.py`: 3-level numbering, a 91-row table spanning pages with a repeated header, horizontal and vertical merges, a header, a PAGE field in the footer)
- Test: `tests/test_received_canon.py`

**Interfaces:**
- Produces, in `canon.py`:
  - `RENUMBERED: dict[str, tuple[str, ...]]`: `{"docx": ("{W14}paraId", "{W14}textId"), "hwpx": ("hp:p@id",)}` as Clark names; the attributes an editor renumbers and the splice restores from `O`.
  - `canonical(element: etree._Element, fmt: str) -> bytes`: exclusive C14N of a copy with, for docx, `w14:paraId`, `w14:textId`, every `w:rsid*` attribute removed, `xml:space` removed from a `w:t` whose text has no leading or trailing whitespace, and a `w:t` holding only whitespace read as empty; for hwpx, `hp:p@id` and every `hp:linesegarray` removed, the runs of each `hp:p` flattened to a sequence of `(charPrIDRef, item)` where `charPrIDRef` is kept only for `hp:t` items and dropped for `hp:secPr`, `hp:ctrl` and other text-free items, and a sequence of adjacent `hp:t` under one `charPrIDRef` joined into one.
  - `same(a: etree._Element, b: etree._Element, fmt: str) -> bool`: `canonical(a) == canonical(b)`.
  - `fmt_of(part: str, package_format: str) -> str`: `package_format` for content parts, `"opc"` for `[Content_Types].xml` and `*.rels`, which compare by C14N alone.
- [ ] **Step 1: Write the failing tests:**
  - `test_docx_ids_and_rsids_do_not_count`: two `w:p` differing only in `w14:paraId`, `w14:textId`, `w:rsidR` are `same`.
  - `test_docx_space_preserve_counts_only_where_it_matters`: `<w:t xml:space="preserve">a b</w:t>` is `same` as `<w:t>a b</w:t>`; `<w:t xml:space="preserve"> a</w:t>` is not `same` as `<w:t>a</w:t>`; `<w:t xml:space="preserve">\n</w:t>` is `same` as `<w:t/>` (the spike's hard docx case).
  - `test_hwpx_ids_and_line_caches_do_not_count`: two `hp:p` differing in `id` and one lacking `hp:linesegarray` are `same`.
  - `test_hwpx_run_grouping_of_controls_does_not_count`: the spike's case, a first paragraph whose `hp:secPr`, `hp:ctrl/hp:colPr` and `hp:ctrl/hp:header` sit in one run of `charPrIDRef="0"`, against the same items split into a run of `"0"` and a run of `"1"`, are `same`; the same text `hp:t` under `"0"` and under `"1"` is not `same`.
  - `test_hard_files_round_trip_their_own_canon`: every top-level block of `hard_docx()` and `hard_hwpx()` is `same` as itself reparsed, and `canonical` of the whole section takes under 2 s.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_received_canon.py -v`. Expected: FAIL, no module `canon`.
- [ ] **Step 3: Implement** to the interfaces; namespaces come from `docx_import.W`, `W14` and `hwpx_import.HP`.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/canon.py tests/received.py tests/test_received_canon.py`: "Word and Hangul parts compare by what a reader sees, not by an editor's ids, caches and run grouping".

### Task 2: The three-tree graft of one part

**Files:**
- Create: `html_mcp_web/received/graft.py`
- Test: `tests/test_received_graft.py`

**Interfaces:**
- Consumes: `canonical`, `same`, `RENUMBERED` (Task 1); `PartEdit` (`received/splice.py`: `.root`, `.changed`, `.retagged`, `.added`, `.remove`, `.to_bytes`).
- Produces, in `graft.py`:
  - `@dataclass(frozen=True) Placed(kind: Literal["changed", "added", "removed", "retagged"], path: tuple[int, ...], tag: str, text: str)`: one element written, `path` in the written part, `text` its first 40 characters of text.
  - `@dataclass Grafted(data: bytes, placed: list[Placed], new_refs: dict[str, set[str]])`: the part's bytes, what moved, and the reference ids the written elements use, by attribute (`"charPrIDRef"`, `"r:id"`, …), for Task 3's check.
  - `graft(o: bytes, n0: bytes, n1: bytes, part: str, fmt: str, mode: Literal["editor", "file"], pristine: bytes | None = None, rules: "Rules | None" = None) -> Grafted`. With `n0 == n1` it returns `o` untouched. Otherwise as the spec's "The three-tree splice": walk `(o, n0, n1)`; equal canonical `n0`/`n1` keeps `o`; same shape descends; attributes merge three ways; children align `n0`/`n1` by `canonical` with `difflib.SequenceMatcher(autojunk=False)`, then within an unequal `replace` range by tag; where `o`/`n0` shapes differ the nearest same-shape element is written whole from `n1` with `RENUMBERED` attributes restored from `o` at equal paths and new ones made unique in the part (hwpx `hp:p@id`: next integer above the part's maximum; docx `w14:paraId`: 8 hex digits below `0x80000000` not used in the part). In `"file"` mode a place where `o` is not `same` as `n0` and `n0` is not `same` as `n1` raises `ReceivedFileError(f"{ref}: changed since, so it was not {verb}")`. With `pristine`, a written element `same` as the pristine part's element at the same path takes the pristine bytes. `rules` (Task 3) is asked before each write and may rewrite or refuse.
  - The walk, which the signature and tests do not fix:
    ```text
    walk(o, n0, n1):
      if same(n0, n1): keep o; return
      if o, n0, n1 are paragraphs (w:p, hp:p):
        I_o, I_0, I_1 = items(o), items(n0), items(n1)      # canon's flattened (shape, item) lists
        if I_o and I_0 align item for item (same tag, same canonical text, same shape where n0 kept it):
          for each N0/N1 opcode (SequenceMatcher over canonical items):
            equal   -> keep o's item element
            replace one-for-one, same tag -> walk(o_item, n0_item, n1_item)   # attributes three ways
            insert  -> copy n1's item; place in o's run of n1's shape next to it, else split o's run
            delete  -> remove o's item; remove its run if it becomes empty
          an o item whose shape changed moves to a run of the new shape the same way
          mark changed only the runs touched; hwpx: drop o's hp:linesegarray if text changed
          return
        else: write n1's paragraph whole, restore RENUMBERED from o at equal paths; return
      if o, n0 have the same child tags in order:
        merge attributes three ways (o's value where n0 == n1, else n1's); retagged if any changed
        align children of n0 and n1 by canonical, then by tag inside unequal ranges;
        walk pairs, copy inserts from n1 (placed before o's next kept sibling), remove deletes
      else: write n1 whole at this element, restore RENUMBERED from o at equal paths
    ```
- [ ] **Step 1: Write the failing tests**, each on parts built with lxml in Word or Hangul's shapes, checking the bytes outside the written elements equal `o`'s:
  - `test_equal_outputs_keep_the_file`: `graft(o, n, n, …).data == o`, `placed == []`.
  - `test_one_changed_run_moves_only_its_text`: `n0` is `o` re-serialised with double quotes and new paraIds; `n1` is `n0` with one `w:t` changed; the output differs from `o` only inside that `w:t`, single quotes elsewhere kept; `placed == [Placed("changed", …, "{W}t", "…")]`.
  - `test_added_and_removed_paragraphs`: `n1` adds a paragraph after the second and removes the fourth; the output has them, `o`'s other paragraphs byte-equal, the added one's `w14:paraId` unique.
  - `test_attributes_merge_three_ways`: `o` has `zorder="-1"` and `dirty="0"` on `hp:fieldBegin`; `n0` and `n1` lack `zorder`, `n1` has `dirty="1"`; the output has `zorder="-1" dirty="1"`.
  - `test_a_typed_field_paragraph_keeps_its_ids_and_dropped_attributes` (Review Focus): `o`'s paragraph has one run holding `hp:t`, `hp:ctrl/hp:fieldBegin`, `hp:t`, `hp:ctrl/hp:fieldEnd`; `n0` and `n1` split it into three runs with `id` renumbered, `n1` with one character added; the written paragraph has `o`'s `id`, `zorder` and no `hp:linesegarray`, and the paragraphs before and after keep their bytes.
  - `test_an_undone_edit_writes_the_received_bytes_back` (Review Focus): `o1 = graft(R, n0, n1).data` with a typed word; then `graft(o1, n1, n0_reserialised, pristine=R).data == R`.
  - `test_file_mode_refuses_a_place_changed_since`: `o` (current), `n0` (rev k), `n1` (rev k-1) where `o` changed the same paragraph after k: raises matching `changed since`; a different paragraph: the undo is written and `o`'s later change kept.
  - `test_seven_edits_stay_within_pr3s_blocks` (`needs_editors`): the hangul sample, the rhwp host applying `gen/rhwp_edits.mjs`'s edits; the graft (with Task 3's rules once they exist; until then mark it `xfail(strict=True)` and remove the mark in Task 3) differs from `o` in at most 6 top-level blocks of `section0.xml`, every cell paragraph of rows it did not touch keeps its `hp:p@id` and bytes, and the 누름틀's `zorder="-1"` is kept.
  - `test_spike_pairs_collapse_to_the_edit` (`needs_editors`): on files Task 0's `samples.mjs` writes, run the hosts headless to get `n0` (no edit) and `n1` (one word), graft, and assert diff lines (split at `><`, as `diffzip.py`) of the written `section0.xml` against `o` are at most 8 for hangul and the written `document.xml` at most 2 for word and `hard_docx`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** `graft` to the interface. Keep the walk iterative over a stack so a 91-row table does not recurse past Python's limit.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/graft.py tests/test_received_graft.py`: "An editor's edit is written into a received part at the smallest elements its two outputs disagree on".

### Task 3: Edit classes, reference tables and the reference check

**Files:**
- Create: `html_mcp_web/received/rules.py`, `html_mcp_web/received/registry.py`
- Modify: `html_mcp_web/received/docx_patch.py` (extract `fill_form_checkbox` and the content-control check box writer into module functions `write_docx_checkbox(edit: PartEdit, box: etree._Element, checked: bool) -> None`, the class methods calling them)
- Test: `tests/test_received_rules.py`, `tests/test_received_registry.py`

**Interfaces:**
- Produces, in `rules.py`:
  - `class Rules(Protocol)`: `decide(o: etree._Element | None, n0: etree._Element, n1: etree._Element, part: str) -> Literal["copy", "rewrite", "refuse"]` and `rewrite(edit: PartEdit, o: etree._Element, n1: etree._Element) -> None`.
  - `DocxRules()` and `HwpxRules()` implementing the spec's table "What the splicer accepts". Copy: `w:p`, `w:r`, `w:t`, `w:tab`, `w:br`, `w:rPr`, `w:pPr` (but not its `w:sectPr`), `w:tr`, `w:tc`, `w:sdtContent`, field result runs between `w:fldChar` separate and end; `hp:p`, `hp:run`, `hp:t`, `hp:tr`, `hp:tc`, `hp:subList`, a 누름틀's text between `fieldBegin` and `fieldEnd`. Rewrite: docx check boxes (`w14:checkbox` content controls and legacy `w:checkBox`) through `write_docx_checkbox` with the state read from `n1`; `hp:checkBtn` by setting `value` on `o`'s element; `hp:tbl` whose rows changed: `rowCnt` and `hp:sz@height` from `n1`, `hp:sz@width` from `o`, `hp:cellAddr@rowAddr` renumbered. Refuse: `w:sectPr`, `hp:secPr`, `hp:pagePr`, drawings (`w:drawing`, `mc:AlternateContent`, `hp:pic`, `hp:rect`, `hp:container`, `hp:ole`, `hp:equation`, `hp:chart`), and any element whose tag neither list names. The message: `f"{ref} ('{text}'): the editor changed {what}, which html-mcp cannot write into the file yet; nothing was saved"`.
- Produces, in `registry.py`:
  - `merge_header(o: bytes, n0: bytes, n1: bytes) -> tuple[bytes, dict[str, dict[str, str]]]`: hwpx `Contents/header.xml`; entries in `hh:charProperties`, `hh:paraProperties`, `hh:borderFills`, `hh:numberings` new in `n1` are appended to `o` as a copy of the `o` entry with the same id in `n0`'s run (the one the edited run used before), with only the attributes and children that differ from that `n0` entry set, next free id, `itemCnt` raised; returns the map `{"charPr": {n1_id: o_id}, …}`; an entry present in `n0` and changed in `n1` raises `ReceivedFileError`.
  - `merge_docx_tables(o_parts: dict[str, bytes], n0_parts: dict[str, bytes], n1_parts: dict[str, bytes]) -> tuple[dict[str, bytes], dict[str, dict[str, str]]]`: `word/styles.xml`, `word/numbering.xml`, `word/_rels/document.xml.rels` (and the rels of headers and footers), `[Content_Types].xml`; new entries appended with clashing ids remapped (`rId` next free, `w:numId` and `w:abstractNumId` next free, style ids suffixed `-2`); returns changed parts and the id maps.
  - `new_parts(o_names: list[str], n0_names: list[str], n1: dict[str, bytes]) -> dict[str, bytes]`: entries in `n1` but not in `n0` (media, later comments); `META-INF/rhwp-byte-alpha` and `Preview/PrvImage.png` added by rhwp are never taken.
  - `remap(element: etree._Element, maps: dict[str, dict[str, str]], fmt: str) -> None`: rewrites `charPrIDRef`, `paraPrIDRef`, `borderFillIDRef`, `r:id`, `r:embed`, `w:numId`, `w:rStyle`, `w:pStyle` in a written element.
  - `unresolved(parts: dict[str, bytes], fmt: str) -> list[str]`: every reference in the content parts that resolves to nothing, as `"<part> <attribute>=<value>"`.
- [ ] **Step 1: Write the failing tests:**
  - `test_rules_refuse_section_settings_by_name`: a graft where `n1` changes `w:pgSz` raises `ReceivedFileError` matching `section settings` and the paragraph's ref and text.
  - `test_a_checkbox_is_written_in_the_files_own_form`: `o` holds a `w14:checkbox` drawn as `<w:t>☐</w:t>`; `n1` checks it as `<w:sym w:char="2612"/>`; the output has `w14:checked w14:val="1"` and `<w:t>☒</w:t>`, no `w:sym`.
  - `test_a_hangul_table_with_a_new_row_keeps_its_width`: `o`'s `hp:sz width="42520"`; `n1` adds a row with `width="3000" height="17928"`; output `width="42520" height="17928" rowCnt="4"`.
  - `test_a_new_char_shape_is_appended_once` (Review Focus): `n1` bolds a run with a `charPr` id new to `n0`; `merge_header` appends one `hh:charPr` with id `3` (the header has 0 to 2), `itemCnt="4"`, a copy of charPr 0 with `hh:bold` added; a second save whose `n0` already has that look maps to `3` and appends nothing.
  - `test_docx_relationships_are_appended_without_clashing`: `n1` adds `rId11` image where `o` already has an `rId11`; the new one is `rId12` (next free), the image part is a new entry, and the grafted `r:embed` says `rId12`.
  - `test_unresolved_references_refuse`: a part whose `charPrIDRef="9"` names nothing gives `["Contents/section0.xml charPrIDRef=9"]`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces; the docx extraction keeps `tests/test_docx_patch.py` passing unchanged.
- [ ] **Step 4: Run them, then `tests/test_docx_patch.py`, `tests/test_hwpx_patch.py` and, with its `xfail` mark removed, `tests/test_received_graft.py::test_seven_edits_stay_within_pr3s_blocks`.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/rules.py html_mcp_web/received/registry.py html_mcp_web/received/docx_patch.py tests/test_received_rules.py tests/test_received_registry.py tests/test_received_graft.py`: "The splicer copies what it can place, writes check boxes and table sizes in the file's own form, appends new shapes and relationships, and refuses the rest".

### Task 4: Splicing a whole package, and the worker job

**Files:**
- Create: `html_mcp_web/received/save.py`
- Modify: `html_mcp_web/received/worker.py` (job `"splice"`), `html_mcp_web/received/export.py` (move the hwpx open check and the docx reopen into `save.check_written(data: bytes, received: bytes, fmt: str) -> None`, called from both)
- Modify: `tests/received.py` (add `zip_report(a: bytes, b: bytes) -> dict` porting `diffzip.py`: `same`, `changed`, `added`, `removed`, `lines`, `order_kept`)
- Test: `tests/test_received_save.py`

**Interfaces:**
- Consumes: `graft`, `Grafted` (Task 2); `DocxRules`, `HwpxRules`, `merge_header`, `merge_docx_tables`, `new_parts`, `remap`, `unresolved` (Task 3); `keep_zip_info` (`received/export.py`); `hwpx.patch.rewrite_package_parts`, `hwpx.mutation_report.project_byte_splice`.
- Produces, in `save.py`:
  - `@dataclass(frozen=True) Rewrite(kind: Literal["checkbox", "delete_row"], name: str | None = None, table: int | None = None, row: int | None = None, checked: bool | None = None)`: an agent operation the host cannot make, applied to `O` after the graft (Task 6 sends them).
  - `@dataclass Spliced(data: bytes, parts: list[str], added: list[str], placed: list[Placed], notes: list[str])`.
  - `splice_package(o: bytes, n0: bytes, n1: bytes, *, mode: Literal["editor", "file"], pristine: bytes | None = None, rewrites: list[Rewrite] = []) -> Spliced`: per part as the spec says (equal `n0`/`n1` bytes or canonical form keeps `o`; reference parts through `registry`; content parts through `graft` with the format's `Rules`; new parts appended after `o`'s entries in `n1`'s order); then rewrites; then `unresolved` must be empty; then `check_written`; then `project_byte_splice` must report no untouched part changed. With nothing to write it returns `o` itself.
  - `check_written(data: bytes, received: bytes, fmt: str) -> None` (moved code, same behaviour).
  - Worker job `{"do": "splice", "o": path, "n0": path, "n1": path, "pristine": path | None, "mode": "editor" | "file", "rewrites": [...], "out": path}` answering `{"result": {"parts", "added", "placed", "notes"}}` with the bytes written to `out`, or `{"refused": message}`.
- [ ] **Step 1: Write the failing tests:**
  - `test_no_change_returns_the_file`: `splice_package(o, n, n, mode="editor").data is o`.
  - `test_one_word_changes_one_part_and_one_block` (`needs_editors`): for the hangul, word, `hard_hwpx` and `hard_docx` files, the hosts' no-edit and one-word outputs; `zip_report(o, out)` has `changed == [main part]`, `added == []`, `removed == []`, `order_kept`, and `blockdiff`-style count of differing top-level blocks is 1.
  - `test_the_spikes_seven_edits_on_hangul` (`needs_editors`): replay `gen/rhwp_edits.mjs`'s edits plus a check box `Rewrite`; the output passes `validate_editor_open_safety`, changes `Contents/section0.xml` and `Contents/header.xml` only if a new shape was needed, and re-imports (`import_hwpx`) to the text the edits describe.
  - `test_the_spikes_word_edits_scoped_to_the_cell` (`needs_editors`): `gen/eigen_edits.mjs`'s edits with the cell edit scoped to the table (Task 0); "Dear reader" is unchanged, cell D reads "D edited"; the output reopens in python-docx.
  - `test_a_refused_part_writes_nothing`: `n1` with a changed `w:sectPr` raises; the worker job answers `{"refused": …}` and `out` does not exist.
  - `test_the_worker_splices_in_its_own_process`: the job round-trips through `python -m html_mcp_web.received.worker` with temporary files.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run them, then `tests/test_received_routes.py` and `tests/test_received_importer.py` (export unchanged).** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/save.py html_mcp_web/received/worker.py html_mcp_web/received/export.py tests/received.py tests/test_received_save.py`: "A whole editor save is spliced into the received package, checked as Hangul and Word open it, in the worker".

### Task 5: The editors bundle

**Files:**
- Create: `editors/build.mjs` (builds `dist/`: `host/host.mjs` by esbuild with `@rhwp/core`'s wasm copied beside it; `apps/docx/` by Vite; `apps/hwp/` wrapper page and `apps/hwp/studio/` from the rhwp-studio build; `NOTICE.md` listing every package and font with its licence; `bundle.json` with the lockfile's sha256 and `rhwp.json`), `editors/apps/protocol.js`, `editors/apps/docx/index.html`, `editors/apps/docx/main.jsx`, `editors/apps/hwp/index.html`, `editors/apps/hwp/main.js`, `editors/pack.mjs` (deterministic `tar.gz`: sorted entries, mtime 0, uid and gid 0, gzip mtime 0)
- Create: `.github/workflows/editors.yml`, `html_mcp_web/native/__init__.py`, `html_mcp_web/native/editors.py`, `html_mcp_web/native/editors.json`
- Modify: `html_mcp_web/cli.py` (`html-mcp-web editors fetch|path`), `html_mcp_web/config.py` (top-level optional `node:` path), Create `tests/native.py` with `needs_editors = pytest.mark.skipif(...)`, as `tests/html_chrome.py` defines `needs_browser`: skip unless `native.editors.installed()` and `native.editors.node()`; when the `CI` environment variable is set, a missing bundle or Node raises at import instead of skipping
- Test: `tests/test_native_editors.py`

**Interfaces:**
- Produces, `editors.json`: `{"version": n, "url": "https://github.com/MiiKiyoshi/html-mcp-web/releases/download/editors-<n>/html-mcp-web-editors-<n>.tar.gz", "sha256": "<64 hex>", "lock_sha256": "<sha256 of editors/package-lock.json>", "rhwp_commit": "<40 hex>"}`.
- Produces, in `native/editors.py`:
  - `cache_root() -> Path`: `HTML_MCP_EDITORS_DIR` if set, else `$XDG_CACHE_HOME` or `~/.cache` + `/html-mcp-web/editors` on Linux, `~/Library/Caches/html-mcp-web/editors` on macOS, `%LOCALAPPDATA%\html-mcp-web\editors` on Windows.
  - `installed() -> Path | None`: `cache_root()/<sha256>/` when it holds `bundle.json` whose `lock_sha256` and `rhwp_commit` equal the manifest's.
  - `fetch(progress: Callable[[int, int], None] | None = None) -> Path`: download `url` to a temporary file in `cache_root()`, check sha256 (else delete and raise `EditorsError("the editors download did not match its checksum; nothing was installed")`), unpack with members checked to stay inside the target (no absolute names, no `..`, no links), rename into place atomically; old versions removed.
  - `node(config_node: str | None = None) -> str | None`: the config's `node:` or `shutil.which("node")`, accepted only when `node --version` is `>= 20.16.0` and not 21.x or 22.0 to 22.2.
  - `class EditorsError(RuntimeError)`.
- Produces, `apps/protocol.js`: the spec's message set (`load`, `flush`, `lock`, `unlock`, `find`, `highlight`, `view`; `ready`, `loaded`, `dirty`, `save`, `selection`, `failed`), each a `{type, …}` object; `ready` carries `{format, version}`.
- Produces, `editors.yml`: on `pull_request` touching `editors/**` and on `workflow_dispatch` with input `release` (bool): Node 22, `npm ci`, rhwp sparse checkout at `rhwp.json`'s commit, `node build.mjs`, `node pack.mjs`, upload as workflow artifact; with `release`, `gh release create editors-<n>` (or upload to it) on MiiKiyoshi/html-mcp-web and print the sha256.
- [ ] **Step 1: Write the failing tests:**
  - `test_a_download_must_match_its_checksum` (served from a local aiohttp server in the test): a tarball with a wrong sha256 raises `EditorsError` and leaves no directory; a right one installs, and `installed()` returns it.
  - `test_an_archive_cannot_write_outside_its_folder`: members `../x`, `/abs`, a symlink each refuse.
  - `test_node_versions`: with `node` stubbed by a script printing `v20.15.0`, `v21.7.0`, `v22.2.0`, `v20.16.0`, `v22.3.0`: `None`, `None`, `None`, path, path.
  - `test_the_bundle_holds_no_evaluation_or_telemetry_package` (`needs_editors`): no file under the installed bundle names `editor-api`, `@docx-editor.dev/pro`, `docx-to-pdf`, `telemetry`, `ingest.superdoc.dev`; `NOTICE.md` lists `@rhwp/core` MIT and `@docx-editor.dev/core` Apache-2.0 and every font file with an OFL, Apache or MIT licence.
  - `test_the_manifest_names_the_lockfile_it_was_built_from`: `editors.json`'s `lock_sha256` equals the sha256 of `editors/package-lock.json`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Build the apps.** `apps/hwp/main.js` creates the `RhwpEditor` with `studioUrl` `./studio/` and maps the protocol onto `loadFile`, `exportHwpx`, `getSelectionContext`, `focusTarget` (and the find command if `probe.studio.find`); `apps/docx/main.jsx` mounts eigenpal's editor with the fonts packages and maps the protocol onto the props and methods Task 0 recorded. Both post `failed` with the message on any load error. The studio is built with `RHWP_DISABLE_EXTERNAL_WEBFONTS=1`.
- [ ] **Step 4: Implement `native/editors.py`, the CLI and the marker.** Run `node editors/build.mjs && node editors/pack.mjs`. The first asset is uploaded from the builder's machine, since `editors.yml` is not on upstream's `main` yet: `gh release create editors-1 --repo MiiKiyoshi/html-mcp-web --title "Editors 1" --notes "Built from editors/ at <commit>" /home/users/orot/.cache/native-build/html-mcp-web-editors-1.tar.gz` as OR0T. If upstream refuses (no release permission), create it on `OR0T/html-mcp-web` instead and point `url` there. Record the URL and sha256 in `editors.json`, then `html-mcp-web editors fetch`. Later bumps run `editors.yml` with `release` on upstream's `main`.
- [ ] **Step 5: Run the tests.** Expected: PASS.
- [ ] **Step 6: Commit** `editors/build.mjs editors/pack.mjs editors/apps .github/workflows/editors.yml html_mcp_web/native/__init__.py html_mcp_web/native/editors.py html_mcp_web/native/editors.json html_mcp_web/cli.py html_mcp_web/config.py tests/native.py tests/test_native_editors.py`: "The editors are built into one pinned asset that html-mcp-web downloads once, checks and keeps".

### Task 6: The Node hosts: reading and editing

**Files:**
- Create: `editors/host/host.mjs` (entry: one JSON job on argv, answer on stdout as `received/worker.py` does), `editors/host/hwp.mjs`, `editors/host/docx.mjs`, `editors/host/markup.mjs`
- Create: `html_mcp_web/native/host.py`
- Test: `tests/test_native_host.py`

**Interfaces:**
- Produces, the host job: `{"do": "read", "file": path, "format": "hwpx" | "docx", "find": str | null, "blocks": "12-30" | null}` answers `{"result": {"text": str, "refs": int}}`; `{"do": "edit", "file": path, "format": …, "ops": [...], "n0": path, "n1": path}` writes the no-edit export to `n0` and the edited one to `n1` and answers `{"result": {"applied": int, "rewrites": [Rewrite as dict], "blocks": [ref]}}` or `{"refused": "op 3 (replace_text b12): 'x' is not in the block"}`; `{"do": "baseline", "file": path, "format": …, "n0": path}` writes the no-edit export alone; `{"do": "locate", "file": path, "format": …, "quote": str, "prefix": str, "suffix": str}` answers `{"result": {"ref": str, "sec": int, "para": int, "offset": int} | null}`.
- Produces, the block refs (spec "The agent"): body blocks in document order `b0`, `b1`, … across sections, a table is one block, its cells `b13.r2.c1` and their paragraphs `b13.r2.c1.p0`; header and footer paragraphs `h<section>.p<n>`, `f<section>.p<n>`. The walker in `hwp.mjs` uses the `getStructure` mode Task 0 recorded; `docx.mjs` uses `getParagraphs`, `getTables`, `getTableRows`, `getTableCells`, `getTableCellBody` in body order.
- Produces, the markup (`markup.mjs`), one line per block: `b12 ¶[<style>] <text>` with `**…**`, `*…*`, `__…__` for bold, italic, underline runs; `b13 table <rows>x<cols>` then one line per cell paragraph `b13.r0.c1.p0 ¶ <text>`; `{field <name>: <value>}`, `{checkbox <name>: on|off}`, `{picture}`, `{chart}`, `{drawing}`, `{equation}`, `{footnote}` inline. With `find`, only blocks holding the text (case sensitive); with `blocks`, that inclusive range of top-level indices.
- Produces, the operations and their host calls (names from Task 0's probe; a probe alternative replaces the call, not the operation): `replace_text {block, find, with, nth=1}`, `set_text {block, text}`, `insert_paragraph {after, text}`, `delete_block {block}`, `set_cell {cell, text}`, `insert_row {table, after, cells}`, `delete_row {table, row}` (docx: a `Rewrite("delete_row")` if `probe.docx.deleteRow` is none), `set_field {name, value}`, `set_checkbox {name, checked}` (hwpx always, docx when the box is legacy: a `Rewrite("checkbox")`), `format {block, find, bold?, italic?, underline?, color?, size?}`. An unknown operation or field refuses the batch. At most 200 operations.
- Produces, in `native/host.py`:
  - `class HostRunner`: `HostRunner(node: str, bundle: Path, seconds: float = 60.0)`; `async run(job: dict) -> dict` starts `node <bundle>/host/host.mjs <json>` with no stdin, one at a time (`asyncio.Lock`), stops it at `seconds` (terminate, kill after 10 s), and raises `HostFailed(message)` for no answer.
  - `async read(path: Path, fmt: str, find: str | None, blocks: str | None) -> dict`, `async edit(path: Path, fmt: str, ops: list[dict], workdir: Path) -> dict` (returns the answer plus `n0`, `n1` paths), `async baseline(path: Path, fmt: str, out: Path) -> Path`, `async locate(path: Path, fmt: str, quote: str, prefix: str, suffix: str) -> dict | None`.
- [ ] **Step 1: Write the failing tests** (all `needs_editors`), on the hangul and word samples and the hard files:
  - `test_read_lists_blocks_with_refs`: hangul's text has `b2 ¶[바탕글] 둘째 문단: 예산 검토`, the table as `b5 table 3x3` with `b5.r2.c1.p0 ¶ 서울`, `{field 성명: }` and `{checkbox 동의: off}`; `find="서울"` returns that cell line alone; the word sample's cell "D" is `b<k>.r<i>.c<j>.p0 ¶ D`.
  - `test_each_operation_changes_only_its_block`, parametrized over the eleven operations and both formats: `edit` then `splice_package(o, n0, n1, mode="editor", rewrites=…)`; re-read shows the change; `zip_report` changes only the main part (and `header.xml` for a new look); the differing top-level blocks are exactly the ref's block.
  - `test_a_batch_is_all_or_nothing`: operations 1 and 2 fine, 3 names `b999`; the answer is `refused` naming op 3, and no `n1` is written.
  - `test_read_and_edit_agree_on_refs_after_an_insert`: insert a paragraph after `b1`, splice, read again; the former `b2` is `b3`.
  - `test_a_hung_host_is_stopped`: with `seconds=0.5` and a stub host that sleeps, `run` raises `HostFailed` matching `longer than` and the process is gone.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** the host modules and `host.py` to the interfaces; rebuild the bundle (Task 5 Step 4) and update `editors.json`.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `editors/host html_mcp_web/native/host.py html_mcp_web/native/editors.json tests/test_native_host.py`: "The agent reads a Word or Hangul file as numbered blocks and edits it in batches on the editors' own headless hosts".

### Task 7: Native artifacts, revisions and the projection

**Files:**
- Create: `html_mcp_web/native/revisions.py`, `html_mcp_web/native/projection.py`
- Modify: `html_mcp_web/received/record.py` (`ImportRecord.mode: str = "html"`, read as `"html"` when absent, `"native"` allowed; `read_record` accepts both shapes), `html_mcp_web/received/importer.py` (`import_file(..., native: bool = True)` writes `document.<ext>` beside `received.<ext>`, the projection as `content.html`, `mode="native"`), `html_mcp_web/received/worker.py` (job `"project"`)
- Test: `tests/test_native_revisions.py`, `tests/test_received_importer.py` (extend)

**Interfaces:**
- Produces, in `revisions.py`:
  - `@dataclass(frozen=True) Revision(number: int, at: str, by: Literal["owner", "agent", "disk", "import", "restore", "undo"], batch: str | None, blocks: list[str], sha256: str, size: int)`.
  - `class Revisions`: `Revisions(project_dir: Path, alias: str, fmt: str)` over `.html-mcp-web/revisions/<alias_file_name(alias)>/`; `.current() -> Revision`; `.bytes(number: int) -> bytes`; `.append(data: bytes, by: str, batch: str | None, blocks: list[str]) -> Revision` writes `<number>.<ext>` then a line to `log.jsonl` (both synced); `.list(limit: int = 50) -> list[Revision]`, newest first; `.prune(keep: int = 100, max_bytes: int = 500 * 2**20) -> None`, never revision 1.
  - `KEEP = 100`, `MAX_BYTES = 500 * 2**20`.
- Produces, in `projection.py`: `write_projection(folder: Path, data: bytes, title: str) -> None`: `import_hwpx`/`import_docx` on `data`, writing `content.html` and its media as the importer does, atomically; called by the worker job `{"do": "project", "folder": path, "file": path, "title": str}`.
- [ ] **Step 1: Write the failing tests:**
  - `test_revisions_append_list_and_prune`: 105 appends of small files keep 100 plus revision 1; a 600 MB total (sizes stubbed) prunes oldest first; `log.jsonl` reads back after a torn last line (the line is ignored).
  - `test_an_import_is_native_by_default`: `import_file` on a `word_docx` makes `received.docx`, a byte-equal `document.docx`, `content.html`, a record with `mode == "native"`, and revision 1 by `import`.
  - `test_an_old_record_reads_as_html`: PR 3's record without `mode` reads with `mode == "html"`; its export works as before.
  - `test_the_projection_follows_the_file`: after writing a document with a changed paragraph and running the `project` job, `content.html` holds the new text.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run them, then `tests/test_received_record.py`, `tests/test_received_importer.py`, `tests/test_cli.py`.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/native/revisions.py html_mcp_web/native/projection.py html_mcp_web/received/record.py html_mcp_web/received/importer.py html_mcp_web/received/worker.py tests/test_native_revisions.py tests/test_received_importer.py`: "A received file is imported as a working file with numbered revisions, the received file kept as it came".

### Task 8: The coordinator and its routes

**Files:**
- Create: `html_mcp_web/native/session.py`, `html_mcp_web/native/routes.py`
- Modify: `html_mcp_web/server.py` (construct one `Coordinator` per artifact with a native record; register `NativeRoutes(server).add_routes(app)`; serve `/_editors/{path:.*}` from `installed()` with `application/wasm` for `.wasm` and `Cache-Control: max-age=31536000, immutable`; include `native: {revision, editors, reason}` in the artifact's state)
- Test: `tests/test_native_session.py`, `tests/test_native_routes.py`

**Interfaces:**
- Consumes: `Revisions` (Task 7), `HostRunner` (Task 6), the worker jobs `splice` and `project` (Tasks 4, 7) through the server's `_received_child` and `received_lock`.
- Produces, in `session.py`, `class Coordinator(alias: str, folder: Path, fmt: str, revisions: Revisions, host: HostRunner | None, child: Callable[[dict], Awaitable[dict]], broadcast: Callable[[dict], Awaitable[None]])`, with one `asyncio.Lock` per artifact:
  - `async save(n1: bytes, base: int, baseline: str) -> dict`: `baseline` is the sha256 of the editor's previous output, looked up in the session's cache (`.html-mcp-web/native-cache/<alias>/<sha256>.<ext>`, cleared at start); unknown raises `NeedBaseline`. `base == current`: editor-mode splice of (`O`, cached `N0`, `n1`), pristine = `received.<ext>`. `base < current`: editor-mode splice onto `bytes(base)`, then file-mode splice of (current, `bytes(base)`, that); a conflict writes `n1` to `.html-mcp-web/conflicts/<alias>-<YYYYMMDD-HHMMSS>.<ext>` and raises `Conflict(path)`. Success appends a revision by `owner`, caches `n1` as the next baseline, schedules the projection (below), broadcasts `{"type": "native-revision", "alias", "revision", "by", "batch", "blocks"}`, and returns `{"revision", "blocks", "notes"}`.
  - `async baseline(n0: bytes) -> str`: caches and returns its sha256.
  - `async agent_edit(revision: int, ops: list[dict]) -> dict`: `revision != current` raises `Stale(current)`; broadcasts `{"type": "native-flush", "alias", "token"}` and waits up to 3 s for a save carrying that token (or none if no editor is open); broadcasts `native-lock`; runs the host `edit`, then an editor-mode splice with the host's rewrites; appends a revision by `agent` with a new batch id; schedules the projection; broadcasts `native-revision` then `native-unlock` (unlock also on failure); returns `{"revision", "batch", "changed": [ref], "notes"}`.
  - `async project_now() -> None` and the schedule: the `project` job runs 30 s after the last revision (a new revision restarts the wait), and at once when the page asks (`POST {base}/native/project`, sent when the Read view opens, a comment is made, or Call agent is pressed); never on the save path, since writing `content.html` makes the server build the page.
  - `async undo(batch: str) -> dict`: file-mode splice of (current, revision after the batch, revision before it); appends a revision by `undo`.
  - `async restore(number: int) -> dict`: appends `bytes(number)` as a revision by `restore`.
  - `async disk_changed() -> None`: called by the watcher for `document.<ext>`; accepted as a revision by `disk` when `check_written` passes against the received file, else broadcast `{"type": "native-disk-refused", "alias", "message"}` and keep serving the last revision's bytes.
  - Exceptions `NeedBaseline`, `Stale(current: int)`, `Conflict(path: Path)`.
- Produces, in `routes.py`, under `{base}` = the artifact's base path: `GET {base}/native/file` (bytes, `X-Revision`), `GET {base}/native/state`, `POST {base}/native/baseline` (body bytes), `POST {base}/native/save?base=&baseline=&token=` (body bytes; 409 `{"need": "baseline"}`, 409 `{"conflict": name}`, 400 `{"refused": message}`), `POST {base}/native/read` (`{"find", "blocks"}`), `POST {base}/native/edit` (`{"revision", "ops"}`; 409 `{"stale": current}`), `POST {base}/native/locate`, `GET {base}/native/revisions`, `POST {base}/native/undo` (`{"batch"}`), `POST {base}/native/restore` (`{"revision"}`), `GET {base}/native/conflicts/{name}`, `POST {base}/native/project`, `POST {base}/native/convert` (PR 3 artifact to native: `export_received` into `document.<ext>`, record `mode="native"`, revision 1 by `import`). Every body is capped at the received file's size limit from `received/package.py`. The routes use the page token as the server's other routes do.
- [ ] **Step 1: Write the failing tests** (`test_native_session.py` with a stub host and the real worker; `test_native_routes.py` through aiohttp's test client):
  - `test_a_save_writes_a_revision_and_tells_the_page`: base current, known baseline; a new revision, `document.docx` spliced, a `native-revision` broadcast, `content.html` not yet rewritten; after `POST native/project` (or the 30 s wait, shortened by a test setting) it holds the new text, and three saves within the wait run `project` once.
  - `test_an_unknown_baseline_is_asked_for`: 409 `{"need": "baseline"}`, then after `POST baseline` the same save succeeds.
  - `test_a_late_save_is_rebased_or_kept_as_a_conflict` (Review Focus): revision 2 by the agent changes paragraph 1; a save based on 1 changing paragraph 3 is written as revision 3 with both; another based on 1 changing paragraph 1 answers 409 `conflict`, the conflict file holds its bytes, the file is unchanged.
  - `test_an_agent_batch_flushes_locks_and_unlocks`: with a fake editor socket that answers `native-flush` with a save, the broadcast order is `native-flush`, `native-lock`, `native-revision` (owner), `native-revision` (agent), `native-unlock`; with no editor it runs without waiting 3 s.
  - `test_a_refused_batch_unlocks_and_writes_nothing`: the host refuses; `native-unlock` is broadcast, revision unchanged.
  - `test_undo_takes_one_batch_back`: two batches on different paragraphs; undo of the first leaves the second's change and gives back the first's received bytes; undo of a batch whose paragraph the owner changed after refuses naming it.
  - `test_a_file_copied_over_document_becomes_a_revision`: the watcher hook with a valid file appends a revision by `disk`; with a truncated zip, `native-disk-refused` and `GET native/file` serves the previous bytes.
  - `test_editors_are_served_offline_with_their_types` (`needs_editors`): `GET /_editors/hwp/studio/<the wasm>` has `application/wasm`; a path with `..` is 404.
  - `test_a_pr3_artifact_converts_once`: `POST native/convert` on an HTML-imported artifact with a pending edit makes `document.<ext>` holding the edit and `mode == "native"`; a second call answers 400.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces. The server changes are only construction, route registration, the static route, the watcher hook and the state field.
- [ ] **Step 4: Run them, then the whole suite against the baseline.** Expected: PASS, no new failures.
- [ ] **Step 5: Commit** `html_mcp_web/native/session.py html_mcp_web/native/routes.py html_mcp_web/server.py tests/test_native_session.py tests/test_native_routes.py`: "Owner saves, agent batches, undo and restore of a working file are ordered by revision, one at a time".

### Task 9: Agent tools, guide, CI, INSTALL and PR 1a

**Files:**
- Modify: `html_mcp_web/mcp_server.py` (tools `read_document`, `edit_document`; `guide` for a native artifact; `layout` declines one; `image` routes to the native renderer), `html_mcp_web/server.py` (`render/page` for native artifacts: headless Chrome on `/_editors/<fmt>/index.html?view=1&artifact=<alias>&page=<n>`, screenshot of that page), `plugin/hooks/guide_gate.py` (html-mcp-web's own; `guide_record.py` and `python.sh` are shared and stay: refuse Write and Edit on `document.*` and `received.*` inside a native artifact's folder)
- Create: `templates/NATIVE.md` (for the agent: the two tools, the markup, the refs, the operations, that layout is the file's, that a refusal names the block)
- Modify: `.github/workflows/tests.yml` (every job: `actions/setup-node@v4` with `node-version: 22`, cache `html-mcp-web/editors` by `editors.json`'s sha256, `python -m html_mcp_web.cli editors fetch`), `INSTALL.md` (Node 20.16+ in Inspect and Confirm, with what declining costs: Read view only for received files; `html-mcp-web editors fetch` after install and update), `README.md` (a short section under "Export to PowerPoint, Word, Hangul…": received files open in Read view and the agent edits them in place)
- Test: `tests/test_native_mcp.py`

**Interfaces:**
- Produces, `read_document(artifact: str, find: str | None = None, blocks: str | None = None) -> dict` returning `{"revision": int, "text": str}`, and `edit_document(artifact: str, revision: int, ops: list[dict]) -> dict` returning `{"revision", "batch", "changed", "notes"}`; a stale revision is an error text "the file changed since revision R (now S); read it again"; a refusal returns its message as the error. Both call the Task 8 routes through `client.request_json`, timeout 120 s.
- Produces, `guide` for a native artifact: `{"edit_file": None, "tools": ["read_document", "edit_document"], "read": [templates/README.md, templates/NATIVE.md], "consult": [templates/REVIEWER.md]}`.
- [ ] **Step 1: Write the failing tests:** `test_the_agent_reads_and_edits_a_native_document` (`needs_editors`: through the MCP server's tools against a running test server, `read_document` then `edit_document` with `replace_text`, revision + 1, `read_document` shows it); `test_a_stale_edit_says_read_again`; `test_guide_names_the_native_rules`; `test_layout_declines_a_native_artifact` (message: "a received file keeps its own layout; check it with image()"); `test_image_renders_a_native_page` (`needs_editors`, `needs_browser`: a PNG of page 1 whose top band is not blank); `test_the_hook_refuses_writing_the_working_file`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run the whole suite against the baseline.** Expected: PASS, no new failures.
- [ ] **Step 5: Commit** `html_mcp_web/mcp_server.py html_mcp_web/server.py plugin/hooks/guide_gate.py templates/NATIVE.md .github/workflows/tests.yml INSTALL.md README.md tests/test_native_mcp.py`: "The agent edits a received Word or Hangul file in place through two tools, and CI runs with Node and the editors".
- [ ] **Step 6: PR 1a.** Push the fork's `main`, open the PR to MiiKiyoshi/html-mcp-web titled "Received Word and Hangul files are edited in place by the agent, every untouched byte kept" with a body that states what holds, the round-trip table from Task 4's tests, and that the page shows the Read view until PR 1b; no Claude lines. Wait for every CI job; fix failures by new commits; merge once green.

## Phase 1b: the editors on the page

### Task 10: The editor on the page and saving

**Files:**
- Create: `html_mcp_web/static/page/native-editor.js` (mount, protocol, autosave, bars), `html_mcp_web/static/page/native-editor.css`
- Modify: `html_mcp_web/static/index.html` (an `#native-frame` iframe beside `#artifact-frame`; the Edit | Read switch in the artifact bar; the save bar), `html_mcp_web/static/page/artifact-tabs.js` (show the switch for native artifacts; Export DOCX or HWPX downloads `native/file`), `html_mcp_web/static/viewer.js` (start `native-editor.js` for native artifacts; route `native-*` socket messages to it)
- Test: `tests/test_native_browser.py`

**Interfaces:**
- Consumes: the protocol (Task 5), the routes and socket messages (Task 8).
- Produces, in `native-editor.js`, `export function nativeEditor({alias, format, frame, bar, socket, fetchJson}) -> {show(view: "edit" | "read"), close()}`:
  - load: `GET native/file`, post `load`; on `loaded`, `POST native/baseline` with the baseline bytes and keep its hash.
  - save: on `dirty`, debounce 1500 ms, then `flush`; also on `visibilitychange` to hidden, `blur` of the frame, Ctrl+S (Cmd+S on macOS) and `native-flush` (passing its token). `POST native/save`; on 409 `need`, post the cached baseline and retry once; on success the saved bytes become the next baseline. Bar texts: "Saved", "Saving…", "Not saved: <message>" with Undo last change (sends Ctrl+Z into the frame, then saves) and Reload file (loads `native/file` and drops the editor's unsaved state); a conflict: "Not saved: someone changed this paragraph meanwhile. Your version is kept" with Download.
  - `native-lock`: overlay "The agent is editing…", frame inert; `native-revision` by `agent` or `undo` or `restore` or `disk`: `GET native/file`, post `load` with `view` at the block in view before, then `highlight` the batch's blocks for 4 s; `native-unlock`: remove the overlay.
  - The agent batch bar under the editor: the last batch's notes with Undo (`POST native/undo`); Versions in the ⋯ menu lists `native/revisions` with Restore.
  - The view switch: Edit shows `#native-frame`, Read posts `native/project` and shows `#artifact-frame` (the projection); the choice is kept per artifact in `localStorage`.
- [ ] **Step 1: Write the failing tests** (`needs_browser`, `needs_editors`; Chrome and Safari through the harness):
  - `test_a_received_hangul_file_opens_in_the_editor`: the frame posts `ready` and `loaded` within 20 s; page 1 of the hangul sample shows its header text in the frame's accessibility text or the studio's text layer.
  - `test_typing_is_saved_after_a_pause`: click into the second paragraph, type `한글` (CDP `Input.imeSetComposition` steps ㅎ, 하, 한 then `Input.insertText`, as `gen/rhwp_ui.mjs`; in Safari `send_keys`), wait for "Saved"; `document.hwpx` differs from the received file only in that paragraph (`zip_report`, one block).
  - `test_the_same_for_word`: the word sample in eigenpal's editor, same assertions.
  - `test_an_agent_batch_reloads_the_editor`: with the editor open, `POST native/edit` replacing a word in another paragraph; the overlay shows then goes; the frame shows the agent's word; the bar lists the batch; Undo takes it back and the file's bytes equal those before the batch.
  - `test_a_refused_save_says_why_and_keeps_the_file`: with the splice forced to refuse (a test hook in the server's config), the bar says "Not saved:" and the file is unchanged; Reload file brings the editor back to the file.
  - `test_the_view_switch_and_export`: Read shows the projection; Export HWPX downloads bytes equal to `native/file`.
  - `test_the_editors_make_no_request_outside_the_server`: with Chrome's network log, every request during load, typing and saving is to the server's origin.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces. Keep the new code in `page/`; no file under `static/shared/` changes.
- [ ] **Step 4: Run them in Chrome and with `REVIEW_BROWSER_KIND=safari` on the Mac runner (CI).** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/static/page/native-editor.js html_mcp_web/static/page/native-editor.css html_mcp_web/static/index.html html_mcp_web/static/page/artifact-tabs.js html_mcp_web/static/viewer.js tests/test_native_browser.py`: "A received Word or Hangul file opens in its editor on the review page and every pause in typing saves it in place".

### Task 11: Comments from the editor

**Files:**
- Create: `html_mcp_web/static/page/native-comments.js`
- Modify: `html_mcp_web/static/page/native-editor.js` (forward `selection`; answer `find`), `html_mcp_web/static/page/anchors.js` (export `anchorFromQuote(doc, {quote, prefix, suffix})` built on its `rangeFromQuote`)
- Test: `tests/test_native_comments_browser.py`

**Interfaces:**
- Consumes: `anchors.js`'s `rangeFromQuote` and the anchor serialisation it already uses for text comments; `POST native/locate` (Task 8).
- Produces, in `native-comments.js`, `export function nativeComments({editor, projectionFrame, compose})`: the editor's `selection` (quote, prefix, suffix) shows the page's Comment button beside the frame; pressing it awaits `POST native/project`, then makes a `TextAnchor` through `anchorFromQuote` in the projection (kept loaded while Edit shows) and opens the existing compose box. Where the editor gives no quote (rhwp outside body paragraphs), the anchor quotes the caret's paragraph's first 80 characters. Opening a comment posts `locate` with its quote and then `view` at the returned block.
- [ ] **Step 1: Write the failing tests** (`needs_browser`, `needs_editors`): `test_a_selection_in_the_editor_becomes_a_comment` (select "예산 검토" in rhwp and "budget" in eigenpal; the thread's anchor quote is that text and resolves in the Read view); `test_opening_a_comment_shows_its_words_in_the_editor` (the editor's view moves to that block); `test_call_agent_reaches_the_agent` (Call agent with a native thread queues the press as for any artifact, `read_comments(new=True)` returns it); `test_typing_in_a_cell_survives_an_agent_batch_on_the_table` (Review Focus: type `한글` by IME into cell r1c1, then without waiting `POST native/edit` with `set_cell` on r2c1; both texts are in the file after the reload, and `hp:sz@width` is the received one).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/static/page/native-comments.js html_mcp_web/static/page/native-editor.js html_mcp_web/static/page/anchors.js tests/test_native_comments_browser.py`: "Words selected in the Word or Hangul editor are commented on as on any page, and a comment opens at its words".

### Task 12: Touch devices, memory and the builder's device checks

**Files:**
- Modify: `html_mcp_web/static/page/native-editor.js` (touch start in Read; crash marker), `html_mcp_web/static/page/native-editor.css`
- Create: `editors/checks/ipad.mjs`, `editors/checks/ime.mjs`, `editors/checks/roundtrip.mjs`
- Test: `tests/test_native_browser.py` (extend)

**Interfaces:**
- Produces: on `navigator.maxTouchPoints > 1` the native artifact opens in Read and loads the editor on the first tap on Edit. Before posting `load`, `sessionStorage["html-mcp-native-loading:<alias>"] = Date.now()`; it is removed on `loaded`; a page that starts with it set opens in Read with "The editor stopped while loading on this device; the file is shown read only. Try Edit again, or edit on a computer." and removes it.
- Produces, builder scripts (not CI), each run as `node editors/checks/<name>.mjs <server-url> <alias>` with Playwright from `editors/node_modules`: `ipad.mjs` (WebKit, `devices['iPad Pro 11 landscape']`: open, tap Edit, tap into a paragraph, `keyboard.insertText('한글')`, wait for Saved, screenshot; open `hard_hwpx` and record `performance.memory` where present and the time to `loaded`); `ime.mjs` (Chromium, CDP composition in a body paragraph and in a table cell, Ctrl+Z twice, check the file is back to its bytes); `roundtrip.mjs` (each sample through type, save, undo, save; prints `zip_report` lines).
- [ ] **Step 1: Write the failing tests:** `test_a_touch_device_starts_in_read` (Chrome with touch emulation through CDP `Emulation.setTouchEmulationEnabled` and `maxTouchPoints: 5`: Read shows; tapping Edit loads the editor); `test_a_crash_while_loading_falls_back_to_read` (set the marker, reload: Read with the message, marker gone).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement**, then run the three builder scripts against a local server on a free port (never 7380, 8770 or 21003) and keep their output for Task 14.
- [ ] **Step 4: Run the tests.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/static/page/native-editor.js html_mcp_web/static/page/native-editor.css editors/checks/ipad.mjs editors/checks/ime.mjs editors/checks/roundtrip.mjs tests/test_native_browser.py`: "On a tablet the file opens read only until the editor is asked for, and an editor that dies while loading leaves the file readable".

### Task 13: Versions, conversion from PR 3 and the user guide

**Files:**
- Modify: `html_mcp_web/static/page/menu.js` (Versions for native artifacts; Edit as file for PR 3 artifacts, calling `native/convert` after a confirmation naming that it cannot be undone), `README.md` (the Reviewing section: Edit and Read, saving, the agent's edits and their Undo, Versions, what a refusal means, the Node and editors requirement), `templates/NATIVE.md` (final wording)
- Test: `tests/test_native_browser.py` (extend)
- [ ] **Step 1: Write the failing tests:** `test_versions_restore_an_old_revision` (three saves; Restore revision 2 makes revision 5 with revision 2's bytes; the editor reloads); `test_edit_as_file_converts_a_pr3_artifact` (an HTML-imported artifact with a pending HTML edit; after the confirmation, Edit shows the file with that edit).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/static/page/menu.js README.md templates/NATIVE.md tests/test_native_browser.py`: "Every revision of a received file can be restored, and a file imported as HTML can be moved to its editor once".

### Task 14: Phase 1 verification, PR 1b and the owner's list

- [ ] **Step 1: Measure** with `editors/checks/roundtrip.mjs` and the ported `zip_report` on the PR 3 samples (word, hangul, hwp) and the hard files, for: open and save with no edit, one typed word, the spike's seven Hangul edits and Word edits by the agent, type then undo. Expected: no edit and type-then-undo give the received bytes; one word changes the main part alone, one block; every output passes `validate_editor_open_safety` (hwpx) and reopens in python-docx (docx).
- [ ] **Step 2: Run the whole suite and the device scripts** against the baseline. Expected: no new failures; `ipad.mjs` reaches Saved in WebKit.
- [ ] **Step 3: PR 1b.** Push, open "Received Word and Hangul files open in their own editors on the review page and save in place" with the measures of Step 1, wait for every CI job, fix by new commits, merge once green.
- [ ] **Step 4: Write the owner's list** (one message, in Korean, as few items as cover it), with the files written under `/home/users/orot/.cache/native-owner-check/`: open `hangul-edited.hwpx`, `hard-edited.hwpx` and `hwp-edited.hwpx` in 한글 on the Mac and say whether each opens without a warning and shows the listed edits; open `word-edited.docx` and `hard-edited.docx` in Word on the Mac, same; on the iPad in Safari, open the review page, open a received hwpx and a docx, tap Edit, type one Korean sentence in each with the iPad keyboard, and say whether it saved and nothing else changed.

## Phase 2: review (outline, expanded after phase 1 merges)

- **Task 2.0 Probe.** rhwp memos (`insertMemo`, `insertMemoReply`, `getMemoList`) and whether rhwp-studio shows and edits tracked changes in hwpx; eigenpal `getRevisions`, `acceptRevision`, `rejectRevision`, `proposeReplacement`, `proposeInsertion`, `proposeDeletion`, `insertComment`, `replyToComment`, `setCommentResolved`, and how the React editor shows revisions without the Pro review UI.
- **Task 2.1 Splicer classes.** Copy and reference classes for `w:ins`, `w:del`, `w:moveFrom`, `w:moveTo`, `w:commentRangeStart`, `w:commentRangeEnd`, `w:commentReference`, `word/comments.xml`, `commentsExtended.xml`, `commentsIds.xml`; hwpx memos and `hp:insertBegin`/`deleteBegin` if Task 2.0 finds rhwp writes them. Round trips: a proposal accepted and rejected each give the expected bytes.
- **Task 2.2 Agent proposals.** `edit_document` operations `propose_replace`, `propose_insert`, `propose_delete` (docx tracked changes by author "Agent"; hwpx falls back to an html-mcp suggestion on the thread if Task 2.0 finds no tracked changes in rhwp), and `comment_in_file` on request.
- **Task 2.2b Review panel.** A panel of ours listing the file's tracked changes and in-file comments with Accept, Reject, Accept all, Reject all, reply and resolve; changes made through the editors' automation in the frame, saved by the normal path.
- **Task 2.2c Handle anchors.** A `native` anchor kind (block ref, start and end offsets, quote) added to tex-mcp-web's shared comment code first, then copied here with its MANIFEST, so threads follow their words by ref; phase 1's text anchors are moved to it on first open.
- **Task 2.3 Threads and in-file comments.** The file's comments shown as read-only threads marked "in the file"; Write comments into file (a copy for sending: threads become `w:comment` or 메모 at their anchors), never into `document.*` without the owner asking.
- **Task 2.4 PR 2, measures and the owner's list** (Word's and Hangul's review panes show the proposals and comments).

## Phase 3: PowerPoint (outline, expanded after phase 2 merges)

- **Task 3.0 Probe.** `@pptx-editor.dev/core` and `/react` 0.9.1 (or the version then current, pinned): headless `replaceText`, `setText`, `setTableCell`, `setSlideNotes`, `addComment`, save determinism, and the React editor's chart placeholder hook; Pagus `parse` and `renderSlide` output for charts, and how to draw its SVG over the placeholder.
- **Task 3.1 Splicer for pptx.** Per-slide parts through `graft` with `PptxRules` (copy: `a:t`, `a:r`, `a:p`, `a:tc`, notes text; rewrite: none known; refuse: shapes' geometry, charts, media); the XML declaration and CRLF habits the spike saw cancel out through `N0`.
- **Task 3.2 Native slides artifacts.** Import of a received pptx as a slides artifact with `document.pptx`; projection as slide images for Read; the host walker (`s3.sh2.p0` refs) and operations `replace_text`, `set_text`, `set_cell`, `set_notes`.
- **Task 3.3 The pptx editor on the page** with Pagus chart previews, saving, live agent edits and comments anchored by slide and quote.
- **Task 3.4 PR 3, measures (one-word edit changes one `a:t`) and the owner's list** (PowerPoint on the Mac, Keynote not required).

## Self-review

- Spec coverage: three-tree splice (Tasks 2, 4), canonical forms (1), edit classes and reference tables (3), the artifact and revisions (7), the editors on the page and saving (10), live agent edits by flush, lock and reload (8, 10), undo, conflicts and versions (8, 10, 13), comments (11), the agent tools (6, 9), the bundle and Node (5, 9), offline and telemetry (5, 10), touch devices and the crash marker (12), `.hwp` through PR 3's conversion (7 keeps `import_file`'s path), PR 3 artifacts kept and converted on request (7, 8, 13), validation on every write (4), phases 2 and 3 (outlines). No gap found.
- Names checked across tasks: `graft`/`Grafted`/`Placed`, `Rules`/`DocxRules`/`HwpxRules`, `Rewrite`, `splice_package`/`Spliced`/`check_written`, `HostRunner`, `Revisions`/`Revision`, `Coordinator` and its exceptions, the routes' paths, the socket message types and the protocol message names are spelled the same wherever they appear.
- External names come from the pinned packages' `.d.ts` read on 2026-12-20 (`insertTableRow`, `deleteTableRow`, `insertTextInCellByPath`, `applyCharFormat`, `setFieldValueByName`, `getStructure`, `exportHwpx`, `RhwpEditor.getSelectionContext`, `focusTarget`, `createServerAutomationHost`, `expectedRevision`, `replaceSpan`, `insertTableRows`, `setContentControlValue`, `setFieldResult`, `setFont`, `proposeReplacement`, `insertComment`); everything else is fixed by Task 0's probe before use.
