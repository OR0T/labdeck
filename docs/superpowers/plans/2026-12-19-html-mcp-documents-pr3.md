# Documents in html-mcp-web, PR 3 (Import and patch-on-export) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A received `.docx`, `.hwpx` or `.hwp` becomes a document artifact the agent edits as HTML on the review page, and its export writes the received file back in its received format with only the changed paragraphs, cells, rows and field values rewritten and every other byte kept.

**Architecture:** A new package `html_mcp_web/received/` reads the received zip under python-hwpx's input guards, turns each paragraph, run, cell, field and object into HTML that carries its address in the received XML (`data-src`, `data-run`), and stores the imported HTML beside the received file. Export compares the edited content file with that stored HTML (one normaliser on both sides), changes only what differs in an lxml tree of the affected part, and splices the bytes of the changed elements into the received part, so every element outside them keeps its bytes. The zip is rewritten with `hwpx.patch.rewrite_package_parts`, which keeps every entry's uncompressed bytes, ZipInfo and order (it compresses each entry again), and the result is measured with `hwpx.mutation_report.project_byte_splice` before it is written. The same comparison marks the built page, so the layout check judges only what the agent changed.

**Tech Stack:** Python 3.10+, lxml, python-hwpx 7.3.2 (its `opc.security` guards, `hwp5` conversion, `patch.rewrite_package_parts`, `mutation_report.project_byte_splice`, `validate_editor_open_safety`), the stdlib `xml.parsers.expat` for byte offsets, aiohttp, headless Chrome through the existing build and layout check, pytest with `needs_browser`. PR 3 uses no python-docx API.

**Spec:** `/home/users/orot/github/labdeck/docs/superpowers/specs/2026-12-15-html-mcp-documents-design.md` ("Importing a received file", "Exporting an imported document", "Review and the agent", "Testing"). The PR 1 and PR 2 plans, whose constraints this plan carries on, are `/home/users/orot/github/labdeck/docs/superpowers/plans/2026-12-15-html-mcp-documents-pr1.md` and `2026-12-16-html-mcp-documents-pr2.md`. Read the spec and the "Calls made in this plan" section at the end before Task 1.

## Global Constraints

- Repository `/home/users/orot/github/html-mcp-web`; `origin` = MiiKiyoshi/html-mcp-web, `fork` = OR0T/html-mcp-web. Per `AGENTS.md`, work on local `main`, no task branches. Start from `4825cfe` (PR #9 merged) or later. The PR is opened from the fork's `main`; the owner (2026-12-19) lets us merge it ourselves once the owner's check in Task 15 passes, since the maintainer has not answered issue #6.
- Commit with `git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "<message>"`. No Co-authored-by or Claude lines in commits or in the PR. A message says in one sentence what now holds.
- Stage files by name; never `git add -A`, `git add .` or `git commit -a`. The five untracked owner files ending `.pre-gemini-model-20261029` are never touched. Never edit `html_mcp_web/shared/`, `html_mcp_web/static/shared/`, `tests/chrome.py` or the shared files in `plugin/hooks/`. Never touch `~/.local/share/html-mcp-web`.
- No new dependency: lxml and python-hwpx are already in `[mcp]` and `[dev]`. python-hwpx is imported inside functions; a test file that needs it starts with `pytest.importorskip("hwpx")`.
- No raster fixtures outside `docs/`. Received test files are generated in the tests with lxml and zipfile in the shapes Word and Hangul write (spec, Testing), never with python-docx or python-hwpx; pictures inside them are made with Pillow. The one exception is the `.hwp` input, which nothing else in reach can write: tests make it with python-hwpx's `to_bytes(format="hwp")`, and the owner's real `.hwp` files in Task 15 are the evidence for Hangul's own.
- Byte rule (spec Goals): every zip entry the edits did not reach keeps its exact uncompressed bytes and its ZipInfo; the part holding the edits keeps the bytes of every element outside the changed ones and is equal to the received part as canonical XML except at the edits. An export with no change returns the received file's bytes unchanged.
- Fail closed (spec anti-goal): an edit that cannot be written back safely fails the export with a message that names the block by its address and the first 40 characters of its text, and nothing is written.
- An imported document exports only to its received format; a `.hwp` comes back as `.hwpx`. No `.hwp` output.
- `html_mcp_web/document/model.py`, `docx_export.py` and `hwpx_export.py` do not change: new documents export exactly as before. Slides and reports behave exactly as before.
- Run one test with `.venv/bin/python -m pytest -n 0 <path>::<name> -v`; the suite with `.venv/bin/python -m pytest -q`. `test_the_top_bar_is_one_row_at_every_width_and_the_artifacts_tabs_scroll` and `test_a_long_svg_label_wraps_to_its_width` already fail at baseline.
- Prose in docs and messages has no em or en dashes.

## Review Focus

- A Word sentence split by Word into many runs of equal look (rsid splits): the agent sees one `data-run` span over the group, and editing one word in it rewrites only that group's runs; the paragraph's other runs keep their XML (tests in Tasks 5 and 11).
- An agent that rewraps an untouched imported paragraph across source lines, or copies a received paragraph to make a similar new one: the rewrap is no change, and the copy (a repeated `data-src`) is a new paragraph cloned from the first, not a second claim on it (tests in Task 4 and Task 11).
- A paragraph the agent edits that holds a bookmark, a comment range, a page-number field or a footnote reference: each mark keeps its XML and its order among the rewritten runs; removing one fails the export naming the paragraph (tests in Tasks 11 and 12).
- Received text and names holding `<`, `&`, `"` and control characters: the HTML escapes them, the page shows them as text, and an unchanged round trip writes the received bytes (tests in Tasks 5 and 7).
- A Hangul run made bold where the header has no bold twin of its character shape: one `hh:charPr` is appended with the next id and `itemCnt` raised, a second such edit reuses it, and the edited paragraph loses its `hp:linesegarray` while its neighbours keep theirs (tests in Task 12).

---

### Task 1: Reading a received file under guards

**Files:**
- Create: `html_mcp_web/received/__init__.py` (a docstring only), `html_mcp_web/received/package.py`, `html_mcp_web/received/address.py`
- Create: `tests/received.py` (helpers), `tests/test_received_package.py`

**Interfaces:**
- Produces, in `package.py`:
  - `class ReceivedFileError(ValueError)`: every failure caused by the received file or by an edit that cannot be written back.
  - `sniff(data: bytes) -> str`: `"hwp"` for the OLE2 magic `d0cf11e0a1b11ae1`, `"hwpx"` for a zip whose `mimetype` entry is `application/hwp+zip`, `"docx"` for a zip whose `[Content_Types].xml` names `/word/document.xml`; else `ReceivedFileError("not a .docx, .hwpx or .hwp file")`.
  - `MAX_PART_BYTES = hwpx.opc.security.MAX_XML_BYTES` (64 MiB), read at call time.
  - `parse_xml(data: bytes, part: str) -> etree._Element`: `hwpx.opc.security.guard_xml_bytes(data, part_name=part, max_xml_bytes=MAX_PART_BYTES)` (its own default is bound when python-hwpx loads, so a test narrows ours), then lxml with `etree.XMLParser(resolve_entities=False, no_network=True, load_dtd=False, huge_tree=False, remove_blank_text=False)`, then `guard_xml_depth(root, part_name=part)`. A python-hwpx `HwpxSecurityError` or an `etree.XMLSyntaxError` becomes `ReceivedFileError(f"{part}: {error}")`.
  - `class Package`: `Package.open(data: bytes) -> Package` reads through `hwpx.opc.security.ArchiveReader(io.BytesIO(data), duplicates="reject")`; `.data: bytes`, `.format: str`, `.names: list[str]`, `.read(name: str) -> bytes`, `.xml(name: str) -> etree._Element` (parsed once, cached), `.main: str` (`word/document.xml`, or the first section of `Contents/content.hpf`'s spine), `.sections: list[str]` (hwpx spine order; `[main]` for docx), `.relationships(part: str) -> dict[str, tuple[str, str, bool]]` (docx: rId to type, target resolved against the part's folder, external), `.manifest() -> dict[str, str]` (hwpx: `opf:item` id to href).
  - `convert_hwp(data: bytes) -> tuple[bytes, dict[str, dict[str, int]]]`: `hwpx.HwpxDocument.open(data)` under `warnings.catch_warnings()` (the `Hwp5ConversionWarning`s are the report, not noise), then `(doc.to_bytes(), {"unconverted": …, "dropped": …, "damaged": …})` as plain dicts from `doc.conversion_report`. `hwpx.errors.Hwp5Error` becomes `ReceivedFileError(f"not a readable HWP 5.0 file: {error}. A password-protected Word file is an OLE file too; remove its password in Word")`.
- Produces, in `address.py`:
  - `@dataclass(frozen=True) Address(part: str, path: tuple[int, ...], last: int | None = None)`: `path` counts element children only (comments and processing instructions are skipped); `last` is set for a group of sibling runs, `path[-1]` to `last` inclusive.
  - `format_address(address: Address, main: str) -> str` and `parse_address(text: str, main: str) -> Address`. Syntax: the main part is left out (`/1/0/37`); another part is named before `#` (`word/header1.xml#/0/1`); a run group ends `/3-5`. A malformed address raises `ReceivedFileError(f'"{text}" is not an address of the received file')`.
  - `element_children(element) -> list[etree._Element]`, `element_at(root, path) -> etree._Element` (raises the same error when the path does not resolve), `path_of(element) -> tuple[int, ...]`.
- Produces, in `tests/received.py` (every later task uses them):
  - `word_docx(body: str, *, styles: str = "", numbering: str = "", header: str | None = None, footer: str | None = None, media: dict[str, bytes] = {}, rels: str = "", section: str = DEFAULT_SECT) -> bytes`. Parts are written as Word writes them: `<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\r\n` and the root on one line declaring Word's namespaces in Word's order (`wpc mc o r m v wp14 wp w10 w w14 w15 wpg wpi wne wps`) with `mc:Ignorable="w14 w15 wp14"`; zip order `[Content_Types].xml`, `_rels/.rels`, `word/document.xml`, `word/_rels/document.xml.rels`, the media, `word/styles.xml`, `word/numbering.xml`, `word/header1.xml`, `word/footer1.xml`, `docProps/core.xml`, `docProps/app.xml`, all deflated.
  - `hangul_hwpx(section: str, *, header: str = HEADER, media: dict[str, bytes] = {}, sections: list[str] | None = None) -> bytes`. Parts as Hangul writes them: `<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>`, every part on one line, `hs:sec` declaring `ha hp hp10 hs hc hh hhs hm hpf dc opf ooxmlchart hwpunitchar epub config`; zip order `mimetype` (stored, first), `version.xml`, `Contents/header.xml`, `Contents/section0.xml`, `Preview/PrvText.txt`, `settings.xml`, `META-INF/container.rdf`, `Contents/content.hpf`, `META-INF/container.xml`, `META-INF/manifest.xml`, `BinData/*` stored. `HEADER` is a literal trimmed from the header python-hwpx's skeleton carries, retyped on one line in Hangul's attribute order, with `hh:charProperties itemCnt="3"` (charPr 0 plain 10 pt, 1 bold, 2 red) and `hh:paraProperties`, `hh:styles` (바탕글), `hh:numberings` with one numbering.
  - `SECT_PR`: the `hp:secPr` run Hangul puts in the first paragraph, A4 `width="59528" height="84189"` with margins `left="8504" right="8504" top="5668" bottom="4252" header="4252" footer="4252"`.
  - `entries(data: bytes) -> dict[str, tuple[zipfile.ZipInfo, bytes]]`.
- [ ] **Step 0: Prepare the workspace.** `cd /home/users/orot/github/html-mcp-web && git fetch origin && git status --short && git merge --ff-only origin/main`; only the five owner files are untracked. `.venv/bin/python -m pytest -q -rf 2>&1 | grep -E "^FAILED|^ERROR| passed| failed" > /tmp/html-mcp-baseline-pr3.txt`: the two known failures only.
- [ ] **Step 1: Write the failing tests** in `tests/test_received_package.py`:
  - `test_the_helpers_write_files_word_and_hwpx_read`: `sniff(word_docx("<w:p/>")) == "docx"`; `sniff(hangul_hwpx(f"<hp:p …>{SECT_PR}</hp:p>")) == "hwpx"`, and that file passes `hwpx.validate_editor_open_safety` with no `blocking_package_errors` and `reopen_ok`.
  - `test_addresses_round_trip`: `parse_address("/1/0/37", "word/document.xml") == Address("word/document.xml", (1, 0, 37))`; `"word/header1.xml#/0/1"` names that part; `"/0/2/3-5"` has `path=(0, 2, 3)`, `last=5`; `format_address` gives the text back; `"x"`, `"/a"`, `"/3-1"` raise matching `is not an address`. `path_of(element_at(root, (1, 0)))` is `(1, 0)` with a comment and a processing instruction standing before them.
  - `test_hostile_archives_are_refused`, parametrized, each raising `ReceivedFileError`: a member named `../evil.xml`; one named `C:/evil.xml`; two entries named `word/document.xml`; a member whose declared ratio passes the limit (monkeypatch `hwpx.opc.security.MAX_ZIP_COMPRESSION_RATIO` to `10.0`, member of 100 kB of zeros); more entries than the limit (monkeypatch `MAX_ZIP_ENTRIES` to 5); a zip member with the encryption flag; bytes that are not a zip (`b"PK\x03\x04broken"`); an empty file.
  - `test_hostile_xml_is_refused`, parametrized: `document.xml` holding `<!DOCTYPE w:document [<!ENTITY x SYSTEM "file:///etc/passwd">]>` (matches `DTD`); the billion-laughs entity chain; 300 nested `w:sdt` (matches `depth`); a part over the limit (monkeypatch `html_mcp_web.received.package.MAX_PART_BYTES` to 1000); malformed XML. Each raises `ReceivedFileError` naming `word/document.xml`, and no file was read from outside the zip.
  - `test_relationships_name_external_targets_without_fetching_them`: a hyperlink relationship with `TargetMode="External"` to `http://127.0.0.1:9/x` comes back as `(type, "http://127.0.0.1:9/x", True)`, and no socket is opened (monkeypatch `socket.socket.connect` to fail the test).
  - `test_a_hwp_file_converts_and_reports`: an `.hwp` made in the test with `hwpx.HwpxDocument.new()` and `to_bytes(format="hwp")` gives `sniff == "hwp"`; `convert_hwp` returns hwpx bytes that `sniff` calls `"hwpx"` and a report with the three keys. `b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(600)` raises matching `password-protected Word file`.
  - `test_mutated_files_fail_only_as_received_file_errors`: 300 seeded mutations (`random.Random(7)`) of a small `word_docx` and a small `hangul_hwpx` (flip 1 to 8 bytes anywhere, or truncate) each either open and parse every XML part, or raise `ReceivedFileError`; nothing else is raised.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_received_package.py -v`. Expected: FAIL, no module `html_mcp_web.received`.
- [ ] **Step 3: Implement** to the interfaces. `Package.open` maps `HwpxSecurityError`, `zipfile.BadZipFile`, `zlib.error`, `EOFError` and `KeyError` to `ReceivedFileError`. Never resolve a target outside the zip and never fetch one.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/__init__.py html_mcp_web/received/package.py html_mcp_web/received/address.py tests/received.py tests/test_received_package.py`: "A received docx, hwpx or hwp is read under python-hwpx's input guards and fails only with a message".

### Task 2: Splicing changed elements into a received part

**Files:**
- Create: `html_mcp_web/received/splice.py`
- Test: `tests/test_received_splice.py`

**Interfaces:**
- Consumes: `parse_xml`, `ReceivedFileError`, `path_of`, `element_children` (Task 1).
- Produces:
  - `@dataclass(frozen=True) Span(start: int, tag_end: int, end: int)`: byte offsets of an element, its start tag ending at `tag_end`.
  - `element_spans(data: bytes) -> dict[tuple[int, ...], Span]`, one expat pass over the bytes. The start is `CurrentByteIndex` at the start event. Expat reports an end event at two different places (probed while planning: for `<p:b x="1>2"/>` it reports the index after the tag, for `</c>` the start of the end tag), so neither is trusted alone. The start tag is scanned from its start to the first `>` outside a quoted attribute value; a start tag ending `/>` is the whole element, and any other element ends at the `>` after the end event's index.
  - `class PartEdit`: `PartEdit(data: bytes, part: str)` parses with `parse_xml` and records each element's old path; `.root`; `.changed(element)` (the element is written whole); `.retagged(element)` (only its start tag changes); `.added(element)` (called after the caller inserted it); `.remove(element)` (detaches it and records it); `.to_bytes() -> bytes`.
  - `to_bytes`: serialise the edited root once with `etree.tostring(root)` (no declaration) and index it with `element_spans`; then build the output from the received bytes by edits that do not overlap: a changed element's old span becomes its new span's bytes; a retagged element's old start tag becomes its new start tag; a removed element's old span is cut; a run of added siblings is inserted after the old span of the nearest earlier sibling that was received, else after the old parent's start tag. An edit inside a changed or removed element is dropped, since the outer one carries it. Then the result must equal the edited tree as canonical XML (`etree.tostring(…, method="c14n2")` of both), else `ReceivedFileError("the patched part … differs from the edit; nothing was written")`. The XML declaration and everything before the root stay as received.
- [ ] **Step 1: Write the failing tests:**
  - `test_spans_cover_each_element_by_bytes`: on `'<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>\r\n<a xmlns:p="u"><p:b x="1>2"/><c>가나</c><d/></a>'.encode()`, the spans of `(0,)`, `(1,)` and `(2,)` slice exactly `<p:b x="1>2"/>`, `<c>가나</c>` (bytes, the Hangul text being six of them) and `<d/>`.
  - `test_an_untouched_edit_returns_the_bytes`: `PartEdit(data, "x").to_bytes() == data` for that part and for a `word_docx` document part.
  - `test_a_changed_element_is_the_only_bytes_that_move`: change the text of `<c>` in a part whose other elements use single-quoted attributes, `&#160;` and `<e></e>`; the output equals the input before and after `<c>`'s span byte for byte, and the quoting, the character reference and the empty-element form of the others are kept.
  - `test_added_removed_and_retagged_elements`: insert two elements after `<c>`, remove `<d/>`, set an attribute on the root's first child's start tag only (`retagged`); the bytes outside those places are the input's; the output parses and its canonical form equals the edited tree's.
  - `test_new_elements_take_the_parts_prefixes`: an element added as `etree.SubElement(parent, "{u}n")` is written `<p:n/>` with no namespace declaration of its own.
  - `test_the_check_refuses_a_splice_that_lost_the_edit`: with `element_spans` monkeypatched to shift one span by a byte, `to_bytes` raises `ReceivedFileError` matching `differs from the edit`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_received_splice.py -v`. Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces. Expat is given only bytes that passed `parse_xml`, so it never meets a DTD.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/splice.py tests/test_received_splice.py`: "Changed elements are spliced into a received part, every other element keeping its bytes".

### Task 3: The received file in the artifact and the config

**Files:**
- Create: `html_mcp_web/received/record.py`
- Modify: `html_mcp_web/config.py` (`ArtifactConfig.received`, `add_artifact`)
- Test: `tests/test_received_record.py`, `tests/test_config.py`

**Interfaces:**
- Produces:
  - `ArtifactConfig.received: str | None = None`, the key `received` in `from_dict` and `to_dict` (written after `content`). Valid only with `layout: document` and a template and content; it ends `.docx` or `.hwpx`; it sits in the content's folder. Messages: `artifact {alias!r} received applies to document artifacts with a template`, `… received must name a .docx or .hwpx file`, `… received must sit in the content's folder`.
  - `add_artifact(config_path: Path, alias: str, artifact: dict[str, Any], port: int = DEFAULT_PORT) -> Path`: creates the config as `create_config` does when there is none, else loads it, refuses an alias it has (`artifact {alias!r} already exists`), validates the whole config with the new entry through `Config.from_dict` and writes it with `yaml.safe_dump(…, sort_keys=False)`.
  - In `record.py`: `RECORD = "received.json"`; `@dataclass ImportRecord(format: str, received: str, source_name: str, sha256: str, converted_from_hwp: bool, conversion_report: dict | None, imported_at: str, content: str)`, `content` being the content file exactly as the import wrote it; `write_record(folder: Path, record: ImportRecord) -> None` (JSON, `ensure_ascii=False`, indent 1) and `read_record(folder: Path) -> ImportRecord`, which raises `ReceivedFileError(f"{folder / RECORD} is missing or damaged; import the file again")`; `check_received(folder: Path, record: ImportRecord) -> bytes`, the received file's bytes, or `ReceivedFileError(f"{record.received} changed since it was imported; import it again")` when its sha256 differs.
- [ ] **Step 1: Write the failing tests:** in `tests/test_config.py`, `test_a_received_file_belongs_to_a_document_with_a_template` (valid entry round-trips through `to_dict`; each refusal above with its message) and `test_add_artifact_creates_or_extends_the_config` (no config: written with the port; existing config: its other artifacts and keys kept; a repeated alias refused; a file of another artifact's folder refused by the folder rule). In `tests/test_received_record.py`, `test_the_record_round_trips_and_guards_the_received_file`: written and read back equal; a changed byte in the received file raises matching `changed since it was imported`; a missing record raises matching `import the file again`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces. `cli.cmd_config` needs no change: `to_dict` carries the key.
- [ ] **Step 4: Run them, then `tests/test_config.py` and `tests/test_cli.py` whole.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/config.py html_mcp_web/received/record.py tests/test_config.py tests/test_received_record.py`: "A document artifact can name the file it was imported from, kept with a record of the import".

### Task 4: The imported HTML and what counts as changed

This task fixes the vocabulary both importers write and both exporters read. It is format-blind and is tested on HTML written by hand.

**Files:**
- Create: `html_mcp_web/received/markup.py`, `html_mcp_web/received/diff.py`
- Test: `tests/test_received_diff.py`

**Interfaces:**
- The vocabulary (KITS 12.6 in Task 14 states it for the agent):
  - `<p data-src="A" style="…">` a paragraph; `style` holds only `text-align`, `margin-left`, `text-indent` and `margin-top` as the import writes them.
  - `<span data-run="A" style="…">` a run or a group of runs (A may end `/i-j`); `style` holds only `font-weight: 700|400`, `font-style: italic|normal`, `text-decoration: underline|none`, `color: #RRGGBB`, `font-size: <n>pt`, `vertical-align: super|sub`, in that order. Inside it, text, `<br>` (a line break) and `<span data-tab></span>` (a tab); `b`, `strong`, `i`, `em`, `u`, `sup`, `sub` and a style-only `span` may wrap text the agent restyles.
  - `<span data-src="A" data-locked="KIND">shown text</span>` a locked item; `<p data-src="A" data-locked="tracked change">` a paragraph locked whole (Task 7), read as a `Locked` block; `<img data-src="A" data-locked="picture" src="media/….png" style="width: …pt; height: …pt">` a picture. KIND is one of `bookmark`, `comment`, `footnote`, `endnote`, `field`, `link`, `page break`, `section settings`, `tracked change`, `picture`, `drawing`, `text box`, `chart`, `OLE object`, `equation`, `form control`, `mark`, `table` (a table's place in a paragraph that holds text).
  - `<span data-src="A" data-field="text" data-name="…" data-placeholder="…" data-choices='["…"]'>value</span>` a fill-in field; `<input type="checkbox" data-src="A" data-field="checkbox" data-name="…" checked>` a checkbox.
  - `<span data-label>1.</span>` a list label the import computed for the page (Task 8); never compared and never exported.
  - `<table data-src="A">`, `<tr data-src="A">`, `<td data-src="A" colspan rowspan>` holding blocks; `<header data-src="A">` and `<footer data-src="A">` holding paragraphs; `body data-page="W H T R B L HD FT"` in mm.
- Produces, in `markup.py`:
  - Writers that escape every received string (`html.escape`, `quote=True` in attributes): `text_html(text: str) -> str` ("\t" to the tab span, "\n" to `<br>`), `run_html(src: str, marks: Marks, inner: str) -> str`, `paragraph_html(src: str, style: dict[str, str], inner: str) -> str`, `locked_html(src: str, kind: str, shown: str) -> str`, `picture_html(src: str, file: str, width: float, height: float) -> str`, `field_html(src: str, value: str, name: str = "", placeholder: str = "", choices: list[str] | None = None) -> str`, `checkbox_html(src: str, checked: bool, name: str = "") -> str`, `label_html(text: str) -> str`.
  - `@dataclass(frozen=True) Marks(bold: bool = False, italic: bool = False, underline: bool = False, color: str = "000000", size: float = 10.0, script: str | None = None)`, with `css() -> str` and `Marks.from_css(style: str, base: Marks) -> Marks`, which raises `ReceivedFileError` for any other property.
  - The reading model: `Text(text: str)`, `Tab()`, `Break()`, `Piece(item: Text | Tab | Break, marks: Marks, run: str | None)` (`run` is the enclosing `data-run`, None for text outside every span), `Locked(src: str, kind: str, html: str)`, `Field(src: str, kind: str, value: str | bool, choices: list[str] | None)`, `Para(src: str | None, style: str, items: list[Piece | Locked | Field], text: str, canonical: str)`, `Cell(src, span: tuple[int, int], blocks, canonical)`, `Row(src, cells, canonical)`, `TableBlock(src, rows, canonical)`, `Story(src: str | None, blocks: list[Para | TableBlock | Locked])`, `Content(title: str, page: str, body: Story, header: Story | None, footer: Story | None)`.
  - `read_content(html_text: str) -> Content` through `template_content.ContentParser`. Text is taken exactly as written, entity references decoded, except that a newline in the source and the spaces and tabs around it read as one space (an agent rewrapping a line changes nothing; a real break is `<br>`). An element outside the vocabulary inside a paragraph raises `ReceivedFileError` naming the paragraph. A block without `data-src` other than `p` and `tr` raises `ReceivedFileError(f"a new {tag} cannot be added to an imported document; add paragraphs or rows")`.
- Produces, in `diff.py`:
  - `@dataclass Change(kind: str, what: str, src: str | None, anchor: str | None, text: str)`: kind `changed`, `added` or `deleted`; what `paragraph`, `row`, `table`, `field` or `checkbox`; `anchor` is the received block a new one follows (None: first in its container, given by `src` of the container).
  - `@dataclass Diff(changes: list[Change], unchanged: set[str], locked_edited: set[str], errors: list[str])`.
  - `compare(content_html: str, imported_html: str) -> Diff`, per container (body, header, footer, each cell; rows per table): the addresses must appear in the imported order (`"{where}: {label} moved; an imported document keeps its blocks in their received order: delete it and write it again where it belongs"`); a missing one is `deleted`; a block without `data-src`, or the second and later copies of an address (copy-paste), is `added`, cloned later from its own address or else from the block before it; a block whose canonical form differs is `changed`; a field or checkbox whose value alone differs is a `field` or `checkbox` change and leaves its paragraph unchanged; a changed paragraph `style` is an error (`"… its alignment, indent or spacing changed; an imported paragraph keeps the received paragraph's format"`); a locked item that is missing, repeated, out of its received order or changed goes into `locked_edited` and errors; a row whose cells differ in number or spans from the imported row is an error (`"… its cells changed shape; an imported table keeps its columns and merges"`). `unchanged` holds every address whose block equals the imported one.
- [ ] **Step 1: Write the failing tests** in `tests/test_received_diff.py`, on a hand-written imported body of three paragraphs, a 2 × 2 table, a header, a field and a checkbox:
  - `test_nothing_changed_is_no_change`: the same HTML gives no change and no error; so does the body with every untouched paragraph rewrapped over three indented source lines (Review Focus).
  - `test_a_changed_run_changes_its_paragraph_only`: a word changed in paragraph 2 gives one `Change("changed", "paragraph", "/0/1", …)`; paragraphs 1 and 3 and every cell are in `unchanged`.
  - `test_new_and_deleted_paragraphs_and_rows`: a `<p>` without address after paragraph 1 is `added` with `anchor="/0/0"`; a copy of paragraph 3 placed after it is `added` with `src="/0/2"` while paragraph 3 itself is unchanged (Review Focus); paragraph 2 removed is `deleted`; a `<tr>` without address of two cells is an added row.
  - `test_field_and_checkbox_values_are_changes_of_their_own`: a new field value and a cleared checkbox give a `field` and a `checkbox` change and no paragraph change.
  - `test_what_cannot_be_written_back_is_an_error`, parametrized with each message above: paragraphs swapped; a locked bookmark deleted; a locked item's text edited; a paragraph's `text-align` changed; a cell removed from a row; `<ul>` added; a `style` holding `font-family`; a `<a href>` inside a run.
  - `test_text_is_escaped_and_read_back`: `text_html('a<b & "c"\td\ne')` reads back as pieces `Text('a<b & "c"')`, `Tab()`, `Text("d")`, `Break()`, `Text("e")`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces. The canonical form of a block is its parsed tree written with attributes sorted, `data-label` spans dropped, text normalised as above and run styles in the fixed order.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/markup.py html_mcp_web/received/diff.py tests/test_received_diff.py`: "An imported document's HTML names where each part came from, and its edits are found by comparing it with the HTML the import wrote".

### Task 5: Importing a Word file

**Files:**
- Create: `html_mcp_web/received/docx_import.py`
- Test: `tests/test_docx_import.py`

**Interfaces:**
- Consumes: Tasks 1 and 4.
- Produces:
  - `@dataclass Imported(html: str, media: dict[str, bytes], page: str, report: list[str])`: the inner HTML of the content's `body` (header, footer and blocks; Task 9 writes the document around it), the pictures by file name under `media/`, the `data-page` value and the import report's lines.
  - `import_docx(package: Package, title: str) -> Imported`. Body children of `w:body` in order (a block `w:sdt` or `w:customXml` is a container: its paragraphs and tables are imported in its place with their own addresses); `w:p` becomes a paragraph, `w:tbl` a table; `w:sectPr` of the body and of a paragraph's `w:pPr` is never shown.
  - Runs: a run is plain when its children are only `w:rPr`, `w:t`, `w:tab`, `w:br` without `w:type` or with `textWrapping`, `w:cr` and `w:lastRenderedPageBreak`. Consecutive plain runs whose `w:rPr` are equal in canonical XML are one span whose address is the group (Review Focus). A run with any other child is one locked item: `w:drawing` with `wp:inline` and a `pic:pic` is `picture`, with `wp:anchor` `drawing` (or `text box` when it holds `wps:txbx`, `chart` when it holds `c:chart`), `w:pict` `drawing`, `w:object` `OLE object`, `w:footnoteReference` and `w:endnoteReference` their kinds showing the note's number, `w:commentReference` `comment`, `w:br w:type="page"` `page break`, `w:sym` `mark`.
  - Paragraph children other than runs: `w:bookmarkStart`, `w:bookmarkEnd`, `w:commentRangeStart`, `w:commentRangeEnd`, `w:proofErr`, `w:permStart`, `w:permEnd` are empty locked items of kind `bookmark`, `comment` or `mark`; `w:hyperlink` and `w:fldSimple` are `link` and `field` showing their text; `w:ins`, `w:del`, `w:moveFrom`, `w:moveTo` are `tracked change` showing their text (`del` and `moveFrom` struck through by CSS); `m:oMath` and `m:oMathPara` are `equation`; `w:smartTag` and `w:customXml` show their runs as one `mark`; anything unknown is `mark`. A complex field (`w:fldChar begin` to its `end`, nested ones counted) that is not a form field is one `field` item over its run range, showing its result text.
  - Displayed marks: from `w:docDefaults`, the paragraph style's `basedOn` chain, the run style's chain and the run's own `w:rPr` (`w:b`, `w:i`, `w:u` not `none`, `w:color` not `auto`, `w:sz` in half points, `w:vertAlign`); a toggle whose `w:val` is `0` or `false` is off. Paragraph style: `w:jc` (`left`/`start`, `center`, `right`/`end`, `both`/`distribute` to justify), `w:ind` left and firstLine/hanging in twips to pt, `w:spacing w:before` to `margin-top`.
  - Tables: `w:gridSpan` is `colspan`; `w:vMerge w:val="restart"` starts a `rowspan` that counts the `w:vMerge` continuations below in the same grid column, which are not written; `w:gridBefore` and `w:gridAfter` positions are left empty. A nested table is imported in its cell.
  - Pictures: the `a:blip r:embed` target, read from the zip, is written as `media/<sha256 first 16 hex>.<ext>` for PNG, JPEG, GIF, BMP and WebP (format sniffed from the bytes with Pillow, never from the zip name); any other format (EMF, WMF, TIFF) is a `picture` locked item without `src`, shown as a box labelled `picture (EMF)`. External image targets are never fetched and show as `picture (linked)`. Size from `wp:extent` in EMU to pt.
  - Page: the first section's `w:sectPr` (the first paragraph-level one in body order, else the body's): `w:pgSz` and `w:pgMar` in twips to mm, header and footer distances from `w:header` and `w:footer`.
  - Header and footer: the first section's `w:headerReference w:type="default"` and footer of the same type, imported from their parts with addresses naming the part. The report counts every other header and footer as kept and not shown.
  - Report lines: paragraphs, tables, cells, pictures shown, and each locked kind with its count; for example `"12 paragraphs, 1 table of 6 cells, 2 pictures; locked: 2 bookmarks, 1 text box"`.
- [ ] **Step 1: Write the failing tests** (no browser; documents from `word_docx`):
  - `test_paragraphs_and_runs_carry_their_addresses_and_look`: a paragraph `w:jc="center"` with runs "Plain ", bold "Bold" (via a character style whose `w:b` is set), red 14 pt "Red" gives `<p data-src="/0/0" style="text-align: center">` and three spans with `data-run` `/0/0/1`, `/0/0/2`, `/0/0/3` and the styles `font-weight: 700` and `color: #FF0000; font-size: 14pt`.
  - `test_runs_word_split_are_one_span` (Review Focus): twelve runs of equal `w:rPr` differing only in `w:rsidR` give one span `data-run="/0/0/1-12"`.
  - `test_tabs_breaks_and_escaped_text`: runs holding `a<b & "c"`, a `w:tab`, a `w:br` and a control character give the escaped text, the tab span and `<br>`; the control character is left out of the page only.
  - `test_marks_and_locked_objects_keep_their_place`: a paragraph with a bookmark around a run, a comment range and reference, a footnote reference, a page field (`fldChar` begin, `instrText PAGE`, separate, result "3", end), a hyperlink, an inline PNG picture, an anchored text box, an EMF picture and an equation gives, in order, the locked items of the kinds listed, the PNG written to `media/` with its bytes and shown at its size, the EMF as a box without `src`.
  - `test_tables_keep_merges`: a 3 × 3 table with a `gridSpan="2"` cell and a `vMerge` restart over two rows gives the right `colspan` and `rowspan`, no cell for the continuation, and a nested table inside the last cell.
  - `test_tracked_changes_show_as_locked_marks`: `w:ins` and `w:del` give `tracked change` items showing their text.
  - `test_page_header_and_footer_come_from_the_first_section`: Letter size `w:pgSz w:w="12240" w:h="15840"` with margins 1440 and header 720 gives `data-page="215.9 279.4 25.4 25.4 25.4 25.4 12.7 12.7"`; the default header's paragraph has an address in `word/header1.xml`; a first-page header is counted in the report and not shown.
  - `test_nothing_outside_the_media_folder_is_written`: a relationship target `../../x.png` and a picture named `../x.png` in the zip still give a `media/<hash>.png` name.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces, writing through Task 4's writers only.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/docx_import.py tests/test_docx_import.py`: "A received Word file is read into HTML whose paragraphs, runs, cells and objects name their place in it".

### Task 6: Word fill-in fields and checkboxes

**Files:**
- Modify: `html_mcp_web/received/docx_import.py`
- Test: `tests/test_docx_import.py`

**Interfaces:**
- An inline `w:sdt` (a child of a paragraph) whose `w:sdtPr` holds `w14:checkbox` is a checkbox (checked by `w14:checked w14:val` `1` or `true`); one with `w:text`, `w:date`, `w:comboBox`, `w:dropDownList` or no type element is a text field whose value is its content's text (the choices of a `w:dropDownList` or `w:comboBox` in `data-choices`); `w:showingPlcHdr` gives an empty value and the shown text in `data-placeholder`; any other kind (`w:picture`, `w:docPartObj`, `w:citation`, `w:bibliography`, `w:group`, `w15:repeatingSection`) is locked `field`. `data-name` is `w:alias` or else `w:tag`.
- A legacy form field (`w:fldChar begin` holding `w:ffData`): `w:textInput` is a text field whose value is the result runs' text (`w:maxLength` kept for the export's check); `w:checkBox` is a checkbox checked by `w:checked` (any value but `0` or `false`), else `w:default`; `w:ddList` is a text field with its `w:listEntry` values as choices and the entry `w:result` names as value. `data-name` is `w:name`.
- A field's address is its `w:sdt`, or the run holding its `fldChar begin`.
- [ ] **Step 1: Write the failing tests:** `test_content_controls_become_fields` (plain text control "홍길동" named `성명`; one showing its placeholder "이름을 입력하세요"; a dropdown of 가, 나, 다 on 나; a checkbox control checked); `test_legacy_form_fields_become_fields` (FORMTEXT with result "2026", FORMCHECKBOX unchecked with `w:default w:val="1"` and `w:checked w:val="0"`, FORMDROPDOWN on entry 1); `test_a_block_content_control_is_a_container` (a block `w:sdt` around two paragraphs imports them with addresses through it); `test_an_unknown_control_is_locked` (a `w:docPartObj` control).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then the whole file.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/docx_import.py tests/test_docx_import.py`: "Word's content controls, legacy form fields and checkboxes become fields the agent and the owner fill".

### Task 7: Importing a Hangul file

**Files:**
- Create: `html_mcp_web/received/hwpx_import.py`
- Test: `tests/test_hwpx_import.py`

**Interfaces:**
- Consumes: Tasks 1 and 4; `Imported` from Task 5.
- Produces: `import_hwpx(package: Package, title: str) -> Imported`, every section of the spine in order.
  - A `hp:p` is a paragraph; a run's children are items in order: `hp:t` gives text, its `hp:lineBreak` and `hp:tab` children a break and a tab, `hp:nbSpace` U+00A0, other children of `hp:t` (`hp:fwSpace`, `hp:hyphen`, `hp:markpenBegin`/`End`, `hp:titleMark`) locked `mark`; `hp:secPr` and `hp:ctrl` holding `hp:colPr` are `section settings`; `hp:ctrl` holding `hp:header` or `hp:footer` is not shown in the body; `hp:footNote`, `hp:endNote` show their number; `hp:autoNum`, `hp:newNum`, `hp:pageNumCtrl`, `hp:pageHiding`, `hp:bookmark`, `hp:indexmark` and any other control are `field` or `mark`; a `hp:fieldBegin` other than `CLICK_HERE` and its `hp:fieldEnd` are empty `field` items with the text between them editable as ordinary text; `hp:pic` is `picture` (its `binaryItemIDRef` read through the manifest; formats as in Task 5); `hp:rect`, `hp:ellipse`, `hp:line`, `hp:arc`, `hp:polygon`, `hp:curve`, `hp:connectLine`, `hp:container` are `drawing`, or `text box` when they hold `hp:drawText`; `hp:ole` `OLE object`; `hp:chart` `chart`; `hp:equation` `equation` showing its script; `hp:btn`, `hp:radioBtn`, `hp:comboBox`, `hp:listBox`, `hp:edit`, `hp:scrollBar` `form control`.
  - A paragraph holding a Hangul tracked change (`hp:insertBegin`, `hp:insertEnd`, `hp:deleteBegin`, `hp:deleteEnd` in its text) is one locked `tracked change` paragraph: `<p data-src="A" data-locked="tracked change">` with its text, which the diff treats as a locked item.
  - Spans: a run whose children are only text is a span; consecutive such runs of one `charPrIDRef` are one group. Items of a run holding controls stand in the run's span, the controls as nested locked items. Displayed marks come from the `hh:charPr` at the position `charPrIDRef` names in `hh:charProperties` (Hangul finds definitions by place, python-hwpx's known traps): `hh:bold`, `hh:italic`, `hh:underline type` not `NONE`, `textColor`, `height` / 100 pt, `hh:supscript`, `hh:subscript`. Paragraph style from the `hh:paraPr` at its place: `hh:align horizontal`, `hh:margin` `left` and `intent` (from the `hp:switch/hp:case` branch when present), `prev`.
  - Tables: `hp:tbl` cells placed by `hp:cellAddr`, spans from `hp:cellSpan`; the table is a block of its own right after the paragraph holding it; that paragraph is written only when it holds text or other items, with the table as a locked `table` item at its place, and is otherwise left out, the table's address passing through it.
  - 누름틀: `hp:fieldBegin type="CLICK_HERE"` and the `hp:fieldEnd` whose `beginIDRef` is its `id`, in the same paragraph: a text field whose value is the text between them, `data-name` the field's `name`, `data-placeholder` its `hp:stringParam name="Direction"`. One whose end lies in another paragraph is locked `field`. `hp:checkBtn` is a checkbox checked when `value="CHECKED"`, named by `caption` or else `name`.
  - Page: the first section's `hp:pagePr` and `hp:margin` in HWPUNIT (mm = value × 25.4 / 7200); width and height are swapped when `landscape="NARROWLY"`; Hangul starts the body at `top + header` (PR 2, call 6), so the page's top margin is `top + header` and its header distance `top`, and likewise at the foot.
  - Header and footer: the first section's `hp:header` and `hp:footer` of `applyPageType` `BOTH`, else `ODD`; the others are counted in the report.
- [ ] **Step 1: Write the failing tests** (documents from `hangul_hwpx`):
  - `test_the_first_paragraph_keeps_its_section_settings_locked`: `<hp:p id="0" …><hp:run charPrIDRef="0">{SECT_PR}<hp:ctrl><hp:colPr …/></hp:ctrl><hp:t>제목</hp:t></hp:run></hp:p>` gives one span holding two `section settings` items and the text `제목`; `data-page` is `210.0 297.0 35.0 30.0 30.0 30.0 20.0 15.0` for `SECT_PR`.
  - `test_runs_take_their_look_from_the_place_their_id_names`: a header whose charPr ids are written out of place order still gives the look of the definition at the named place.
  - `test_text_controls_and_escapes`: `hp:lineBreak`, `hp:tab`, `hp:nbSpace`, text `a<b & "c"` and an `hp:fwSpace` give a break, a tab, U+00A0, the escaped text and a locked `mark`.
  - `test_tables_stand_after_their_paragraph`: a paragraph holding only a 2 × 3 table with a `rowSpan="2"` cell writes no `<p>` and a table with the spans; one holding "표 1" and a table writes the paragraph with a `table` item, then the table.
  - `test_click_here_fields_and_checkboxes`: a 누름틀 named `성명` holding "홍길동", an empty one whose Direction is "이름", and a `hp:checkBtn value="CHECKED" caption="동의"` give two fields and a checked checkbox.
  - `test_a_tracked_change_locks_its_paragraph`, `test_pictures_are_extracted` (a PNG `BinData` item shown at its `hp:curSz`), `test_header_and_footer_come_from_the_first_section` (a `BOTH` header with a page number shown, an `EVEN` footer counted), `test_landscape_pages_turn` (`NARROWLY` swaps).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/hwpx_import.py tests/test_hwpx_import.py`: "A received Hangul file is read into HTML, its 누름틀 and checkboxes as fields".

### Task 8: List labels on the page

**Files:**
- Create: `html_mcp_web/received/labels.py`
- Modify: `html_mcp_web/received/docx_import.py`, `html_mcp_web/received/hwpx_import.py` (each paragraph's label goes first in it as `label_html`)
- Test: `tests/test_received_labels.py`

**Interfaces:**
- `class Counter`: `next(definition: str, level: int, start: int) -> list[int]` counts per definition and level, resetting deeper levels when a level steps.
- `number_text(value: int, format: str) -> str` for Word formats `decimal`, `decimalZero`, `upperRoman`, `lowerRoman`, `upperLetter`, `lowerLetter`, `ganada` (가나다…하), `chosung` (ㄱㄴㄷ…ㅎ), `decimalEnclosedCircle` (① to ⑳, then decimal), `none`, and Hangul formats `DIGIT`, `CIRCLED_DIGIT`, `ROMAN_CAPITAL`, `ROMAN_SMALL`, `LATIN_CAPITAL`, `LATIN_SMALL`, `HANGUL_SYLLABLE`, `HANGUL_JAMO`, `CIRCLED_HANGUL_SYLLABLE`; any other is decimal.
- `docx_labels(package: Package) -> Callable[[etree._Element], str | None]`: a paragraph's label from its `w:numPr` (direct, else its style's chain), the `w:num`'s `w:abstractNumId`, `w:lvlOverride/w:startOverride`, the level's `w:numFmt`, `w:lvlText` (`%1` to `%9`) and `w:start`. A `bullet` level shows its `w:lvlText`, a Symbol-font private-use character (U+F000 to U+F0FF) as `•`.
- `hwpx_labels(package: Package) -> Callable[[etree._Element], str | None]`: a paragraph whose `hh:paraPr` has `hh:heading type="NUMBER"` or `"OUTLINE"` takes the `hh:paraHead` of its level (`level + 1`) in the numbering `idRef` names (the section's `outlineShapeIDRef` for OUTLINE), its text with `^1` to `^7` replaced; `BULLET` shows the `hh:bullet` `char`.
- The labels are for the page only: approximate where Word or Hangul number in ways the HTML cannot see (`w:numRestart`, `hp:newNum`).
- [ ] **Step 1: Write the failing tests:** `test_number_formats` (each format at 1, 3 and 14); `test_word_list_labels` (a two-level list `%1.` decimal and `%2)` ganada: labels `1.`, `가)`, `나)`, `2.`, `가)`; a `w:startOverride` of 5; a bullet level with U+F0B7 shows `•`); `test_hangul_list_labels` (numbering `^1.` DIGIT and `^2.` HANGUL_SYLLABLE; an OUTLINE heading through the section's outline numbering; a bullet `●`); `test_labels_are_not_compared` (a content with its labels removed is unchanged under `compare`).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then `tests/test_docx_import.py` and `tests/test_hwpx_import.py`.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/labels.py html_mcp_web/received/docx_import.py html_mcp_web/received/hwpx_import.py tests/test_received_labels.py`: "Numbered and bulleted paragraphs of a received file show their labels on the page".

### Task 9: `html-mcp-web import`

**Files:**
- Create: `html_mcp_web/received/importer.py`
- Modify: `html_mcp_web/cli.py` (the `import` subcommand; the init build moved into `_build_main(builder: Path, content: Path, main: Path) -> None`, which `cmd_init` and `cmd_import` call)
- Test: `tests/test_received_importer.py`, `tests/test_cli.py`

**Interfaces:**
- Consumes: Tasks 1, 3, 5 to 8.
- Produces:
  - `class NeedsConfirmation(ReceivedFileError)` with `.lines: list[str]`.
  - `import_file(project_dir: Path, config_path: Path, data: bytes, file_name: str, alias: str | None = None, folder: str | None = None, accept_loss: bool = False, port: int = DEFAULT_PORT) -> dict[str, Any]`, returning `{"alias", "folder", "config", "report": list[str]}`. Steps: `sniff`; for `hwp`, `convert_hwp`, then without `accept_loss` raise `NeedsConfirmation` whose lines are `"The .hwp file is converted to .hwpx and comes back as .hwpx."`, then one line per non-empty kind (`"not converted: <kind> × <n>"`, `"dropped: …"`, `"damaged: …"`), or `"The converter reports nothing else lost."`; the alias defaults to the file's stem, the folder to `artifacts/<alias_file_name(alias)>`, which must not exist or be empty (`"{folder} already holds files; give another --folder"`); write `received.<fmt>` (the converted bytes for `.hwp`), `media/*`, `content.html` (`<!doctype html>`, `<meta charset="utf-8">`, `<title>` the stem, `body data-lang="ko"` when the text holds Hangul else `en`, and `data-page`), `received.json`; then `add_artifact` with `{"layout": "document", "main": f"{folder}/document.html", "template": "neutral-document", "content": f"{folder}/content.html", "received": f"{folder}/received.{fmt}"}`. A failure removes everything this call wrote and leaves the config as it was.
  - `html-mcp-web import <file> [--name ALIAS] [--folder DIR] [--accept-loss] [--port N]` in the project folder (the config found from it, else created there with `--port`): prints the import report, builds the main file with `_build_main`, prints the config path; prints the loss lines and `"Run again with --accept-loss to import it."` and exits 2 for an unconfirmed `.hwp`; prints a `ReceivedFileError` and exits 1.
- [ ] **Step 1: Write the failing tests:** `test_an_import_writes_the_artifact_and_its_record` (a docx: the folder holds the five kinds of file, the record's sha256 is the received file's, the config names it, and `compare(content, record.content)` is empty); `test_a_hwp_import_needs_the_owners_word` (no `accept_loss`: `NeedsConfirmation` with the first line above and nothing written; with it: `received.hwpx` and `converted_from_hwp` true); `test_a_failed_import_leaves_nothing` (a damaged docx leaves no folder and the config unchanged); `test_an_existing_folder_or_alias_is_refused`; in `tests/test_cli.py`, `test_import_command` (browser: `main(["import", str(file)])` in a fresh folder exits 0 and builds `artifacts/<stem>/document.html`; an `.hwp` exits 2 printing `--accept-loss`).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then `tests/test_cli.py`.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/importer.py html_mcp_web/cli.py tests/test_received_importer.py tests/test_cli.py`: "html-mcp-web import makes a document artifact from a received docx, hwpx or, once the loss is accepted, hwp".

### Task 10: The page of an imported document and its layout check

**Files:**
- Modify: `html_mcp_web/template_content.py` (`DocumentContent.page`, from `body[data-page]`), `html_mcp_web/kits/__init__.py` (`document_assets`), `html_mcp_web/document/build.py`, `html_mcp_web/document/skeleton.css`, `html_mcp_web/static/layout-check.js`
- Test: `tests/test_document_template.py`, `tests/test_document_browser.py`

**Interfaces:**
- `data-page` is eight numbers in mm (`width height top right bottom left header footer`); another value stops the build (`body data-page is eight lengths in mm: width height top right bottom left header footer`). The build then writes a `<style data-page>` after the skin that sets `section.page` to the size, `.page-body` and `.page-header`/`.page-footer` to the margins and distances, `#report-flow` to the text width, and `@page { size: Wmm Hmm }`.
- A folder holding `received.json` beside the content is an imported document: the build reads the record, runs `compare(content, record.content)`, stops with the joined `errors` (or the `ReceivedFileError` of `read_content`) as its message, so the agent learns before the owner presses Export, and otherwise sets `data-received` on every block whose address is in `unchanged` and `data-locked-edited` on each locked item in `locked_edited`, before writing the blocks. The pour keeps both on each part of a cut block (it clones elements with their attributes).
- An imported document draws no math: `kits.document_assets` gains `math: bool = True`, and the build passes `math=False` for it, so a `$` in received text stays a dollar sign (KITS 6.1 does not apply; 12.6 says so). Every other caller is unchanged.
- `layout-check.js`: `addError` and `addWarning` drop a finding whose element is, or lies inside, an element carrying `data-received`; each `[data-locked-edited]` adds the error `page N locked KIND "…" was edited; undo the edit: the export keeps it as received`.
- `skeleton.css` gives the vocabulary its look, the builder's call (spec, left to the builder): a locked item is an inline box with a 1px dashed grey border and grey text, a picture keeps its size, `[data-locked="tracked change"]` of a deletion is struck through, a field has a light yellow ground and shows `attr(data-placeholder)` in grey while empty, `[data-tab]` is an `inline-block` 2em wide, `[data-label]` stands before the text with a 0.5em gap.
- [ ] **Step 0: Keep the reference.** Before any change, build `examples/neutral-document/content.html` with `build_document` and copy the built HTML to `/tmp/html-mcp-pr3-example.html`.
- [ ] **Step 1: Write the failing tests:** `test_a_received_page_size_sets_the_page` (template test: Letter `data-page` gives `section.page` 215.9 × 279.4 mm in the built page's `style[data-page]`); `test_a_bad_page_value_stops_the_build`; browser tests `test_the_layout_check_judges_only_what_the_agent_changed` (an imported document whose received paragraph wastes its last line and an agent's new paragraph that does too: only the new one's error is reported) and `test_an_edit_inside_a_locked_box_fails_the_layout_check`; `test_an_edit_that_cannot_be_written_back_stops_the_build` (paragraphs swapped: the build fails with the diff's `moved` message); `test_received_dollars_stay_text` (browser: a received paragraph `가격 $100, 할인 $20` builds with no `.katex` element and its text intact); `test_new_documents_carry_none_of_it` (the example document's built page has no `style[data-page]`, no `data-received` and still its math).
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then `tests/test_document_template.py`, `tests/test_document_browser.py` and `tests/test_report_template.py`.** Expected: PASS. Build the example again and `cmp` it with `/tmp/html-mcp-pr3-example.html`: equal.
- [ ] **Step 5: Commit** `html_mcp_web/template_content.py html_mcp_web/kits/__init__.py html_mcp_web/document/build.py html_mcp_web/document/skeleton.css html_mcp_web/static/layout-check.js tests/test_document_template.py tests/test_document_browser.py`: "An imported document is drawn on its received page size, and the layout check judges only what the agent changed".

### Task 11: Exporting an imported Word file

**Files:**
- Create: `html_mcp_web/received/export.py`, `html_mcp_web/received/docx_patch.py`
- Test: `tests/test_docx_patch.py`

**Interfaces:**
- Consumes: Tasks 1 to 6.
- Produces, in `export.py` (both formats; Task 12 adds hwpx):
  - `export_received(folder: Path, content_path: Path, out_path: Path) -> dict[str, Any]`: `read_record`, `check_received`, `compare(content, record.content)`; any `errors` raise `ReceivedFileError("\n".join(errors))`; no change: the received bytes are written as they are; else the format's patcher returns the replaced parts, `hwpx.patch.rewrite_package_parts(received, replacements)` makes the package, `Package.open` reads it back and parses every replaced part, and `hwpx.mutation_report.project_byte_splice(data=…, changed_part_names=sorted(replacements), byte_identical=False, open_safety=None, source=received)` must report `preservation.untouched_part_payloads.changed == 0`. Only then are the bytes written. Returns `{"path", "format", "changes": [asdict(change)…], "parts": sorted(replacements), "mutation_report": report.to_dict(), "notes": [...]}`; the notes read like `"2 paragraphs changed, 1 added, 1 deleted; 3 fields filled; word/document.xml rewritten, every other part kept as received"`.
- Produces, in `docx_patch.py`: `patch_docx(package: Package, content: Content, imported: Content, diff: Diff) -> dict[str, bytes]`, one `PartEdit` per part a change reaches, every address resolved to its element before any element moves.
  - Edits are made at the smallest element, never the whole paragraph: in a changed paragraph, `w:pPr`, every locked item and every run kept as received stay in the tree untouched (so their bytes are kept), runs that change are `remove`d, and new runs are inserted at their places and `added`. A paragraph is `changed` whole only when it is new. The runs are written from the pieces in content order: a piece of a span equal to the imported span keeps the received run or group XML as it is; otherwise consecutive pieces of one look become one `w:r` whose `w:rPr` is a copy of the received run's (the span's run, else the run before it in the paragraph, else after it, else the cloned paragraph's first run, else none), without the `w:rsid*` attributes of the `w:r`, with each mark that differs from the received run's displayed marks set: `w:b`, `w:i` (`w:val="0"` to turn one off), `w:u w:val="single"` or `"none"`, `w:color`, `w:sz` (and `w:szCs` when the received one had it), `w:vertAlign`, placed in `RPR_ORDER`. Text is `w:t xml:space="preserve"` (cleaned with `document.writing.clean`), a tab `w:tab`, a break `w:br`; `w:lastRenderedPageBreak` is dropped from rewritten runs.
  - `RPR_ORDER = ("rStyle", "rFonts", "b", "bCs", "i", "iCs", "caps", "smallCaps", "strike", "dstrike", "outline", "shadow", "emboss", "imprint", "noProof", "snapToGrid", "vanish", "webHidden", "color", "spacing", "w", "kern", "position", "sz", "szCs", "highlight", "u", "effect", "bdr", "shd", "fitText", "vertAlign", "rtl", "cs", "em", "lang", "eastAsianLayout", "specVanish", "oMath")`, `w:rPrChange` last (ECMA-376 `CT_RPr`).
  - An added paragraph is a copy of the paragraph its `Change.src` or anchor names, keeping `w:pPr` without `w:sectPr` and dropping `w14:paraId` and `w14:textId`, with runs written as above; it goes after the anchor's element (or first in its container). A deleted paragraph is removed, unless it holds a locked item or a `w:sectPr` or is the last paragraph of a cell (`"… cannot be deleted: it holds …"`).
  - Rows: an added row copies the received row its anchor names, each cell's `w:tcPr` kept and its paragraphs built from the new cell's paragraphs; it is refused when that row or the new place is crossed by a `w:vMerge`, or the cell count differs. A deleted row is refused when a `w:vMerge` enters or leaves it. A deleted table (its address gone) is removed with its paragraphs, unless it holds a locked item.
  - Fields: a content control's value replaces its `w:sdtContent` runs by one run with the first content run's `w:rPr` (`w:rStyle w:val="PlaceholderText"` removed) and removes `w:showingPlcHdr` when the value is not empty; a dropdown's value must be one of its choices. A checkbox control sets `w14:checked` and the run's text to the `w14:checkedState` or `w14:uncheckedState` character (`2612`/`2610` by default). A FORMTEXT replaces its result runs (between `separate` and `end`) and refuses a value past `w:maxLength`; a FORMCHECKBOX sets `w:checked w:val="1"` or `"0"`, adding it after `w:size`/`w:sizeAuto` when missing; a FORMDROPDOWN sets `w:result`.
- [ ] **Step 1: Write the failing tests** (no browser; each imports a `word_docx`, edits the content text in the test, exports):
  - `test_an_unchanged_import_exports_the_received_bytes`: the output file's bytes equal the received file's.
  - `test_one_changed_cell_moves_only_its_paragraph` (spec, Testing): change one word in a cell. Every entry but `word/document.xml` has the same `ZipInfo` fields (`filename`, `compress_type`, `date_time`, `external_attr`, `extra`) and uncompressed bytes; the order of entries is the received one; `word/document.xml` equals the received bytes before and after the span of that cell's paragraph, and both, with that paragraph removed, are equal as canonical XML. The result opens with `Package.open` and imports again with the new word.
  - `test_runs_keep_their_xml_unless_edited` (Review Focus): in a paragraph of a 12-run group (one of them holding `&#160;` and a single-quoted attribute) and a bold run, editing a word of the bold run leaves the 12 runs' bytes as received and writes the bold run's `w:rPr` with the received `w:rFonts` and `w:lang`.
  - `test_restyled_text_sets_only_what_differs`: wrapping a word of a plain run in `<b>` writes three runs, the middle with `w:b`; making a red span's colour `#0000FF` changes only `w:color`; the `w:rPr` children stand in `RPR_ORDER`.
  - `test_marks_keep_their_place_in_an_edited_paragraph` (Review Focus): editing the text around a bookmark, a comment range and a PAGE field keeps each one's XML in order; removing the bookmark span fails with the paragraph's address and text.
  - `test_new_paragraphs_and_rows_copy_their_neighbours`: an added paragraph after a list item copies its `w:pPr` with `w:numPr`, has no `w14:paraId` and no `w:sectPr`; a copied paragraph (repeated address) becomes a second paragraph like the first; an added row copies the row above.
  - `test_what_cannot_be_written_back_fails_and_writes_nothing`, parametrized: deleting the paragraph holding a `w:sectPr`; deleting a cell's only paragraph; adding a row under a `vMerge`; a FORMTEXT value past its `maxLength`; a dropdown value outside its list; the received file changed since import. Each raises `ReceivedFileError` naming the block, and `out_path` does not exist.
  - `test_fields_and_checkboxes_write_only_their_value`: each kind of Task 6 filled; the paragraph's other runs keep their bytes; the placeholder control loses `w:showingPlcHdr`.
  - `test_received_text_survives_a_round_trip` (Review Focus): a paragraph holding `<`, `&`, `"`, `&#160;` and a tab, edited elsewhere in the document, keeps its bytes.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement** to the interfaces.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/export.py html_mcp_web/received/docx_patch.py tests/test_docx_patch.py`: "An imported Word file exports with only its changed paragraphs, rows and fields rewritten".

### Task 12: Exporting an imported Hangul file

**Files:**
- Create: `html_mcp_web/received/hwpx_patch.py`
- Modify: `html_mcp_web/received/export.py` (dispatch on the record's format; the Hangul check)
- Test: `tests/test_hwpx_patch.py`

**Interfaces:**
- Produces: `patch_hwpx(package: Package, content: Content, imported: Content, diff: Diff) -> dict[str, bytes]`, the same rules as Task 11 in Hangul's XML:
  - Edits are made at the smallest element, as in Task 11: an `hp:t` or a run is replaced or added, never the whole paragraph, so kept runs and controls keep their bytes. A changed paragraph's runs are written from the items in content order: pieces of an unchanged span keep the received runs; other consecutive pieces of one character shape are one `hp:run charPrIDRef` holding one `hp:t` (text, `hp:tab` without attributes, `hp:lineBreak`, U+00A0 as `hp:nbSpace`); a locked item inside a span stays in a run of its received run's `charPrIDRef` at its place. The paragraph's `hp:linesegarray` is removed (python-hwpx known traps: Hangul draws new text into the stale line slots otherwise); other paragraphs keep theirs.
  - Character shapes: a piece whose marks differ from its received run's takes a copy of that run's `hh:charPr` with `hh:bold`, `hh:italic`, `hh:underline` (`type="BOTTOM" shape="SOLID"` with the text colour), `textColor`, `height` (pt × 100) and `hh:supscript`/`hh:subscript` set as the marks say. When `hh:charProperties` holds a definition equal to it in canonical XML apart from `id`, that one's place is used; else it is appended last with `id` = the number of definitions, and `itemCnt` is raised (`Contents/header.xml` becomes a replaced part).
  - An added paragraph copies the attributes of the paragraph it is cloned from (`paraPrIDRef`, `styleIDRef`, `merged`) with `pageBreak="0"`, `columnBreak="0"` and a fresh `id` (the lowest positive integer no `hp:p` of the part uses), and none of its controls, `hp:secPr` or `hp:linesegarray`. A deleted paragraph is refused when it holds a locked item, the section settings or is the last of a cell's `hp:subList`; a deleted table is removed with its paragraph when that paragraph holds nothing else.
  - Rows: an added row copies the received row above it as Hangul inserts one (each cell an empty cell of its format: its first paragraph's shape and first run's character shape, new paragraph ids); every later cell's `hp:cellAddr rowAddr` rises by one and the table's `rowCnt` with it (`retagged`). It is refused when a cell's `rowSpan` crosses the place. A deleted row lowers them likewise and is refused when a `rowSpan` crosses it.
  - Fields: a 누름틀's value replaces the items between its `hp:fieldBegin` and `hp:fieldEnd` by one text piece in the character shape of the first of them (else of the begin's run) and sets the begin's `dirty="1"` when the value is not empty; the paragraph's `hp:linesegarray` is removed, since its text changed. A checkbox sets `hp:checkBtn value` to `CHECKED` or `UNCHECKED` (`retagged`).
  - The Hangul check in `export_received`: `hwpx.validate_editor_open_safety(data)` must have no `blocking_package_errors` and `reopen_ok`, else `ReceivedFileError("the hwpx failed Hangul's open check: …")`, as Export HWPX does (PR 2).
- [ ] **Step 1: Write the failing tests** (documents from `hangul_hwpx`):
  - `test_an_unchanged_import_exports_the_received_bytes` and `test_one_changed_cell_moves_only_its_paragraph` as in Task 11, on `Contents/section0.xml`; `mimetype` stays first and stored.
  - `test_an_edited_paragraph_drops_only_its_line_cache` (Review Focus): two paragraphs with `hp:linesegarray`, the second edited: the first keeps its bytes, the second has none, and a run of the second the edit did not reach (holding `&#160;` and a single-quoted attribute) keeps its bytes.
  - `test_a_new_look_appends_one_character_shape` (Review Focus): bolding a word of a charPr-0 run appends a definition with `id="3"` and `itemCnt="4"`, `Contents/header.xml` otherwise byte for byte as received before and after `hh:charProperties`; bolding a second word reuses it; making a run of charPr 0 bold where charPr 1 is the bold twin points it at 1 and appends nothing.
  - `test_the_section_settings_stay_in_the_first_paragraph`: editing the first paragraph's text keeps `hp:secPr` and `hp:colPr` first in its first run; deleting it fails.
  - `test_new_paragraphs_take_fresh_ids` and `test_rows_are_added_and_deleted_with_their_addresses` (a 3 × 2 table: a row added under row 0 makes `rowCnt="4"` and later `rowAddr` 2 and 3; a row under a `rowSpan="2"` cell is refused).
  - `test_click_here_fields_and_checkboxes_write_only_their_value`: the field's text and `dirty="1"`; the filled field's paragraph has no `hp:linesegarray`; the checkbox's `value`; the paragraph's other runs keep their bytes.
  - `test_a_hwp_import_exports_as_hwpx`: an `.hwp` imported with `accept_loss` and edited exports an hwpx that passes the check.
  - `test_a_file_the_check_refuses_is_not_written` as in PR 2.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then `tests/test_docx_patch.py`.** Expected: PASS.
- [ ] **Step 5: Commit** `html_mcp_web/received/hwpx_patch.py html_mcp_web/received/export.py tests/test_hwpx_patch.py`: "An imported Hangul file exports with only its changed paragraphs, rows and fields rewritten, and passes Hangul's open check".

### Task 13: Export and Import on the page and over HTTP

**Files:**
- Modify: `html_mcp_web/server.py`, `html_mcp_web/static/index.html`, `html_mcp_web/static/page/export.js`, `html_mcp_web/static/page/artifact-tabs.js`
- Create: `html_mcp_web/static/page/import.js`
- Test: `tests/test_received_routes.py`, `tests/test_document_browser.py`

**Interfaces:**
- `ArtifactRuntime.state()` gains `"received": "docx" | "hwpx" | None` (the suffix of `config.received`).
- The docx and hwpx routes, for an artifact with `received`: the other format is a 400 `an imported document exports only to its received format, {fmt}`; an `out` that resolves into the artifact's folder onto `received.*` or `received.json` is a 400 `out must not overwrite the received file`; the write is `_written_whole` around `lambda url, out, project_dir: export_received(folder, content_file, out)` (no Chrome, no `pdf_lock`); the download carries the export's `notes` in `X-Export-Notes` as now. New documents are unchanged.
- `POST /import?name=<alias>&accept_loss=0|1`, its body the file's bytes (the server's `client_max_size` of 64 MiB is the cap), the header `X-File-Name` percent-encoded; in `OWNER_ONLY`. It runs `import_file` in an executor, then `await self.apply_config()`, which builds the new artifact as it builds any whose main file is missing (`_create_artifacts`). Answers: 200 `{"alias", "report"}`; 409 `{"needs_confirmation": true, "lines": [...]}` for an `.hwp` without `accept_loss`; 400 with the message of any other `ReceivedFileError`.
- Menu: `#download-docx-btn` is shown when `layout === "document"` and `received` is null or `"docx"`, `#download-hwpx-btn` likewise for `"hwpx"`. A new `<button id="import-btn" class="download-btn" type="button" role="menuitem" data-label="Import DOCX, HWPX or HWP" title="Make a document artifact from a received Word or Hangul file">Import DOCX, HWPX or HWP</button>` with a hidden `<input id="import-file" type="file" accept=".docx,.hwpx,.hwp">`, shown to the owner only. `import.js` exports `attachImport({ project })`: posts the file; on 409 shows the lines in `confirm()` and posts again with `accept_loss=1` when accepted; on success opens `?artifact=<alias>`; on 400 shows the message in `#export-notes`.
- [ ] **Step 1: Write the failing tests:** in `tests/test_received_routes.py` (browser, through `serve_project` and `call`): `test_an_imported_document_exports_only_its_format` (the docx export writes the patched file and its notes; hwpx export 400; `out` of `artifacts/x/received.docx` 400; the download's body equals the received bytes when nothing changed); `test_the_page_imports_a_file` (POST a docx: 200 and the config holds the artifact, `/state` lists it; an `.hwp`: 409 with lines, then 200 with `accept_loss=1`; a damaged file: 400 and nothing written; a non-owner request: 403). In `tests/test_document_browser.py`: `test_the_menu_offers_only_the_received_format` and `test_the_import_button_is_in_the_menu`.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run them, then `tests/test_docx_export.py`, `tests/test_hwpx_export.py`, `tests/test_server.py`.** Expected: PASS.
- [ ] **Step 5: Commit** the five files and both tests: "An imported document exports to its received format from the menu, and a received file can be imported from the page".

### Task 14: What the agent reads

**Files:**
- Modify: `templates/KITS.md`, `guidelines/neutral-document/GUIDELINE.md`, `templates/neutral-document/README.md`, `templates/README.md`, `README.md`, `INSTALL.md`

- [ ] **Step 1: KITS.md.** 1.3 gains one sentence: an imported document's runs carry the received look as data (12.6). Add 12.6 **An imported document keeps the received file's look and structure.** in the file's clause form, saying: the vocabulary of Task 4 and what each attribute is; edit the text inside a run's span, or write new text next to it, which takes that run's look; restyle a word only with `b`, `i`, `u`, `sup`, `sub` or a span's `font-weight`, `font-style`, `text-decoration`, `color`, `font-size`; never change, move or remove `data-src`, `data-run` or a locked item, and never edit inside one; add a paragraph as a `<p>` without `data-src` next to the received paragraph it should look like, and a row as a `<tr>` without `data-src` of as many cells; fill a field by writing its span's text, a checkbox by `checked`; blocks keep their received order; no math is drawn, so `$` is text (6.1 does not apply); no class, skin rule or other style; and the export fails, naming the block, on anything it cannot write back. 12.7 **Export of an imported document writes back only what changed**, in two sentences, naming the received format only.
- [ ] **Step 2: GUIDELINE.md.** A new Article 7 "An imported document": follow KITS 12.6 and 12.7; the received file's layout is Word's or Hangul's, so do not reword received text to clear a layout finding (the check judges only changed blocks); keep a form's own numbering and blanks; answer the owner's comments by editing text, never by restyling.
- [ ] **Step 3: The other files.** `templates/neutral-document/README.md`, which `guide` lists for every document whether or not the project sets a guideline: a section "An imported document" holding the rules of Step 2 in short and pointing to KITS 12.6. `templates/README.md`: a document can come from a received file through `html-mcp-web import` or the menu's Import, and exports back to that format only. `README.md`: Import beside the exports, with the command. `INSTALL.md`: python-hwpx also reads received `.hwpx` and `.hwp` files.
- [ ] **Step 4: Check.** `grep -nP '\x{2014}|\x{2013}'` on the changed files prints nothing; `.venv/bin/python -m pytest -n 0 tests/test_template_content.py tests/test_skin_contract.py -q` passes.
- [ ] **Step 5: Commit** the six files: "The kits and the guideline tell the agent how to edit an imported document".

### Task 15: Whole suite, the owner's real files, and the PR

- [ ] **Step 1:** `.venv/bin/python -m pytest -q`. Expected: no failure beyond `/tmp/html-mcp-baseline-pr3.txt`.
- [ ] **Step 2:** `git status --short` shows only the five owner files; `git log --format='%an <%ae>%n%b' origin/main..main | grep -ci "co-authored\|claude"` prints 0.
- [ ] **Step 3: Samples** in `/tmp/html-mcp-import-samples/`: for each of the test generators' richest docx and hwpx (paragraphs, a merged table, a field, a checkbox, a bookmark, a picture), an `.hwp` from python-hwpx, import, change one paragraph, one cell, one field and one checkbox, add a paragraph and a row, and export.
- [ ] **Step 4: Stop for the owner.** Ask the owner for three to five real received forms (Word and Hangul, one `.hwp`) and to check, after we import, edit and export each:
  - each export opens in Word or Hangul without a repair prompt;
  - only the edited paragraphs, cells, fields and checkboxes differ, and the rest (numbering, tab stops, borders, headers, footers, pictures, text boxes) looks as received;
  - an edited Hangul paragraph has no letters drawn over one another;
  - a filled 누름틀 and content control show the value, not the prompt, and a checkbox shows its state;
  - a bold word made in a Hangul file is bold in the same face and size;
  - the `.hwp`'s conversion lines matched what was lost.
  Fix what the owner reports, with a test beside the owning task's tests, before going on.
- [ ] **Step 5, after the owner's go-ahead:** `git push fork main`, then `gh pr create -R MiiKiyoshi/html-mcp-web --head OR0T:main --title "Documents: import a received docx, hwpx or hwp and export only what changed" --body-file <draft>`. The body links issue #6 and PRs #7 and #8, says what PR 3 holds, answers the issue's questions 4 and 5 as decided here (the KITS 1.3 exception for imported runs; the page's Import route, owner only), notes that no dependency is added, says the owner checked real files in Word and Hangul, and carries no Claude footer. Merge with `gh pr merge <n> -R MiiKiyoshi/html-mcp-web --merge` (owner's standing word of 2026-12-19), then `git fetch origin && git merge --ff-only origin/main`.

## Calls made in this plan

Each was left open by the spec or the maintainer; each is the plan's call.

1. Changed means different from the HTML the import wrote, compared in the content file with one normaliser, not the built page against the received XML. The pour's lines, hyphens and the build's text marking would flag untouched paragraphs. This departs from the spec's "compares the built page"; the split-paragraph merge it describes is not needed. Cost if wrong: an edit made only in the built page (none exists today) would be missed.
2. The import's HTML is stored whole in `received.json`, with the received file's sha256, instead of re-imported at export. A later version of the importer cannot then turn unchanged blocks into changes. Cost: one file per artifact the agent must not edit (KITS 12.6 says so; a damaged record fails the export).
3. Addresses are element-child index paths from the part's root, the main part left unnamed, a run group as `/i-j`. They never change, since export reads the received file, never an edited one. Cost: long tables give long paths (a few tokens each).
4. Byte splice, not serialisation: lxml edits the tree, and the bytes of changed elements are spliced into the received part, checked by canonical XML against the tree. lxml alone would requote attributes and expand references in untouched elements. Cost: a splicer to maintain (Task 2), guarded by the canonical check.
5. The zip is written by python-hwpx's public `rewrite_package_parts` for both formats. It compresses every entry again, so "copies every other entry as it is" is read as same uncompressed bytes, same ZipInfo and same order; the probe's zip came from Python's own `zipfile`, which says nothing about Word's or Hangul's compressed streams. The private `_patch_zip_entries` would keep the records but is not public API. Cost: a binary diff of the two files shows every entry changed, and a docx passes through hwpx code; the preservation check fails the export if a later python-hwpx changes payloads.
6. The change report is python-hwpx's `MutationReport` for both formats, made by `project_byte_splice` against the received bytes, beside our own list of changes. The spec names `MutationReport` for hwpx and "the same list for docx". Cost: none known.
7. Runs Word split with equal formatting are one span over the group; a span edited writes one run in the group's first run's look. Cost: the rsids of that group are lost, which Word does not need.
8. Paragraph format is never written: a changed paragraph `style` fails the export. Only runs, text, fields and rows change. Cost: an alignment the owner wants changed is done in Word or Hangul.
9. New blocks: paragraphs and rows only, cloned from the received neighbour (or from the address they copy); a new table, list or figure fails. New cells, columns and merges fail. Rows are refused where a vertical merge crosses. Cost: these edits need the office program.
10. Tracked changes: Word's `w:ins`, `w:del` and moves are locked marks inside an editable paragraph; a Hangul paragraph holding track-change marks is locked whole, since its deleted text sits inside the same `hp:t`. Cost: such a Hangul paragraph cannot be edited until the changes are accepted in Hangul.
11. Hyperlinks, simple fields and complex fields other than form fields are locked; their text cannot be edited. Cost: a link's text needs the office program.
12. Headers and footers: only the first section's default (Word) or BOTH/ODD (Hangul) header and footer are shown and editable; the others stay as received and are counted in the report. Cost: a first-page or even header cannot be edited.
13. Pictures are extracted under names we make (`media/<sha256 prefix>.<ext>`, format sniffed by Pillow), never zip names; EMF, WMF and linked pictures are labelled boxes; no external target is fetched. Cost: a vector logo shows as a box.
14. Hostile input: python-hwpx's `ArchiveReader` (duplicate names refused), `guard_xml_bytes` (DTD and size) and `guard_xml_depth`, then lxml without entities, DTD or network, for Word files too; received text and names are escaped, and the import writes no `href` and no `src` but its own media files. Cost: a real Word file nested deeper than 256 levels is refused.
15. `.hwp` always needs `--accept-loss` (or the page's confirmation), even when the converter reports nothing, because the file comes back as `.hwpx`. Cost: one more step; the probe used python-hwpx's own `.hwp`, whose empty report says nothing about real Hangul files, so the owner's check of a real `.hwp` in Task 15 is the evidence.
16. Imported artifacts live in `artifacts/<alias>/` with `content.html`, `document.html`, `received.<fmt>`, `received.json` and `media/`; the config's new key `received` names the file. They use the `neutral-document` template, the page size coming from `body[data-page]`, and draw no math. Why: init's layout, one folder per artifact as the config demands, and no second skin to keep. Cost: the skin's spacing and faces show through where the received file had its own, on the page only.
17. The layout check judges only changed and new blocks by skipping findings inside `[data-received]`, which the build sets from the same comparison; an edit inside a locked item is an error found the same way, and an edit the export could not write back stops the build. Why: one comparison for build, check and export. Cost: a received block that a new paragraph pushed off its page is not reported, since only the new block is judged.
18. The agent's rules live in KITS 12.6 and 12.7 (consulted), in `templates/neutral-document/README.md` (always read: a project without a `guideline` key gets no guideline from `guide`) and in Article 7 of the neutral-document guideline. Why: no change to `guide`. Cost: the rules stand in three places and must agree.
19. Issue #6 questions 4 and 5 are answered here, the maintainer silent: the `data-run` look is an exception to KITS 1.3 for imported runs, and the page gets an owner-only Import route with a runtime config write through `apply_config`, which already reloads a changed config. Why: the owner's word of 2026-12-19 and the spec's goal of import from the menu. Cost: the maintainer may ask for either to be taken out after merge.
20. The docx output has no validator like Hangul's: the stand-ins are the canonical check of every spliced part, the reread of the package, the preservation count of `project_byte_splice`, and the owner opening real files in Word (Task 15).
21. List labels are computed for the page only and are approximate; they are never compared or exported. Why: a form's numbered items read wrong without them. Cost: a label can differ from Word's or Hangul's where restarts the HTML cannot see apply.
