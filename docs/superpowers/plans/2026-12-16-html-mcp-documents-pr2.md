# Documents in html-mcp-web, PR 2 (Export HWPX) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A document artifact exports as an editable `.hwpx` that Hangul opens, from the ⋯ menu and over HTTP, carrying the same blocks Export DOCX carries: faces, line spacing, spacing, headings, numbered and bulleted lists, callouts, links, page breaks, tables with merges, borders and head rows, pictures, math as pictures, and a header and footer with a page number.

**Architecture:** PR 1's page reader (`read_document` in `html_mcp_web/document/model.py`) already turns a built page into a `DocumentModel`; it is not changed. A new writer `html_mcp_web/hwpx_export.py` sets that model one block for one on `hwpx.HwpxDocument.new()`, through python-hwpx's own API, and checks the result with python-hwpx's validators before a byte is written. The list grouping and the text checks the Word writer uses move to `html_mcp_web/document/writing.py`, so both writers number lists the same way. Routes, the menu button and the docs mirror Export DOCX.

**Tech Stack:** Python 3.10+, python-hwpx 7.3.2 (new; Apache-2.0, needs only lxml), python-docx, lxml, Pillow, aiohttp, headless Chrome through `html_mcp_web/chrome.py`, pytest with the `needs_browser` browser tests.

**Spec:** `/home/users/orot/github/labdeck/docs/superpowers/specs/2026-12-15-html-mcp-documents-design.md` ("One page model, two writers", "Testing"). The PR 1 plan, whose Global Constraints and "Calls made" this plan carries on, is `/home/users/orot/github/labdeck/docs/superpowers/plans/2026-12-15-html-mcp-documents-pr1.md`. Read both before Task 1.

## Global Constraints

- Repository: `/home/users/orot/github/html-mcp-web`, upstream `origin` = MiiKiyoshi/html-mcp-web, `fork` = OR0T/html-mcp-web. Per `AGENTS.md`, work on local `main`; no task branches. Start from `401c26f` or later (PR 1 merged as #7; the issue is #6).
- Commit with `git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "<message>"`. No Co-authored-by or Claude lines, in commits or in the PR. Messages say in one sentence what now holds ("Export DOCX hands a document over as an editable Word file").
- Stage files by name. Never `git add -A`, `git add .` or `git commit -a`. The five untracked owner files ending `.pre-gemini-model-20261029` (`html_mcp_web/server.py`, `html_mcp_web/static/index.html`, `html_mcp_web/static/style.css`, `html_mcp_web/static/viewer.js`, `tests/test_server.py`) are never touched, staged or deleted.
- Never edit the hash-pinned copies of tex-mcp-web: `html_mcp_web/shared/`, `html_mcp_web/static/shared/`, `tests/chrome.py` and the shared files in `plugin/hooks/`.
- Never touch `~/.local/share/html-mcp-web` (the owner's installed copy).
- `python-hwpx>=7.3,<8` goes in the `[mcp]` extra after `python-docx` and in `[dev]` after `python-docx`. It is imported inside functions only; tests start with `hwpx = pytest.importorskip("hwpx")`. Version 7.3.2 is verified for this plan; its docstrings announce default changes for 8.0.
- `html_mcp_web/document/model.py` (the model and `read_document`) does not change. Export DOCX writes the same XML after Task 1 as before it.
- Routes beside the docx ones: `POST {base}/export/hwpx`, `GET {base}/download/hwpx`; Export HWPX in the ⋯ menu only for documents.
- Never write an hwpx Hangul refuses (spec anti-goal): `write_hwpx` writes only bytes that pass `doc.validate()` with no issue and `hwpx.validate_editor_open_safety` with no blocking package error and a successful reopen; otherwise it raises and writes nothing.
- No raster fixtures outside `docs/`: tests make their PNG, JPEG, GIF and WebP bytes with Pillow.
- Slides, reports and Export DOCX behave exactly as before.
- Lengths: 1 pt = 100 HWPUNIT; mm become `round(mm / 25.4 * 7200)`. A4 is 59528 × 84189, 25.4 mm is 7200, 12.7 mm is 3600.
- Run one test with `.venv/bin/python -m pytest -n 0 <path>::<name> -v`; the suite with `.venv/bin/python -m pytest -q`. `test_the_top_bar_is_one_row_at_every_width_and_the_artifacts_tabs_scroll` and `test_a_long_svg_label_wraps_to_its_width` already fail at baseline.

## Review Focus

- A table taller than a page (80 rows): Hangul never splits a table set as a character, so one taller than the page body must become a flowing table split between cells, its head row repeated, still aligned as the page aligns it (test in Task 4).
- A table whose rowspans leave a grid row with no cell starting in it (two columns, both cells `rowspan="2"`): python-hwpx's `merge_cells` deletes such a row and shifts every later address, so the writer normalises the grid first; the text and spans come out whole (tests in Task 4).
- Text holding control characters or an unpaired surrogate, as pasted text can: python-hwpx refuses such a run, so the writer strips what XML 1.0 forbids, as the Word writer does, and the export succeeds (test in Task 2).
- An image python-hwpx does not take (WebP), and the same image twice: the WebP is converted to PNG and embedded, and identical bytes are embedded once (tests in Task 5).
- A document that opens with a table: python-hwpx puts the table after the empty paragraph that holds the section settings, which Hangul would draw as an empty first line; the writer hides it as Hangul's 첫 쪽 빈 줄 감추기 does (test in Task 4, and the long-table sample in Task 10).

---

### Task 1: Writers share their text checks and list numbering

**Files:**
- Create: `html_mcp_web/document/writing.py`
- Modify: `html_mcp_web/docx_export.py` (import from `writing.py`; `_define_lists` builds on `list_definitions`)
- Test: `tests/test_document_writing.py` (new)

**Interfaces:**
- Produces, in `html_mcp_web/document/writing.py` (moved from `docx_export.py`, behaviour unchanged):
  - `FORBIDDEN`, `HEX`, `CIRCLED` (the three regexes), `BULLETS = {"disc": "•", "circle": "◦", "square": "▪"}`
  - `clean(text: str) -> str` (was `_clean`); `check_hex(color: str, what: str) -> str` (was `_hex`, same message `'{what} colour "{color}" is not six hex digits'`, returns upper case); `text_run(runs: list[Run], base: Run) -> Run` (was `_text_run`)
  - `base_run(blocks: list) -> Run`: the face, size and colour of the first run of the first body paragraph that is neither heading nor caption (callouts skipped as `text_run` skips them), `Run()` when there is none (was inline in `write_docx`)
  - `bullet_label(format: str) -> str`: a quoted string type is its trimmed inner text, cleaned; else `BULLETS.get(format.strip(), "•")` (was inside `_level`)
  - `@dataclass ListDefinition(levels: dict[int, ListItem], starts: dict[int, int])`
  - `list_definitions(blocks: list) -> tuple[list[ListDefinition], dict[int, int], int]`: the definitions in the order `_define_lists` made them today, the definition index of each `ListItem` by its index in `blocks`, and the number of `list_id`s. Same grouping as today: one definition per `list_id` for its top items, and one more for each nested list, and for a top item of another kind than the list's first.
  - `level_source(definition: ListDefinition, level: int) -> ListItem`: the item of the nearest level at or above `level` in `definition.levels`, else of its shallowest level.
- `docx_export.py` keeps `FACES`, `NUMBER_FORMATS`, `ALIGNS`, its level check (0 to 8) and everything Word-specific; `BULLETS` is imported from `writing.py`.

- [ ] **Step 0: Prepare the workspace.**
  - `cd /home/users/orot/github/html-mcp-web && git fetch origin && git status --short && git merge --ff-only origin/main`. Expected: only the five owner files are untracked; main at `401c26f` or later.
  - `.venv/bin/pip install -e ".[mcp,dev]"` (python-hwpx 7.3.2 is already in `.venv` from planning; Task 2 adds it to `pyproject.toml`).
  - `.venv/bin/python -m pytest -q -rf 2>&1 | grep -E "^FAILED|^ERROR| passed| failed" > /tmp/html-mcp-baseline-pr2.txt`. Expected: the two known failures and nothing else.
  - Write the Word reference before touching `docx_export.py`: a script `/tmp/docx_reference.py` that builds one `DocumentModel` (list 4 as in `test_each_nested_list_takes_its_own_format_and_starts_again`; a paragraph; list 9 holding a `disc` item, a `none` item whose first run is "①\t" and a `disc` item; a list item of format `'"→ "'`; a 2 × 2 table) and writes it with `write_docx` to the path in `sys.argv[1]`. Run it to `/tmp/docx-before.docx`.
- [ ] **Step 1: Write the failing tests** in `tests/test_document_writing.py` (no browser, no python-hwpx):
  - `test_a_list_and_its_nested_lists_take_definitions_in_order`: blocks `[item(7,0,True,"decimal",start=3), item(7,1,True,"hangul"), item(7,1,True,"hangul"), Paragraph([Run("cut")]), item(7,0,True,"decimal"), item(7,1,True,"hangul")]`. Returns 3 definitions; the assignment is `{0: 0, 1: 1, 2: 1, 4: 0, 5: 2}`; `definitions[0].starts == {0: 3, 1: 1}`, `definitions[1].starts == {1: 1}`; the list count is 1.
  - `test_an_item_of_another_kind_takes_its_own_definition`: a `disc` item, a `none` item and a `disc` item of one list are assigned `0, 1, 0`.
  - `test_level_source_takes_the_nearest_level_above`: a definition with levels 0 and 2 gives level 0's item for level 1, level 2's for levels 2 to 9.
  - `test_bullet_labels`: `disc` "•", `circle` "◦", `square` "▪", `'"→ "'` "→", `georgian` "•".
  - `test_clean_and_check_hex`: `clean("a\x01b\ud800c") == "abc"`; `check_hex("c00000", "a run's") == "C00000"`; `check_hex("red", "a run's")` raises `ValueError` matching `is not six hex digits`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_document_writing.py -v`. Expected: FAIL, no module `html_mcp_web.document.writing`.
- [ ] **Step 3: Implement** the module by moving the code out of `docx_export.py`; `_define_lists` keeps its signature and return value and creates one `w:abstractNum` and `w:num` per `ListDefinition`, in order, through `level_source` for its nine levels.
- [ ] **Step 4: Run them, the Word tests, and compare with the reference.** `.venv/bin/python -m pytest -n 0 tests/test_document_writing.py tests/test_docx_export.py -v` passes; `.venv/bin/python /tmp/docx_reference.py /tmp/docx-after.docx`, then for each of `word/document.xml`, `word/numbering.xml` and `word/styles.xml`, `unzip -p` of both files compares equal with `cmp`.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/document/writing.py html_mcp_web/docx_export.py tests/test_document_writing.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The Word writer's text checks and list numbering stand apart for a second writer"
```

### Task 2: The Hangul writer: page, paragraphs, runs, headings, links and the check

**Files:**
- Create: `html_mcp_web/hwpx_export.py`
- Modify: `pyproject.toml` (`"python-hwpx>=7.3,<8"` after `python-docx` in `mcp` and in `dev`)
- Test: `tests/test_hwpx_export.py` (new)

**Interfaces:**
- Consumes: the model (`html_mcp_web/document/model.py`); `clean`, `check_hex`, `text_run`, `base_run` from Task 1.
- Produces, in `html_mcp_web/hwpx_export.py`:
  - `FACES = {"serif": ("Times New Roman", "함초롬바탕"), "sans": ("Arial", "함초롬돋움"), "mono": ("Consolas", "함초롬돋움")}`: (the LATIN face, the face of the other six scripts HANGUL, HANJA, JAPANESE, OTHER, SYMBOL and USER)
  - `ALIGNS = {"left": "LEFT", "center": "CENTER", "right": "RIGHT", "justify": "JUSTIFY"}`
  - `page_margins(page: PageSetup) -> dict[str, int]`: HWPUNIT for `left`, `right`, `top`, `bottom`, `header`, `footer`. Hangul starts the body at top + header (python-hwpx `layout/pages.py:_page`), so `top = mm(page.header)`, `header = mm(max(page.top - page.header, 0))`, `bottom = mm(page.footer)`, `footer = mm(max(page.bottom - page.footer, 0))`; when `page.header > page.top`, `top = mm(page.top)` and `header = 0` (likewise at the foot).
  - `write_hwpx(model: DocumentModel, out_path: Path) -> dict[str, Any]`, returning `{"path", "paragraphs", "lists", "tables", "pictures"}` as `write_docx` does.
  - In this task, a `ListItem` is written as its paragraph without a number (Task 3 numbers it); a `Table` and a picture run raise `NotImplementedError` until Tasks 4 and 5; a run with `field` is written as its text until Task 6.
- Test helpers in `tests/test_hwpx_export.py`, used by every later task: the namespaces `HP`, `HH`, `HC` (`http://www.hancom.co.kr/hwpml/2011/paragraph`, `…/head`, `…/core`), and `written(tmp_path, model) -> Written`, which calls `write_hwpx`, asserts the file passes `hwpx.validate_editor_open_safety(path.read_bytes())` (no `blocking_package_errors`, `reopen_ok`) and `hwpx.HwpxDocument.open(path).validate().issues == ()`, and returns `Written(path, header, section, names)` with lxml roots of `Contents/header.xml` and `Contents/section0.xml` and the zip's entry names. `Written` has `body()` (the section's top-level `hp:p`), `text(p)`, `char_pr(run)`, `para_pr(p)`, `style_name(p)`, `faces(char_pr) -> dict[str, str]` (script to face name through `hh:fontfaces`), `margin(para_pr, side) -> int` and `line_spacing(para_pr) -> tuple[str, int]`, both read from the `hp:switch/hp:case` branch (the values Hangul's dialog shows; the `hp:default` branch holds twice them).

- [ ] **Step 1: Write the failing tests:**
  - `test_the_page_is_a4_with_its_header_and_footer_areas`: `hp:pagePr` has `width="59528"`, `height="84189"`; its `hp:margin` has `left="7200"`, `right="7200"`, `top="3600"`, `header="3600"`, `bottom="3600"`, `footer="3600"`. `page_margins(PageSetup(top=20, header=25))` gives `top == 5669`, `header == 0`.
  - `test_headings_take_outline_styles_without_numbers`: `Paragraph([Run("Head", bold=True, size=14, face="sans")], heading=2)` gives a `hp:p` whose style is `개요 2`, whose paragraph shape has `hh:heading type="OUTLINE" level="1"` and `hh:breakSetting keepWithNext="1"`, and whose run's character shape has `height="1400"`, `hh:bold` and faces `{"hangul": "함초롬돋움", "latin": "Arial", …}`. Every `hh:paraHead` of the numbering the section names in `hp:secPr/@outlineShapeIDRef` has empty text.
  - `test_a_paragraph_keeps_its_alignment_spacing_and_line_height`: `align="justify", line_height=16.5, space_before=6` gives `hh:align horizontal="JUSTIFY"`, line spacing `("AT_LEAST", 1650)`, margins `prev` 600 and `next` 0, and `breakNonLatinWord="KEEP_WORD"`; `line_height=None` gives `("PERCENT", 120)`; `caption=True` gives the style `캡션`; a plain paragraph has the style `바탕글`.
  - `test_indents_hang_as_hangul_hangs_them`: `indent_left=36, first_line=-18, indent_right=9` gives `left` 1800, `intent` -1800, `right` 900; `indent_left=0, first_line=11` gives `left` 0 and `intent` 1100.
  - `test_runs_keep_their_marks` and `test_every_run_names_its_faces` (parametrized over the three faces): bold, italic, underline, `sup` (`hh:supscript`), `sub` (`hh:subscript`), size 10.5 (`height="1050"`), colour `C00000` (`textColor="#C00000"`, and `hh:underline` with `color="#C00000"`); the faces of each `FACES` entry, with the second name on all six non-Latin scripts.
  - `test_line_breaks_and_tabs_stay_in_the_text`: `Run("a\nb\tc")` gives one `hp:t` holding `hp:lineBreak` and `hp:tab`.
  - `test_characters_xml_forbids_are_left_out`: `Run("a\x01b\ud800c")` writes, and the paragraph's text is `abc`.
  - `test_page_breaks_start_the_next_block_on_a_new_page`: `[P("one"), PageBreak(), P("two")]` gives two `hp:p`, the second `pageBreak="1"`; `[P, PageBreak, PageBreak, P]` gives three, the second empty and the second and third `pageBreak="1"`; `[P, PageBreak]` gives one; `[PageBreak, P]` gives two, the first empty and the second `pageBreak="1"`.
  - `test_links_are_hangul_hyperlink_fields`: `Run("링크", link="https://example.com/a?b=1&c=2", underline=True, color="0563C1")` gives one `hp:fieldBegin type="HYPERLINK"` whose `hp:stringParam name="Path"` text is the URL, with the link's run between it and the `hp:fieldEnd`; two runs of one link (the second bold) stand in one field, in order; the link run's character shape has `hh:underline color` equal to its text colour; `link="#part"` writes plain runs and no `hp:fieldBegin`.
  - `test_no_paragraph_keeps_a_stray_empty_run`: every `hp:run` of every body `hp:p` holds text or a control, except the first run of the first paragraph, which holds `hp:secPr`; an empty `Paragraph([])` keeps one empty run whose character shape is the body's (`base_run`); `[P("one")]` gives exactly one body `hp:p`, the one holding `hp:secPr`.
  - `test_hangul_lays_the_text_out_itself`: the section holds no `hp:linesegarray`, so Hangul lays every line out on opening (python-hwpx 7.3.2 writes none for a new document; if a later version does, `doc.oxml.clear_layout_cache()` before `to_bytes()`).
  - `test_an_empty_document_still_opens`: `blocks=[]` writes and reads back with at least one paragraph.
  - `test_the_title_is_the_documents_title`: `title="Memo"` gives `<opf:title>Memo</opf:title>` in `Contents/content.hpf`.
  - `test_bad_colours_faces_and_alignments_are_refused`: colour `"red"` raises `ValueError` matching `is not six hex digits`; face `"cursive"` matching `has no Hangul face`; align `"distribute"` matching `has no Hangul alignment`. No file is left at the path.
  - `test_a_file_the_check_refuses_is_not_written`: with `monkeypatch.setattr(hwpx, "validate_editor_open_safety", <a function returning an object whose blocking_package_errors is ("broken",) and reopen_ok False>)`, `write_hwpx` raises `ValueError` starting `the hwpx failed Hangul's open check:` and the path does not exist.
- [ ] **Step 2: Add the dependency and run them.** `.venv/bin/pip install -e ".[mcp,dev]"`, then `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -v`. Expected: FAIL, no module `html_mcp_web.hwpx_export`.
- [ ] **Step 3: Implement `write_hwpx`** with python-hwpx 7.3 as verified while planning:
  - `with hwpx.HwpxDocument.new(inherit_style=False) as doc:`. The page first, since a header made later takes its width from it: `doc.page.set_size(width=…, height=…)` and `doc.page.set_margins(**page_margins(model.page))`. Then `doc.styles.ensure_outline_styles()`, and `doc.styles.set_numbering_level(oid, level, text="")` for levels 1 to 10 of `oid = doc.sections[0].properties.outline_shape_id_ref`, so headings carry only the content's own numbers. `doc.parts.set_document_metadata(title=clean(model.title))`.
  - Character shapes: `doc.styles.ensure_run(bold=, italic=, underline=, color="#" + colour, size=round(size * 2) / 2, script="sup" | "sub" | None, font_by_lang={LATIN: …, the six others: …})`, plus `underline_color="#" + colour` only for an underlined run (given alone it turns the underline on), cached by the run's marks. A run is `paragraph.add_run(clean(text), char_pr_id_ref=…)`; python-hwpx writes "\n" and "\t" as `hp:lineBreak` and `hp:tab`.
  - Paragraph shapes: `doc.styles.ensure_paragraph_format(base_para_pr_id_ref=<the style's para_pr_id_ref>, alignment=ALIGNS[…], margins={"left", "right", "intent", "prev", "next"} in HWPUNIT, line_spacing=LineSpacing(LineSpacingType.AT_LEAST, round(line_height * 100)) or LineSpacing(LineSpacingType.PERCENT, 120), break_setting={"break_non_latin_word": "KEEP_WORD", "keep_with_next": heading is not None})`, cached. Indents: `left = indent_left + min(first_line, 0)`, `intent = first_line`, since Hangul's negative indent narrows the lines after the first and leaves the first at the left margin. Paragraphs are `doc.add_paragraph("", style=<"개요 N" | "캡션" | "바탕글">, para_pr_id_ref=…)` with its run: only that form makes the first paragraph take the line holding the section settings (`include_run=False` leaves an empty paragraph above it).
  - Links: consecutive runs of one external link are one field: `paragraph.add_hyperlink(url, first.text, char_pr_id_ref=<its shape>, field_char_pr_id_ref=<its shape>)`, then each further run is added and moved before the field's end run (`end.element.addprevious(run.element)`).
  - Page breaks: a pending break sets `page_break = True` on the next block's paragraph; a break with nothing written yet, or a second pending one, first writes an empty paragraph; breaks at the end are dropped.
  - Empty runs: a paragraph python-hwpx made with an empty plain run (`run.text == "" and run.is_plain_text`) loses it once a run of the model is written; a paragraph left with no run gets `add_run("", char_pr_id_ref=<base_run's shape>)`.
  - The check: `issues = doc.validate().issues` must be empty, else `ValueError(f"the hwpx failed validation: {issues}")`; `data = doc.to_bytes()`; `report = hwpx.validate_editor_open_safety(data)` (looked up on the module at call time) must have no `blocking_package_errors` and `reopen_ok`, else `ValueError(f"the hwpx failed Hangul's open check: {…}")`. Only then `out_path.write_bytes(data)`. Python-hwpx's `QualityPolicy.strict()` needs a running Hancom and is not used.
  - Messages: `'a run set in "{face}" has no Hangul face; the export knows serif, sans, mono'`, `'a paragraph aligned "{align}" has no Hangul alignment; the export knows left, center, right, justify'`.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add pyproject.toml html_mcp_web/hwpx_export.py tests/test_hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A page model of a document is written as an hwpx Hangul opens"
```

### Task 3: Lists numbered by Hangul

**Files:**
- Modify: `html_mcp_web/hwpx_export.py`
- Test: `tests/test_hwpx_export.py`

**Interfaces:**
- Consumes: `list_definitions`, `level_source`, `bullet_label` (Task 1).
- Produces: `NUMBER_FORMATS = {"decimal": "DIGIT", "decimal-leading-zero": "DIGIT", "lower-alpha": "LATIN_SMALL", "lower-latin": "LATIN_SMALL", "upper-alpha": "LATIN_CAPITAL", "upper-latin": "LATIN_CAPITAL", "lower-roman": "ROMAN_SMALL", "upper-roman": "ROMAN_CAPITAL", "hangul": "HANGUL_SYLLABLE", "hangul-consonant": "HANGUL_JAMO"}`; an unknown ordered type is `DIGIT`. The result's `lists` is the number of `list_id`s.

- [ ] **Step 1: Write the failing tests:**
  - `test_lists_number_through_their_own_definitions`: list 7 as in Task 1's first test (items "one" start 3 and "two" at level 0 around a cut paragraph, "가" and "나" at level 1, then a second sub-list "다시"). The level-0 items' paragraph shapes have `hh:heading type="NUMBER"`, one `idRef` X and `level="0"`; "가" and "나" share idRef Y with `level="1"`; "다시" has a third idRef Z. In numbering X, `hh:paraHead level="1"` has `numFormat="DIGIT"`, text `^1.` and `start="3"`; in Y, `level="2"` has `HANGUL_SYLLABLE`, text `^2.`, `start="1"`. Every definition has ten `hh:paraHead`. Parametrize the level-1 type over `hangul-consonant` → `HANGUL_JAMO`, `lower-roman` → `ROMAN_SMALL`, `upper-alpha` → `LATIN_CAPITAL`, `georgian` → `DIGIT`.
  - `test_bullets_are_hangul_bullets`: `disc`, `circle`, `square` and `'"→ "'` items give `hh:heading type="BULLET"` naming `hh:bullet` elements whose `char` is `•`, `◦`, `▪` and `→`; two `disc` lists share one `hh:bullet`. A bullet item nested in a numbered list has `level="1"`.
  - `test_a_list_item_starts_where_the_page_draws_its_marker`: `indent_left=36, first_line=-18` on a numbered item gives `left` 1800 and `intent` 0, and its numbering's `hh:paraHead` has `autoIndent="1"`.
  - `test_an_item_numbered_by_a_callout_hangs_after_its_ring`: an item of format `none` whose first run is "①\t" and `indent_left=18, first_line=-18` gives `hh:heading type="NONE"`, `left` 0, `intent` -1800, and a paragraph shape whose `tabPrIDRef` names an `hh:tabPr` with `autoTabLeft="1"`.
  - `test_the_outline_numbering_stays_blank_beside_lists`: with a heading and a numbered list in one document, the outline numbering's ten heads are still empty and the list's numbering is not the outline's.
  - `test_a_list_deeper_than_hangul_is_refused`: `level=10` raises `ValueError` matching `Hangul numbers levels 0 to 9`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "list or bullet or callout or outline" -v`. Expected: FAIL.
- [ ] **Step 3: Implement.** Before any block, `list_definitions(model.blocks)`; for each definition that some ordered item uses, one `doc.styles.add_numbering(levels)` with ten entries, entry L being `{"text": f"^{L + 1}.", "number_format": NUMBER_FORMATS.get(src.format, "DIGIT") if src.ordered else "DIGIT", "start": definition.starts.get(L, 1)}` with `src = level_source(definition, L)`. python-hwpx keeps Hangul's own head values (`autoIndent` 1, `useInstWidth` 1, `textOffset` 50 %), and the label takes the text's character shape. An item's paragraph shape is built as in Task 2 with `left = indent_left + first_line` and `intent = 0`, then `paragraph.set_numbering(<its numbering>, level=level + 1)` or `paragraph.set_bullet(doc.styles.ensure_bullet(bullet_label(format)[0]), level=level + 1)`. A `none` item, or a bullet whose label is empty, has no head: its shape is Task 2's hanging one with `tab_pr_id_ref=doc.styles.ensure_tab_definition(auto_tab_left=True)`, so the tab after the ring reaches the hanging indent.
- [ ] **Step 4: Run them, then the whole file.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/hwpx_export.py tests/test_hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document's lists are numbered by Hangul, one definition for each list and each nested list"
```

### Task 4: Tables

**Files:**
- Modify: `html_mcp_web/hwpx_export.py`
- Test: `tests/test_hwpx_export.py`

**Interfaces:**
- Produces:
  - `BORDER_WIDTHS = (0.1, 0.12, 0.15, 0.2, 0.25, 0.3, 0.4, 0.5, 0.6, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0)`, the line widths in mm Hangul offers (python-hwpx refuses any other with `style-line-width-invalid`), and `border_mm(points: float) -> float`, the nearest of them to `points * 25.4 / 72` (the thinner on a tie).
  - `CELL_VALIGNS = {"top": "TOP", "middle": "CENTER", "bottom": "BOTTOM"}`
  - `normalized_table(table: Table) -> Table`: the same table with every grid row and column in which no cell starts removed. A removed column's width goes to the column before it, and spans crossing a removed row or column shrink by one. It raises `ValueError("two cells of a table both take row {r}, column {c}")` for overlapping cells, as the Word writer does, and `ValueError("a cell reaches past the table's grid")`.

- [ ] **Step 1: Write the failing tests:**
  - `test_tables_keep_merges_widths_borders_and_head`: 3 × 3, widths `[72, 144, 144]`, cell (0,0) `rowspan=2`, (0,1) `colspan=2`, `header_rows=1`, `fill="EEEEEE"` on (0,0), `valign="middle"` on (0,0) and `"bottom"` on (2,2). The `hp:tbl` has `rowCnt="3"`, `colCnt="3"` and `repeatHeader="1"`. The `hp:cellSz` widths are 7200 for column 0, 28800 for the merged (0,1) and 14400 for single cells of columns 1 and 2. (0,0) has `hp:cellSpan rowSpan="2"` and (0,1) `colSpan="2"`, and the row-0 cells have `header="1"`. The `vertAlign` of the cell's `hp:subList` is `CENTER` and `BOTTOM`. The cell texts read back. The fill is `hc:winBrush faceColor="#EEEEEE"`.
  - `test_cell_borders_take_hangul_widths`: top `Border(1.0, "000000")` gives `hh:topBorder type="SOLID" width="0.4 mm" color="#000000"`; `Border(0.5, "112233")` gives `width="0.2 mm"` and `color="#112233"`; `Border(0.75, …)` gives `0.25 mm`; a `None` side gives `type="NONE"`. The `hp:tbl` itself names a border fill with all four sides `NONE`, and so does a grid position no model cell covers.
  - `test_a_table_sits_in_its_line_as_the_page_places_it`: a table of `align="right"`, `space_before=12` and `cell_margins=(2, 5, 2.5, 5.5)`. Its `hp:pos` has `treatAsChar="1"`. The paragraph holding it has `horizontal="RIGHT"`, margin `prev` 1200 and line spacing `("PERCENT", 100)`. Its `hp:inMargin` has `top="200" right="500" bottom="250" left="550"`. Two tables in a row stand in two `hp:p` with nothing between them.
  - `test_a_table_taller_than_a_page_flows_and_repeats_its_head` (Review Focus): 80 rows of one line, `header_rows=1`, `align="center"`. The `hp:tbl` has `pageBreak="CELL"` and `repeatHeader="1"`, its `hp:pos` has `treatAsChar="0"` and `horzAlign="CENTER"`, and all 80 rows are there. A 3-row table in the same document keeps `treatAsChar="1"`.
  - `test_a_row_no_cell_starts_in_is_dropped_before_merging` (Review Focus): `Table(widths=[72, 72], rows=2, cells=[Cell(0, 0, [P("a")], rowspan=2), Cell(0, 1, [P("b")], rowspan=2)])` writes a `hp:tbl` with `rowCnt="1"`, both cells `rowSpan="1"`, texts "a" and "b". `normalized_table` on cells (0,0,colspan 2), (0,2), (1,0,colspan 2), (1,2) with widths `[50, 50, 50]` gives widths `[100, 50]` and colspans 1.
  - `test_a_head_row_a_cell_crosses_is_not_repeated`: `header_rows=1` with (0,0) `rowspan=2` gives no `hp:tc header="1"`; with `header_rows=2` and the same cell, the first two rows are head rows.
  - `test_cells_that_overlap_are_refused`, parametrized as in `tests/test_docx_export.py`, with the message above.
  - `test_a_document_opening_with_a_table_hides_the_empty_first_line` (Review Focus): blocks `[Table(…), P("after")]` give `hp:visibility hideFirstEmptyLine="1"`; a document opening with a paragraph keeps `hideFirstEmptyLine="0"`.
  - `test_lists_in_a_cell_are_paragraphs_with_their_markers`: a cell holding two paragraphs "1. a" and "2. b" (as the reader writes a list in a cell) writes two `hp:p` in the cell with no `hh:heading` other than `NONE`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "table or cell or border or row or head_row" -v`. Expected: FAIL (`NotImplementedError`).
- [ ] **Step 3: Implement.**
  - The table is `normalized_table(model)` first. The anchor paragraph's shape comes from `ensure_paragraph_format` (alignment from `TABLE_ALIGNS = {"left": "LEFT", "center": "CENTER", "right": "RIGHT"}`, margin `prev = space_before`, line spacing `PERCENT 100`, so the line is as tall as the table). Then `doc.add_table(rows, cols, width=sum, treat_as_char=True, page_split="CELL", para_pr_id_ref=…, in_margins=CellMargins(left, right, top, bottom) or None)`, and `table.set_column_width(i, round(w * 100))` for each column (exact, unlike `set_column_widths`, which takes weights). Merge with `table.merge_cells(r0, c0, r1, c1)` before filling.
  - Per cell: `doc.styles.ensure_border_fill(sides={side: None or {"type": "SOLID", "width_mm": border_mm(w), "color": "#…"}}, fill_color="#…" or None)` and `table.set_cell_border_fill(row, col, id)`; `cell.vertical_alignment = CELL_VALIGNS[valign]`; the cell's paragraphs are written into `cell.paragraphs[0]` and `cell.add_paragraph()` as Task 2 writes body paragraphs. Positions no cell covers get the all-`NONE` fill, which the table itself takes too (`table.border_fill_id_ref`).
  - Head rows: the largest `k <= header_rows` with no cell crossing the line under row `k`; `table.set_header_rows(k)` when `k > 0`.
  - After every block is written, `doc.tables.fix_page_overflow()` turns a table taller than the page body into a flowing one (`treat_as_char = False`, `page_split = "CELL"`); then each table's `alignment` is set again from its model, since a flowing table reads it from `hp:pos/@horzAlign`.
  - When the first block is a table: `doc.page.set_visibility(hide_first_empty_line=True)`, then the section's `hp:visibility/@hideFirstEmptyLine` is set to `"1"` with lxml, the value Hangul writes (python-hwpx writes `"true"`).
- [ ] **Step 4: Run them, then the whole file.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/hwpx_export.py tests/test_hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document's tables reach Hangul with their merges, borders, head rows and page splits"
```

### Task 5: Pictures and math

**Files:**
- Modify: `html_mcp_web/hwpx_export.py`
- Test: `tests/test_hwpx_export.py`

**Interfaces:**
- Produces: `image_format(data: bytes) -> tuple[bytes, str]`: PNG, JPEG (`"jpg"`), GIF and BMP bytes as they are with their format; any other image Pillow reads converted to PNG; anything else raises `ValueError("a picture of the document is not an image Hangul can show")`.

- [ ] **Step 1: Write the failing tests** (Pillow makes every image in the test):
  - `test_pictures_are_embedded_at_their_drawn_size`: a 30 × 15 PNG as `Picture(png, 72, 36)` alone in a centred paragraph gives a `hp:pic` whose `hp:pos` has `treatAsChar="1"` and whose `hp:curSz` is `width="7200" height="3600"`. The paragraph is `CENTER`, a `BinData/*.png` entry holds the PNG's bytes, and the result counts 1 picture.
  - `test_inline_math_sits_in_its_line`: runs "앞 ", a picture run, " 뒤" give one `hp:p` whose children run text, `hp:pic`, text in that order.
  - `test_the_same_picture_is_embedded_once`: the same PNG in two paragraphs gives one `BinData/` entry and two `hp:pic` naming it.
  - `test_pictures_keep_their_format_or_become_png` (Review Focus): JPEG bytes give a `.jpg` entry; GIF a `.gif`; WebP a `.png` entry whose bytes open in Pillow as a 30 × 15 image; `b"not an image"` raises `ValueError` matching `not an image Hangul can show`.
  - `test_a_picture_in_a_cell_is_embedded`: a cell paragraph holding a picture run writes its `hp:pic` inside the `hp:tc`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "picture or math" -v`. Expected: FAIL.
- [ ] **Step 3: Implement.** `doc.media.add_image(data, format)` once per distinct byte string (cached), then `paragraph.add_picture(item, width=round(w * 100), height=round(h * 100), treat_as_char=True, char_pr_id_ref=<the run's shape>)`, which appends the picture in order among the paragraph's runs. KaTeX math and inline SVG already arrive as PNG shots from the reader; they stay pictures, not Hangul equations.
- [ ] **Step 4: Run them, then the whole file.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/hwpx_export.py tests/test_hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Pictures and math reach Hangul embedded at the size the page draws them"
```

### Task 6: Header, footer and the page number

**Files:**
- Modify: `html_mcp_web/hwpx_export.py`
- Test: `tests/test_hwpx_export.py`

- [ ] **Step 1: Write the failing tests:**
  - `test_header_and_footer_carry_a_page_number`: header `[Paragraph([Run("머리말", size=9, face="sans")], align="right")]` and footer `[Paragraph([Run("쪽 ", size=9), Run("1", size=9, field="PAGE"), Run(" 끝", size=9)], align="center")]`. They give one `hp:header applyPageType="BOTH"` whose text is `머리말`, in a paragraph of style `머리말` and alignment `RIGHT`, its `hp:subList` with `textHeight="3600"`. The `hp:footer` paragraph's children are a run with `쪽 `, a run holding `hp:ctrl/hp:autoNum numType="PAGE"` whose `charPrIDRef` equals the first run's, and a run with ` 끝`. The section holds no `hp:pageNum`.
  - `test_a_page_number_in_the_body_is_a_page_number_too`: a body run with `field="PAGE"` writes a `hp:autoNum numType="PAGE"` in its paragraph.
  - `test_no_header_writes_none`: a model without header and footer writes no `hp:header` and no `hp:footer`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "header or footer or page_number" -v`. Expected: FAIL.
- [ ] **Step 3: Implement.** `story = doc.page.set_header(text="")` (or `set_footer`), made after the page setup; its first paragraph (given `paragraph.style = "머리말"`, since python-hwpx makes it in 바탕글) and `story.add_paragraph(style="머리말")` hold the model's paragraphs, set as Task 2 sets body paragraphs. A `field == "PAGE"` run is `paragraph.add_run("", char_pr_id_ref=<its shape>)` followed by `paragraph.add_auto_number("PAGE")`, which lands in that run. `doc.page.set_page_number` is not used: it adds a second control.
- [ ] **Step 4: Run them, then the whole file.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/hwpx_export.py tests/test_hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The header and footer reach Hangul, a page number as Hangul's own"
```

### Task 7: Export HWPX from the page and over HTTP

**Files:**
- Modify: `html_mcp_web/hwpx_export.py` (add `export_hwpx`), `html_mcp_web/server.py` (`_attachment`, `_export_hwpx`, `default_hwpx_path`, `export_hwpx`, `download_hwpx`, two routes after the docx ones), `html_mcp_web/static/index.html` (the button), `html_mcp_web/static/page/export.js`, `html_mcp_web/static/page/artifact-tabs.js`
- Modify: `tests/documents.py` (gains `serve_project` and `call`, moved from `tests/test_docx_export.py`'s `_serve` and `_call`), `tests/test_docx_export.py` (uses them)
- Test: `tests/test_hwpx_export.py`, `tests/test_document_browser.py`

**Interfaces:**
- Produces:
  - `export_hwpx(html_url: str, out_path: Path, project_dir: Path) -> dict[str, Any]`: `read_document`, then `out_path.parent.mkdir(parents=True, exist_ok=True)` and `write_hwpx`. Nothing is written when the read or the check fails.
  - `POST {base}/export/hwpx` with optional `{"out": <path in the project>}`, defaulting to `export/<alias_file_name>.hwpx`; 400 for an `out` outside the project; 400 `hwpx export applies to document artifacts` for another layout; 503 `hwpx export failed: <error>`; under `pdf_lock`, reading the screen URL, as the docx route does.
  - `GET {base}/download/hwpx`: built in a temporary folder, content type `application/hwp+zip` (the package's `mimetype` entry), `Content-Disposition` from `_attachment(f"{alias}.hwpx")`.
  - `_attachment(name)`: the non-ASCII fallback becomes `document` plus the name's suffix (`document.docx`, `document.hwpx`).
  - `tests/documents.py`: `serve_project(tmp_path: Path, artifacts: dict) -> tuple[SharedProjectServer, int]` and `call(url: str, payload: dict | None = None)`.
  - Button `<button id="download-hwpx-btn" class="download-btn" type="button" role="menuitem" data-label="Export HWPX" title="Export the document as an editable Hangul hwpx">Export HWPX</button>` after Export DOCX, hidden unless `artifact.layout === "document"`; `export.js` wires `hwpx` as it wires `docx`.

- [ ] **Step 1: Write the failing tests.**
  - `test_export_hwpx_route_writes_inside_the_project` (browser), built as `test_export_route_writes_inside_the_project` in `tests/test_docx_export.py`, on `memo`, `보고서` and `talk`. `POST /artifacts/memo/export/hwpx {"out": "export/memo.hwpx"}` writes a file whose `hp:margin` has `left="7200"` and `header="3600"`. `{"out": "../x.hwpx"}`, `/artifacts/talk/export/hwpx` and `/artifacts/memo/export/pptx` give 400. `GET /artifacts/memo/download/hwpx` has `Content-Disposition` `attachment; filename="memo.hwpx"; filename*=UTF-8''memo.hwpx`, `Content-Type` `application/hwp+zip`, a body `hwpx.HwpxDocument.open` reads with first paragraph text `Memo`, and leaves the project's files unchanged. The `보고서` download has `attachment; filename="document.hwpx"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C.hwpx`.
  - `test_a_document_without_pages_fails_to_export_hwpx_and_writes_nothing` (browser): 503 whose text starts `hwpx export failed: the artifact has no section.page`, and no `export/`.
  - `test_the_attachment_name_falls_back_by_its_extension`: `_attachment("보고서.hwpx")` starts `attachment; filename="document.hwpx"`; the docx test `test_a_quote_or_backslash_in_an_ascii_name_keeps_the_header_whole` still passes.
  - In `tests/test_document_browser.py`, `test_the_menu_offers_the_export_of_each_kind` checks `#download-hwpx-btn` with `#download-docx-btn`: shown on `memo`, hidden on `talk`, `data-label="Export HWPX"` and `role="menuitem"`. `downloadName("attachment; filename=\"document.hwpx\"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C.hwpx", "hwpx")` returns `보고서.hwpx`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "route or without_pages or attachment" tests/test_document_browser.py -v`. Expected: FAIL with 404 and the missing button.
- [ ] **Step 3: Implement** to the interfaces, the docx route and `download_docx` unchanged except for `_attachment`'s fallback; move `_serve` and `_call` and update their callers in `tests/test_docx_export.py`.
- [ ] **Step 4: Run them, then** `tests/test_docx_export.py` and `tests/test_pptx_export.py`. Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/hwpx_export.py html_mcp_web/server.py html_mcp_web/static/index.html html_mcp_web/static/page/export.js html_mcp_web/static/page/artifact-tabs.js tests/documents.py tests/test_docx_export.py tests/test_hwpx_export.py tests/test_document_browser.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Export HWPX hands a document over as an editable Hangul file"
```

### Task 8: End to end, from the example and from a Korean document

**Files:**
- Test: `tests/test_hwpx_export.py`
- Modify, only when a test finds a fault: `html_mcp_web/hwpx_export.py`

- [ ] **Step 1: Write the browser tests** (`@needs_browser`):
  - `test_the_example_document_exports_to_hwpx`: build `examples/neutral-document/content.html` with `build_document` into `tmp_path`, read it with `read_document`, and write it with `write_hwpx` (through `written`, so the check runs). The number of `hp:p` whose style starts `개요` equals the model's headings, and their texts equal the headings' texts. There is one `hp:tbl`, with a cell of `rowSpan="2"` and one of `colSpan="2"`. The ordered items reference two numberings, the nested list's paraHead at level 2 drawn in the model's level-1 format. One body `hp:p` has `pageBreak="1"`. The footer holds `hp:autoNum numType="PAGE"`, and the header's text is the model's header text. `opf:title` is `Request for a second build runner`.
  - `test_a_korean_document_exports_to_hwpx`: the content of `test_the_built_page_reads_back_as_its_blocks` in `tests/test_docx_export.py` (Korean header, footer with `span.page-number`, `h1`, the paragraph with `<b>굵게</b>`, a link and `$x^2$`, the nested `ol`, the PNG figure with caption, the merged table, the page break and a last paragraph). The `h1` is style `개요 1` with faces `함초롬돋움`/`Arial`. `굵게` is in a run with `hh:bold` and Hangul face `함초롬바탕`. The link is a `HYPERLINK` field to `https://example.com/`, and the math is a `hp:pic` inside the paragraph that holds `수식`. The nested item's numbering head at level 2 is `HANGUL_SYLLABLE`. A `BinData/` entry equals the PNG file's bytes, followed by a `캡션` paragraph. The table keeps its spans, the last paragraph has `pageBreak="1"`, and the footer holds the page number.
  - `test_a_long_table_and_a_long_list_survive_the_pour_in_hangul`: a 60-item `ol` and an 80-row table read back from the page give 60 items on one numbering and one flowing table with 80 rows and `repeatHeader="1"`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_hwpx_export.py -k "example or korean or long" -v`. Expected: PASS. A failure is a writer fault or a fact about the page the earlier tasks missed. Add a unit test for it beside the owning task's tests, fix the writer, and record the fact in the commit message.
- [ ] **Step 3: Commit.**

```bash
git add tests/test_hwpx_export.py html_mcp_web/hwpx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Export HWPX is checked end to end on the example and on a Korean document"
```

### Task 9: Documentation

**Files:**
- Modify: `templates/KITS.md`, `README.md`, `INSTALL.md`, `templates/README.md`, `templates/SKINS.md`, `templates/neutral-document/README.md`, `guidelines/neutral-document/GUIDELINE.md`

- [ ] **Step 1: KITS.md.** Add 12.5 after 12.4, in the file's clause format:
  - 12.5 **Export HWPX keeps each part editable in Hangul.** It writes the same blocks as 12.4, with these differences:
    - a heading becomes 개요 1 to 6, with no outline number of its own, and a caption becomes 캡션;
    - a list is numbered by Hangul's paragraph numbering, one definition for each list and each nested list, `hangul` as 가, 나, 다 and `hangul-consonant` as ㄱ, ㄴ, ㄷ, and a bullet is Hangul's bullet of the same character;
    - a list item starts where the page draws its marker, and its lines align after the label as Hangul aligns them;
    - a table stands in its line as a character and moves whole, as on the page, unless it is taller than a page, when it flows and splits between cells, repeating its head rows;
    - a border takes the nearest line width Hangul offers;
    - a link is Hangul's hyperlink field;
    - the page number is Hangul's own;
    - a serif run is set in Times New Roman with 함초롬바탕, a sans run in Arial with 함초롬돋움, and code in Consolas with 함초롬돋움 (`FACES` in `html_mcp_web/hwpx_export.py`);
    - the file is written only after python-hwpx's validation and open check pass.

  8.3 becomes "Word and Hangul export make a document editable", naming Export DOCX (12.4) and Export HWPX (12.5).
- [ ] **Step 2: The other files.**
  - `README.md`: the opening line says a finished document goes over as an editable Word or Hangul file; the export heading becomes "Export to PowerPoint, Word, Hangul, PDF and PNG", with Export HWPX beside Export DOCX and KITS 12.5.
  - `INSTALL.md`: "PPTX, DOCX and HWPX export" in both Chrome bullets; the `[mcp]` sentence adds python-hwpx, which writes the HWPX export.
  - `templates/README.md` and `templates/neutral-document/README.md`: a document exports to Word and Hangul; the faces sentence adds Export HWPX's faces.
  - `templates/SKINS.md`: "needs nothing for Word or Hangul, whose faces are those of KITS 12.4 and 12.5".
  - `guidelines/neutral-document/GUIDELINE.md` 6.6: "Text the receiver must edit in Word or Hangul stays text", with "reaches Word or Hangul as a picture".
- [ ] **Step 3: Check.** `git grep -n "DOCX\|Word" -- README.md INSTALL.md templates guidelines/neutral-document` shows no sentence about exporting a document that leaves Hangul out. `grep -nP '\x{2014}|\x{2013}'` on the changed files prints nothing.
- [ ] **Step 4: Commit.**

```bash
git add templates/KITS.md README.md INSTALL.md templates/README.md templates/SKINS.md templates/neutral-document/README.md guidelines/neutral-document/GUIDELINE.md
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The kits and the README describe Export HWPX"
```

### Task 10: Whole-suite check, the owner's look in Hangul, and the PR

- [ ] **Step 1:** `.venv/bin/python -m pytest -q`. Expected: no failure beyond `/tmp/html-mcp-baseline-pr2.txt`.
- [ ] **Step 2:** `git status --short` shows only the five owner files; `git log --format='%an <%ae>%n%b' origin/main..main | grep -ci "co-authored\|claude"` prints 0.
- [ ] **Step 3: Make the samples** in `/tmp/html-mcp-hwpx-samples/`, each built, read with `read_document` and written with `write_hwpx`, the `.docx` beside each with `write_docx` for comparison:
  - `example.hwpx`: the example document;
  - `korean.hwpx`: a Korean document (`data-lang="ko"`) with a header, a footer with the page number, `h1` to `h3`, a justified paragraph long enough to wrap, a numbered list with two nested `ol` (the second restarting), a bulleted list, a list numbered by callouts with a wrapped item, a link, inline math, a PNG figure with caption, a merged table with a filled head row, and a page break;
  - `long-table.hwpx`: a document that opens with an 80-row table under one head row, then a paragraph;
  - `page-table.hwpx`: a paragraph, then a table about one page tall whose cells hold wrapped Korean sentences (python-hwpx measures a table's height from below, so one near the page's height may stay set as a character).
- [ ] **Step 4: Stop for the owner.** Give the paths, and ask the owner to open each in Hangul and check what only Hangul can show:
  - each file opens without a repair prompt;
  - a long paragraph wraps without lines drawn over one another;
  - the body starts 25.4 mm from the top, with the header 12.7 mm from the top and the footer's page number 12.7 mm from the foot;
  - headings carry no outline number and appear in 개요 보기;
  - nested lists number 가, 나, 다 and the second sub-list restarts;
  - wrapped list lines align after the label, and a callout item's lines align after the ring;
  - the long table splits between pages with its head row repeated, and `long-table.hwpx` has no empty line above the table, and the table in `page-table.hwpx` is not cut at the page's foot (if it is, report it: tables near a page tall would then have to flow);
  - Times New Roman with 함초롬바탕 and Arial with 함초롬돋움 show as named, not substituted (if the owner prefers Batang and Malgun Gothic as in the docx, change `FACES` and KITS 12.5 and make the samples again);
  - inline math sits in its line, and the figure is centred at its size;
  - borders and the head row's fill look as on the page.

  Wait for the owner's word, and fix what they report before going on.
- [ ] **Step 5, only after the owner's go-ahead:** `git push fork main`, then `gh pr create -R MiiKiyoshi/html-mcp-web --head OR0T:main --title "Documents: export to Hangul (hwpx)" --body-file <draft>`. The body:
  - links issue #6 and PR #7;
  - says what PR 2 holds (the writer, the route and button, the shared list numbering, the docs);
  - names python-hwpx (Apache-2.0, needs only lxml) in `[mcp]` and `[dev]`;
  - says the owner checked the samples in Hangul;
  - says PR 3 (import and patch-on-export) comes next;
  - carries no Claude footer.

  The owner merges, or we merge with `gh pr merge <n> -R MiiKiyoshi/html-mcp-web --merge` only on the owner's explicit approval. After the merge, `git fetch origin && git merge --ff-only origin/main`.

## Calls made in this plan

1. Hangul faces: 함초롬바탕 for serif and 함초롬돋움 for sans and code, on the Hangul script and the five other non-Latin scripts; the Latin faces are the docx ones. They ship with every Hangul install and python-hwpx's skeleton declares them, while Batang and Malgun Gothic are Windows fonts. The owner's check in Task 10 can reverse this.
2. Headings use 개요 1 to 6, with all ten levels of the section's outline numbering blanked, so Hangul's outline view and table of contents work and no number is added (KITS 12.3). Headings keep with the next paragraph.
3. Lists do not use 개요, which numbers once per section and would count headings and lists together. They use Hangul's paragraph numbering (`hh:numbering`), one definition per list and per nested list, from the grouping the Word writer uses, which Task 1 moves to `document/writing.py`. This departs from the spec's wording ("lists through Hangul's 개요 styles") on purpose.
4. A numbered or bulleted item keeps Hangul's own label placement (auto indent, 50 % gap) with its left margin where the page draws the marker. Its text can start a little left of where the page starts it, but every line aligns after the label. A callout item is a hanging paragraph with Hangul's automatic tab at the hanging indent.
5. Hanging indents are converted, since Hangul's negative indent narrows the lines after the first: `left = indent_left + min(first_line, 0)`, `intent = first_line`.
6. Page geometry: Hangul's body starts at top + header, so `top` is the page's header distance and `header` the rest of the page's top margin, and likewise at the foot.
7. Line spacing is 최소 (`AT_LEAST`) at the page's line height, as Word's "at least". A paragraph without one gets 120 %, near CSS `normal`; a table's line gets 100 %. Korean lines break between words (`KEEP_WORD`), as on the page (KITS 2.2).
8. Tables stand as characters and move whole, as the pour moves them. `fix_page_overflow` turns one taller than a page into a flowing table split between cells, and its alignment is set again. The grid is normalised before merging, and head rows are lowered when a cell crosses the line under them. Border widths snap to Hangul's list, and the table's own border is none.
9. A page break is the next paragraph's `pageBreak`. A break with nothing before it, or two in a row, writes an empty paragraph, and breaks at the end are dropped.
10. Links are Hangul hyperlink fields whose underline takes the text's colour. A link over several runs is one field. Links inside the page are plain runs, as in docx.
11. Pictures are inline characters at the drawn size. PNG, JPEG, GIF and BMP pass as they are, other formats become PNG through Pillow, and identical bytes are embedded once. Math stays a picture, as the spec says.
12. The page number is `add_auto_number("PAGE")` in its run, not `set_page_number`, which adds a second control.
13. The check: `doc.validate()` and `validate_editor_open_safety` on the bytes before writing. `QualityPolicy.strict()` needs a running Hancom and is not used.
14. A document opening with a table hides its empty first line (`hideFirstEmptyLine="1"`, set with lxml because python-hwpx writes `"true"`).
15. python-hwpx is pinned `>=7.3,<8` in `[mcp]` and `[dev]`, imported lazily; its license is Apache-2.0, which may be used from this MIT project.
16. The hwpx routes copy the docx routes rather than share one helper, as the pptx and docx routes already do. `_attachment` falls back to `document` plus the extension, and the content type is `application/hwp+zip`.
17. The test server helpers move to `tests/documents.py` so the docx and hwpx tests share them.
18. `document/model.py` is untouched; every rule about the page stays in the reader of PR 1.
