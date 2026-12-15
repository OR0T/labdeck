# Documents in html-mcp-web, PR 1 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** html-mcp-web gets a third kind of artifact, a `document`: one column on A4, written in HTML, reviewed on the same page, checked by `layout()`, and exported as an editable `.docx`. An upstream issue announcing the three PRs is drafted first.

**Architecture:** `layout: document` joins `slides` and `report` in the config and every place that lists the kinds. A document has its own content parser and build (`html_mcp_web/document/`), which reuses the report's pour (`PAGINATE_SCRIPT` in `report/build.py`) switched to one column by `data-columns="1"` on the flow. Export opens the built page in headless Chrome, reads it into a plain page model (`document/model.py`, shared with the hwpx writer of PR 2), and `docx_export.py` writes that model with python-docx.

**Tech Stack:** Python 3.10+, aiohttp, python-docx (new), lxml, headless Chrome through `html_mcp_web/chrome.py`, pytest with selenium browser tests (`needs_browser`).

**Spec:** `/home/users/orot/github/labdeck/docs/superpowers/specs/2026-12-15-html-mcp-documents-design.md` (approved 2026-12-15). Read it before Task 1.

## Global Constraints

- Repository: `/home/users/orot/github/html-mcp-web`, upstream `origin` = MiiKiyoshi/html-mcp-web, `fork` = OR0T/html-mcp-web. Per its `AGENTS.md`, commit directly on local `main`; no task branches.
- Commit with `git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "<message>"`. No Co-authored-by or Claude trailer lines. Messages follow the repo's style: one sentence saying what now holds ("A document can draw its tables as a paper does").
- Stage files by name. Never `git add -A`, `git add .` or `git commit -a`: five untracked owner files (`html_mcp_web/server.py`, `html_mcp_web/static/index.html`, `html_mcp_web/static/style.css`, `html_mcp_web/static/viewer.js` and `tests/test_server.py`, each with the suffix `.pre-gemini-model-20261029`) must stay untouched and unstaged.
- Never edit the hash-pinned copies of tex-mcp-web: `html_mcp_web/shared/`, `html_mcp_web/static/shared/`, `tests/chrome.py`, and the shared files in `plugin/hooks/` (`tests/test_shared_copy.py` guards them).
- Kind name `document`; template and guideline name `neutral-document`. These are what the upstream issue proposes; if the maintainer asks for others, rename before opening the PR.
- Page: A4, 210 × 297 mm, margins 25.4 mm on every side (Word's default), header and footer 12.7 mm from the page edge. In CSS pixels: margin 96 px, text area 601.70 × 930.52 px.
- The document build adds no text of its own: no section numbers, no "Table N:" or "Figure N:" labels, no title block, no references heading, no equation numbers, no floating of figures. Blocks keep the order the content gives them.
- New documents follow KITS 1.3: content names roles, the skin gives the look.
- Export routes beside the pptx ones: `POST {base}/export/docx`, `GET {base}/download/docx`; Export DOCX in the ⋯ menu only for documents.
- python-docx (MIT) goes in the `[mcp]` extra beside python-pptx, and in `[dev]` as python-pptx is; it is imported inside the export function only. No python-hwpx in PR 1.
- Chrome is the only renderer: no LibreOffice or Hangul Office.
- No raster fixtures outside `docs/` (`tests/test_repository_is_neutral.py`): tests make their PNGs with Pillow in `tmp_path`, and the example uses inline SVG.
- Slides and reports must behave exactly as before (spec anti-goal).
- Run one test with `.venv/bin/python -m pytest -n 0 <path>::<name> -v`; the suite with `.venv/bin/python -m pytest -q`.

## Review Focus

- A table taller than a page: the pour moves tables whole, so it overflows its page; `layout()` must report the overflow, and the docx must still carry every row (tests in Task 7 and Task 10).
- A paragraph or an `ol` that the pour cut across a page must come back as one paragraph and one list whose Word numbering runs on, not restarts at 1 (tests in Task 10 and Task 9).
- An `<img>` whose `src` is missing or points outside the project: export fails with a message naming the `src`, and no file is written (test in Task 10; Task 11's `export_docx` writes only after a successful read, and its failed-export test checks that nothing is left).
- An artifact named in Hangul, such as `보고서`: the file the page's button saves, and the HTTP download, keep the name, through `filename*=UTF-8''…` beside an ASCII fallback (tests in Task 11).
- Content written in the report's shape (`section data-title`, `aside.script`, `cite`, `ol.references`): the build stops and says what to write instead of building a page from it (test in Task 3).

---

### Task 0: Draft the upstream issue

**Files:**
- Create: `/home/users/orot/github/labdeck/docs/superpowers/plans/2026-12-15-html-mcp-documents-issue.md`

- [ ] **Step 1: Write the draft.** Title line: `Documents: write in HTML, hand over docx and hwpx`. The body, in plain English prose without em dashes, Claude footer or private names, covers:
  1. What: a third artifact kind, `document`, one column on A4 with Word's margins, reviewed with the same comments, layout check and Call agent; export to editable `.docx` and `.hwpx`; import of a received `.docx`, `.hwpx` or `.hwp` whose export writes back only the changed paragraphs and cells.
  2. Why: Word and Hangul documents, new ones and received forms, come back often, and HTML is the cheapest thing for an agent to read and write.
  3. The three PRs in order: (1) kind, template, guideline, example, one-column pour, layout check, Export DOCX; (2) Export HWPX; (3) import and patch-on-export with fillable fields.
  4. Dependencies: python-docx (MIT) in PR 1 and python-hwpx (Apache-2.0, lxml only) in PR 2, both pure Python, in the `[mcp]` extra beside python-pptx.
  5. Unchanged: slides and reports, the Chrome-only server, no `.hwp` output.
  6. Questions: the names `document` and `neutral-document`; the dependencies' place; the PR order; whether imported runs may carry the received formatting as data (`data-run`), an exception to KITS 1.3; whether PR 3 should add an upload route and a runtime config write so Import can start from the page, or keep it on the command line; whether `neutral-document` may extend `neutral-report`.
- [ ] **Step 2: Check the prose.** `grep -nP '\x{2014}|\x{2013}|Claude' <file>` prints nothing.
- [ ] **Step 3: Commit in labdeck** (the draft is not posted; the owner posts it with `gh issue create -R MiiKiyoshi/html-mcp-web --body-file …` after reading it):

```bash
cd /home/users/orot/github/labdeck
git add docs/superpowers/plans/2026-12-15-html-mcp-documents-issue.md
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Draft the upstream issue for documents in html-mcp-web"
```

### Task 1: The document kind in the configuration

**Files:**
- Modify: `html_mcp_web/config.py` (`LayoutMode`, `LAYOUT_MODES`, the layout error, `NEUTRAL`, `get_guideline_files`, `guideline_files_for`)
- Modify: `html_mcp_web/server.py:83` (`PRINT_PAGE_SIZES`), `html_mcp_web/pdf_export.py:16` (`PRINT_PAGE_INCHES`), `html_mcp_web/static/artifact.css:8` (the `report` variables block), `html_mcp_web/cli.py:56,192` (plain starter size, `--layout` choices)
- Test: `tests/test_config.py`, `tests/test_server.py`, `tests/test_cli.py`

**Interfaces:**
- Produces: `LayoutMode = Literal["slides", "report", "document"]`; `NEUTRAL["document"] == "neutral-document"`; `_guideline_chain(name: str) -> list[Path]` (base first; `get_guideline_files(config)` becomes `_guideline_chain(config.guideline)` or `[]`); `guideline_files_for(config, layout)` returns the configured chain when its last neutral member is `NEUTRAL[layout]` or it has none, else `_guideline_chain(NEUTRAL[layout])`.

- [ ] **Step 0: Prepare the workspace.**
  - `cd /home/users/orot/github/html-mcp-web && git fetch origin && git status --short && git merge --ff-only origin/main`. Expected: only the five `*.pre-gemini-model-20261029` files are untracked, and main fast-forwards or is already current (56fb718 or later).
  - `python3 -m venv .venv && .venv/bin/pip install -e ".[mcp,dev]"`.
  - `.venv/bin/python -m pytest -q -rf 2>&1 | grep -E "^FAILED|^ERROR| passed| failed" > /tmp/html-mcp-baseline.txt`. These are the failures already present; "no failure beyond the baseline" later means none outside this list.
- [ ] **Step 1: Write the failing tests.**

```python
# tests/test_config.py
def test_config_requires_supported_layout() -> None:   # existing test, new message
    ...
    with pytest.raises(ValueError, match="slides, report or document"):
        Config.from_dict({"artifacts": {"brief": artifact("book")}})

def test_a_document_is_an_artifact_kind() -> None:
    config = Config.from_dict({"artifacts": {"memo": artifact("document", "memo.html")}})
    assert config.artifacts["memo"].layout == "document"

def test_a_document_follows_the_document_guideline_built_on_the_report_one(tmp_path, monkeypatch) -> None:
    from html_mcp_web.config import guideline_files_for
    user = tmp_path / ".config" / "html-mcp-web"
    monkeypatch.setattr(config_module, "USER_CONFIG_DIR", user)
    mine = user / "guidelines" / "neutral-document" / "GUIDELINE.md"
    mine.parent.mkdir(parents=True)
    mine.write_text("---\nextends: neutral-report\n---\n# Document\n", encoding="utf-8")
    built_in = Path(config_module.__file__).resolve().parent.parent / "guidelines"
    report = built_in / "neutral-report" / "GUIDELINE.md"
    for configured in ("neutral-report", "neutral-document", "neutral-slides"):
        config = Config.from_dict({"artifacts": {"memo": artifact("document")}, "guideline": configured})
        assert guideline_files_for(config, "document") == [report, mine]
    config = Config.from_dict({"artifacts": {"memo": artifact("document")}, "guideline": "neutral-document"})
    assert guideline_files_for(config, "report") == [report]
    assert guideline_files_for(config, "slides") == [built_in / "neutral-slides" / "GUIDELINE.md"]

# tests/test_server.py, beside test_report_artifact_uses_portrait_a4_print_page
def test_document_artifact_uses_portrait_a4_print_page(tmp_path: Path) -> None:
    # same body as the report test with layout="document" and alias "memo"
    assert '<html data-html-mcp-layout="document">' in artifact
    assert '@page { size: A4 portrait; margin: 0; }' in artifact
    from html_mcp_web.pdf_export import PRINT_PAGE_INCHES
    assert PRINT_PAGE_INCHES["document"] == PRINT_PAGE_INCHES["report"]

# tests/test_cli.py: add ("document", "210mm", "297mm") to the parametrize of
# test_init_creates_a_viewable_plain_document
```

- [ ] **Step 2: Run them to see them fail.** `.venv/bin/python -m pytest -n 0 tests/test_config.py tests/test_server.py::test_document_artifact_uses_portrait_a4_print_page "tests/test_cli.py::test_init_creates_a_viewable_plain_document" -v`. Expected: FAIL on the new message, the unknown layout and the missing `document` keys.
- [ ] **Step 3: Implement.** Error text `artifact {alias!r} layout must be slides, report or document`. `PRINT_PAGE_SIZES["document"] = "A4 portrait"`, `PRINT_PAGE_INCHES["document"] = (21.0 / 2.54, 29.7 / 2.54)`. In `artifact.css` the report block's selector becomes `html[data-html-mcp-layout="report"], html[data-html-mcp-layout="document"]`. `cli.py`: `choices=["slides", "report", "document"]`; the plain starter is `210mm` by `297mm` for any layout but slides. The existing guideline test (`test_an_artifact_follows_the_neutral_guideline_of_its_layout`) must keep passing unchanged.
- [ ] **Step 4: Run the same command and `tests/test_config.py` whole.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/config.py html_mcp_web/server.py html_mcp_web/pdf_export.py html_mcp_web/static/artifact.css html_mcp_web/cli.py tests/test_config.py tests/test_server.py tests/test_cli.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document is a third kind of artifact, on A4"
```

### Task 2: The neutral-document guideline

**Files:**
- Create: `guidelines/neutral-document/GUIDELINE.md`
- Modify: `guidelines/README.md` (three neutral guidelines; `neutral-document` extends `neutral-report`)
- Test: `tests/test_mcp_server.py`

**Interfaces:**
- Consumes: `NEUTRAL`, `guideline_files_for` from Task 1.

- [ ] **Step 1: Write the failing test** `test_guide_gives_a_document_the_report_guideline_and_its_own`, built like `test_guide_gives_each_artifact_the_neutral_guideline_of_its_layout`: add `"memo": {"layout": "document", "main": "memo/document.html"}` (a plain page file) with `guideline: neutral-report`. Assert `guided(mcp, "memo")["read"][-2:] == [str(built_in / "neutral-report" / "GUIDELINE.md"), str(built_in / "neutral-document" / "GUIDELINE.md")]`, `guided(mcp, "slides")["read"][-1] == str(built_in / "neutral-slides" / "GUIDELINE.md")`, and `/state` gives `artifacts["memo"]["neutral_guideline"] is True`.
- [ ] **Step 2: Run it.** `.venv/bin/python -m pytest -n 0 tests/test_mcp_server.py::test_guide_gives_a_document_the_report_guideline_and_its_own -v`. Expected: FAIL, the file is missing.
- [ ] **Step 3: Write the guideline.** Front matter `extends: neutral-report`. An opening paragraph: the guideline is for a document set as one column on A4 (a proposal, an application, a letter, a filled form); neutral-report's clauses hold except those restated here, whose numbers they keep, and these win where the two differ. Restate, each in neutral-report's clause format:
  - 1.2: headings, captions and their numbers are the content's own; a form the requester gave keeps its headings, numbering and order as requester decisions (1.5).
  - 4.7: headings are written in the document's language, worded and numbered as its kind or form has them; no English Title Case rule.
  - 5.1: a figure is drawn at the text width, or narrower when it reads there; nothing spans columns.
  - 5.8: figures and tables stand where they are written, in reading order. The builder numbers nothing: a caption carries a number only when the author writes it, and the text cites it by that number.
  - Article 6, "The document", replacing the paper's: 6.1 the kind or the form sets the parts and their order, and no paper section order applies; 6.2 no abstract unless the requester asks; 6.3 the header and footer carry the document's name and the page number, and more only when the requester asks; 6.4 each paragraph is one line of thought, and a Korean document keeps the style of its kind (the plain written style ending in -다 for prose, the noun endings of a form's items such as -함 or -음 where the form or the requester's sample uses them); 6.5 layout errors are cleared by rewriting sentences as in the report's 6.5, with a head left at a page's foot in place of a column's; 6.6 text the receiver must edit in Word stays text, since a drawing or formula reaches Word as a picture.
- [ ] **Step 4: Run the test and `tests/test_config.py`.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add guidelines/neutral-document/GUIDELINE.md guidelines/README.md tests/test_mcp_server.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document follows the report's guideline and the neutral-document rules on it"
```

### Task 3: The content of a document

**Files:**
- Modify: `html_mcp_web/template_content.py` (add `DocumentContent`, `parse_document_content`)
- Test: `tests/test_document_content.py` (new)

**Interfaces:**
- Produces:
  - `DocumentContent(title: str, lang: str, tables: str, header: Element | None, footer: Element | None, blocks: list[Element])`, frozen dataclass. `blocks` are the element children of `<body>` other than `header` and `footer`, in order. `_group_head_rows` and `_mark_shifted_rows` run once on the `body` element: they look at descendants only, so a top-level `table` passed alone would be skipped.
  - `parse_document_content(path: Path) -> DocumentContent`, raising `ValueError` with these messages:
    - two titles or bodies: `content requires exactly one title and one body` (as today)
    - a `section` child: `a document is a body of blocks in order: write the part "<data-title>" as a heading (h1 to h6) followed by its blocks, without section`
    - `aside.script` anywhere: `a document has no speaker script`
    - `cite` or `ol.references` anywhere: `a document numbers no references: write a reference in the text, or as the content's own list`
    - an `hr` without class `page-break`: `hr in a document is a page break: write <hr class="page-break">`
    - two `header` or two `footer` children: `a document takes at most one header and one footer`
    - non-blank text directly in `body`: `text outside a block element`
    - `data-tables` other than `plain` or empty: the report's message
  - `data-author`, `data-meta` and `data-sub` are ignored; `lang` defaults to `en`.

- [ ] **Step 1: Write the failing tests:** `test_a_document_is_its_blocks_in_order` (tags of `blocks` == `["h1", "p", "ol", "figure", "hr", "p", "table"]`, title and `lang == "ko"` read, and the last table, written with a row of `th` cells and no `thead`, now has that row in a `thead`), `test_header_and_footer_stand_apart_from_the_blocks` (`footer` holds a `span.page-number`; neither is in `blocks`), `test_content_in_the_report_shape_says_what_to_write_instead` (a `<section data-title="Method">` raises with `"Method"` and `h1 to h6` in the message), `test_scripts_citations_and_bare_rules_stop_the_build` (parametrized over the four inputs and their messages), `test_one_header_and_one_footer`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_document_content.py -v`. Expected: FAIL, ImportError.
- [ ] **Step 3: Implement `parse_document_content`** beside `parse_template_content`, reusing `ContentParser` and `_elements`.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/template_content.py tests/test_document_content.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document's content is its blocks in order, with a header and a footer"
```

### Task 4: The document build and the neutral-document template

**Files:**
- Create: `html_mcp_web/document/__init__.py` (`from .build import build`), `html_mcp_web/document/build.py`, `html_mcp_web/document/skeleton.css`
- Create: `templates/neutral-document/build.py` (the shim of `templates/neutral-report/build.py`, calling `html_mcp_web.document.build`), `templates/neutral-document/skin.css` (the faces of `templates/neutral-report/skin.css`), `templates/neutral-document/fonts/` (copies of the six `.woff2`, `LICENSE` and `VERSION` from `templates/neutral-report/fonts/`), `templates/neutral-document/README.md`
- Test: `tests/test_document_template.py` (new), `tests/documents.py` (new helper), `tests/test_skin_contract.py` (add `html_mcp_web/document/skeleton.css` and `templates/neutral-document/skin.css` to the sheets `test_the_browser_rule_stands_once_and_says_why` checks)

**Interfaces:**
- Consumes: `parse_document_content` (Task 3); `prepare_body`, `document_assets`, `inline_woff2`, `COMPONENTS` from `html_mcp_web.kits`; `PAGINATE_SCRIPT`, `POUR_HYPHENS`, `set_pages` imported by name from `html_mcp_web.report.build` (so a test can patch `html_mcp_web.document.build.set_pages`).
- Produces:
  - `build(content_path: Path, output_path: Path, skin_dir: Path) -> None`, printing `<output>: <n> blocks`.
  - The pour document: `<body[ data-tables]>` holding `<main class="pages"></main>`, then `<template id="page-header">` and `<template id="page-footer">` (each only when the content has one, holding its prepared inner HTML with `span.page-number` empty), then `<div id="report-flow" data-columns="1">` whose top-level blocks carry `data-block="0"`, `"1"`, … in content order, then the assets, `POUR_HYPHENS` and `PAGINATE_SCRIPT`.
  - `tests/documents.py`: `build_document(tmp_path: Path, html: str) -> Path`, writing `content.html` and building `document.html` with `templates/neutral-document/build.py` in a subprocess (`PYTHONPATH` = the checkout), as `run_in_report` does.

- [ ] **Step 1: Write the failing test** `test_the_flow_adds_no_text_of_its_own` (no browser; `monkeypatch.setattr(engine, "set_pages", lambda document: document.read_text(encoding="utf-8"))` with `engine = importlib.import_module("html_mcp_web.document.build")`). Content: `h1`, two `p` (one `p.eq` with `$$a=b$$`), an `ol`, a `figure` holding an `img` and a `figcaption`, a `figure` holding a `table`, a footer with `span.page-number`. Assert: `'id="report-flow" data-columns="1"'` in the output; the blocks carry `data-block="0"` to `data-block="5"` in content order; in the flow and template markup, the part of the output before the first `<script` (the inlined pour script names these classes itself), none of `secno`, `caption-label`, `title-block`, `eqno`, `running-head`, `References` occurs; `<template id="page-footer">` holds `class="page-number"`; no `page-header` template; `"6 blocks"` in the captured output.
- [ ] **Step 2: Run it.** `.venv/bin/python -m pytest -n 0 tests/test_document_template.py::test_the_flow_adds_no_text_of_its_own -v`. Expected: FAIL, no module `html_mcp_web.document`.
- [ ] **Step 3: Implement the build.** Blocks and header and footer go through `prepare_body(html, {}, {}, lang, FAMILIES)` with the report's `FAMILIES`. `document_assets` is given the flow together with the header and footer HTML, so the CJK subset holds a Korean header's letters too. CSS is `COMPONENTS`, then `skeleton.css`, then the skin's `skin.css` with its fonts inlined, as the report build does. `skeleton.css` holds the frame and the look, with these values:
  - Page and frame: `section.page` 210 × 297 mm; `.page-body` at left and top 25.4 mm, 159.2 × 246.2 mm; `.columns` and `.column` fill it; `.page-header` at top 12.7 mm and `.page-footer` at bottom 12.7 mm, both 159.2 mm wide from 25.4 mm, sans 9 pt; `#report-flow` off screen, 159.2 mm wide.
  - Text: 11 pt serif on a 16.5 pt line, 17.6 pt in `html:lang(ko)`; paragraphs justified, no first-line indent, 6 pt apart; `hyphens: manual`; `--letter-cap: 0.05em`. Copy from `report/skeleton.css` the set-line rules (`.ln`, `.ln.j`, `.ln.set`, `.ln .ls`, `.ln :is(.katex, code)`, `.ln.h::after`, `p.split`) and the `--serif`, `--sans`, `--mono`, `--math-scale` variables.
  - Heads: sans bold, h1 16 pt, h2 14 pt, h3 12 pt, h4 to h6 11 pt, 12 pt above and 6 pt below.
  - Lists: 18 pt indent per level. `ol` types by level are `decimal`, then `lower-alpha` (`hangul` under `:lang(ko)`), then `lower-roman`. `ul` markers by level are `disc`, `circle`, `square`.
  - Tables: collapsed 0.5 pt solid borders on every cell, cells padded 2 pt 5 pt, 10 pt text. Figures centred with 6 pt above and below; `figcaption` 10 pt, centred.
  - `hr.page-break` has no border, height or margin.

  The template README states the content format: blocks directly in `body` (`h1` to `h6`, `p`, `ul`, `ol`, `table`, `figure`, `pre`, `div` wrappers, `hr.page-break`), `header` and `footer` with `span.page-number`, `<title>`, `data-lang`, `data-tables`; that nothing is numbered or labelled by the builder; the faces (Libertinus Serif and Sans, OFL, with Hangul in the Noto CJK KR faces the builder embeds); and that Export DOCX names Times New Roman and Batang for serif text, Arial and Malgun Gothic for sans, Consolas for code.
- [ ] **Step 4: Run it.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/document templates/neutral-document tests/test_document_template.py tests/documents.py tests/test_skin_contract.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A document is built as one flow of its own blocks, with nothing added"
```

### Task 5: The pour sets one column a page

**Files:**
- Modify: `html_mcp_web/report/build.py` (`PAGINATE_SCRIPT` only)
- Test: `tests/test_document_template.py`

**Interfaces:**
- Consumes: the pour document of Task 4.
- Produces, in a built document: `main.pages > section.page`, each holding an optional `div.page-header`, `div.page-body > div.page-top + div.columns > div.column[data-layout-guard]` (one column), and an optional `div.page-footer`, with every `.page-number` filled with that page's number. The parts of a cut block share its `data-block`. A paragraph part cut inside a word ends with `<span class="pour-hyphen">‐</span>` and no bare hyphen. `hr.page-break` is the last child of its page's column.

- [ ] **Step 0: Record the report baseline.** Build `examples/neutral-report/content.html` twice with `templates/neutral-report/build.py` into `/tmp/report-a.html` and `/tmp/report-b.html` and `cmp` them. If they are identical, keep `/tmp/report-a.html` as the baseline. If they differ, note which bytes differ and compare only the rest in Step 5.
- [ ] **Step 1: Write the failing browser tests** (`@needs_browser`, built with `build_document`, read with the `launch()` browser the way `run_in_report` reads a report):
  - `test_a_document_pours_one_column_on_a4_with_word_margins`: 40 paragraphs of a long sentence, one with a `<b>` run. Every page has one `.column`, whose box against its page is left 96 ± 0.5, top 96 ± 0.5, width 601.70 ± 0.5, height 930.52 ± 0.5. No child ends below the column's foot unless it is the column's only child. For each `data-block`, the joined text of its parts, spaces collapsed, equals the source paragraph's.
  - `test_blocks_keep_the_order_of_the_content`: a tall `figure` (an svg 500 px high) between paragraphs. The `data-block` numbers read page by page, column child by column child, never decrease.
  - `test_a_page_break_starts_the_next_page`: the block after `hr.page-break` is the first child of the next page's column.
  - `test_every_page_repeats_the_header_and_numbers_its_footer`: the `.page-footer .page-number` texts are `["1", "2", …]` for every page, and each page has the header's text.
  - `test_a_head_goes_on_with_its_text`: an `h4` placed so it would land on a page's last line; no column ends with a heading.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_document_template.py -v`. Expected: FAIL. Without the switch the pour builds two columns and `JSON.parse` of the missing running head throws.
- [ ] **Step 3: Implement.** Add `const single = pristine.dataset.columns === "1";` and use it at each switch:
  - `newPage`: one column; no running head; clone `#page-header` and `#page-footer` content into `div.page-header` and `div.page-footer`, and fill `.page-number` with the page's number.
  - `head`: `JSON.parse` only when `!single`.
  - `isFloat`: `!single && node.tagName === "FIGURE"`.
  - The keep-with-next head test (both regexes): `/^H[1-6]$/` when single, `/^H[23]$/` otherwise.
  - An `hr.page-break` block is appended, then `nextColumn()`.
  - `nextColumn` opens a page at `columnIndex === (single ? 1 : 2)`.
  - `splitParagraph` appends the `span.pour-hyphen` in place of the bare "‐" when single.
  - Skip `spread` and `balance` when single.

  The two-column path must stay as it is.
- [ ] **Step 4: Run them, then the report tests.** Run `.venv/bin/python -m pytest -n 0 tests/test_document_template.py tests/test_report_template.py "tests/test_cli.py::test_neutral_report_builds_a_numbered_flow_for_the_columns" -v`. Expected: PASS.
- [ ] **Step 5: Compare the report with the baseline.** Rebuild the example report to `/tmp/report-c.html`; `cmp /tmp/report-a.html /tmp/report-c.html` prints nothing (or differs only where Step 0 found run-to-run differences).
- [ ] **Step 6: Commit.**

```bash
git add html_mcp_web/report/build.py tests/test_document_template.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The pour sets a document one column a page, with its header and page numbers"
```

### Task 6: Init and the example document

**Files:**
- Modify: `html_mcp_web/cli.py` (the template starter content per layout), `html_mcp_web/agent/init.md` (Layout, Template, Guideline choices; `--layout <slides|report|document>`), `.gitignore` (`examples/neutral-document/.html-mcp-web/`)
- Create: `examples/neutral-document/.html-mcp-web.yaml`, `examples/neutral-document/content.html`, `examples/neutral-document/document.html` (built)
- Test: `tests/test_cli.py`

- [ ] **Step 1: Write the failing test.** Extend `test_init_builds_missing_template_output` with `pytest.param("document", marks=<the report's Chrome skip>)`. For a document it parses the starter with `parse_document_content` (one `h1` and one `p` among `blocks`) and checks the output holds `data-frozen` and one `class="column"` per page.
- [ ] **Step 2: Run it.** Expected: FAIL. The starter has the report's shape and the document parser refuses it.
- [ ] **Step 3: Implement.** For `--layout document` with a template, the starter is `<!doctype html>\n<meta charset="utf-8">\n<title>Untitled</title>\n<body>\n<h1>Untitled</h1>\n<p>Add your content here.</p>\n</body>\n`. `init.md` lists `document, A4, one column` with defaults `neutral-document` (template: "a Word-style document, one column") and `neutral-document` (guideline). Write the example in English: a two-page request for a second build runner, with a header, a footer with `span.page-number`, `h1` to `h3`, an `ol` with a nested `ol`, a table with a `rowspan` and a `colspan`, an inline-SVG figure with its caption, and a page break. Its yaml mirrors `examples/neutral-report/.html-mcp-web.yaml` (alias `document`, port 8878, guideline omitted). Build `document.html` with the template's builder.
- [ ] **Step 4: Run** `tests/test_cli.py` and `tests/test_config.py::test_the_example_configurations_load`. Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/cli.py html_mcp_web/agent/init.md .gitignore examples/neutral-document/.html-mcp-web.yaml examples/neutral-document/content.html examples/neutral-document/document.html tests/test_cli.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Init starts a document, and an example shows one"
```

### Task 7: The layout check on one column

**Files:**
- Modify: `html_mcp_web/static/layout-check.js:412-560`
- Test: `tests/test_document_browser.py` (new)

- [ ] **Step 1: Write the failing test** `test_a_document_page_is_checked_on_its_one_column`, built like `test_a_report_head_keeps_its_text_and_a_word_space_stays_narrow` in `tests/test_browser.py`, with `layout: document`. Page 1 has one `.column[data-layout-guard]` 380 px high, holding a justified `p` with `word-spacing: 14px` and then `<h4>Lonely head</h4>`. Its last block ends well above the foot. Page 2's guard holds a table 1200 px tall. Assert:
  - exactly one error contains `head "Lonely head" stands at the foot of the page without two lines of its text`;
  - one error contains `opens a word space`;
  - one error starts `page 2 content overflows its content area (height`;
  - no warning contains `above the foot of the text area`.
- [ ] **Step 2: Run it.** `.venv/bin/python -m pytest -n 0 tests/test_document_browser.py -v`. Expected: FAIL, the head and word-space checks run only for reports.
- [ ] **Step 3: Implement.** `const flowed = layout === "report" || layout === "document"` takes the place of `report` in the wasted-last-line, head and justified checks. The underfull warning stays report only. In a document, heads are `:scope > :is(h1, h2, h3, h4, h5, h6)`. The search for what follows a head skips only heads, since figures do not float. The message names `the foot of the page`.
- [ ] **Step 4: Run it, then** `.venv/bin/python -m pytest -n 0 tests/test_browser.py -k "report or column" -v`. Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/static/layout-check.js tests/test_document_browser.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The layout check reads a document's one column as it reads a report's"
```

### Task 8: figure() for documents

**Files:**
- Modify: `html_mcp_web/pdf_export.py` (`ISOLATE_FIGURE`, `print_figure_pdf`), `html_mcp_web/server.py:1037-1054` (`render_figure`), `html_mcp_web/mcp_server.py:456-466` (the `number` description and docstring), `templates/PRODUCTION.md` 5.1
- Test: `tests/test_document_template.py`

**Interfaces:**
- Produces: `print_figure_pdf(artifact_url: str, number: int, labelled: bool = True) -> bytes`. When `labelled` is false, figure N is the Nth `figure` in document order that holds no `table`, and the error for a missing one reads `the document has no drawing N`. `render_figure` accepts `report` and `document` and passes `labelled=layout == "report"`; any other layout gets the 400 `a figure is exported from a report or a document artifact`.

- [ ] **Step 1: Write the failing test** `test_a_document_figure_prints_by_its_place_among_the_drawings`, modelled on `test_a_figure_prints_alone_on_a_sheet_of_its_size_with_its_text` in `test_report_template.py`. The document has an svg 300 × 100, then a table figure, then an svg 200 × 150. `print_figure_pdf(url, 2, labelled=False)` gives one page of 200 × 150 px (150 × 112.5 pt); `number=3` raises `ValueError` with `no drawing 3`.
- [ ] **Step 2: Run it.** Expected: FAIL (unexpected keyword `labelled`).
- [ ] **Step 3: Implement.** Pass `labelled` as `arguments[1]`. The `number` description reads "The figure's number: in a report, as its caption reads it; in a document, its place among the document's drawings, from 1." PRODUCTION 5.1 says the same for documents.
- [ ] **Step 4: Run it and** `tests/test_report_template.py::test_a_figure_prints_alone_on_a_sheet_of_its_size_with_its_text`. Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/pdf_export.py html_mcp_web/server.py html_mcp_web/mcp_server.py templates/PRODUCTION.md tests/test_document_template.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "figure() prints a document's drawing by its place"
```

### Task 9: The page model and the Word writer

**Files:**
- Create: `html_mcp_web/document/model.py` (dataclasses only in this task), `html_mcp_web/docx_export.py`
- Modify: `pyproject.toml` (`"python-docx>=1.1"` in `mcp` after `python-pptx` and in `dev`)
- Test: `tests/test_docx_export.py` (new; `docx = pytest.importorskip("docx")`)

**Interfaces:**
- Produces, in `html_mcp_web/document/model.py` (lengths in points unless named mm):
  - `Picture(data: bytes, width: float, height: float)`
  - `Run(text: str = "", bold=False, italic=False, underline=False, color: str = "000000", size: float = 11.0, face: str = "serif", link: str | None = None, sup=False, sub=False, field: str | None = None, picture: Picture | None = None)`. `text` "\n" is a line break, `face` is `serif`, `sans` or `mono`, `field` is `"PAGE"` or None, and `size` is a multiple of 0.5.
  - `Paragraph(runs: list[Run], align: str = "left", indent_left=0.0, indent_right=0.0, first_line=0.0, space_before=0.0, line_height: float | None = None, heading: int | None = None, caption=False)`
  - `ListItem(paragraph: Paragraph, list_id: int, level: int, ordered: bool, format: str, start: int = 1)`. `format` is the CSS `list-style-type` at that level.
  - `Border(width: float, color: str)`; `Cell(row: int, column: int, paragraphs: list[Paragraph], rowspan=1, colspan=1, borders: dict[str, Border | None] = <all four None>, fill: str | None = None)`; `Table(widths: list[float], rows: int, cells: list[Cell], header_rows: int = 0, align: str = "center")`; `PageBreak()`
  - `PageSetup(width=210.0, height=297.0, top=25.4, right=25.4, bottom=25.4, left=25.4, header=12.7, footer=12.7)`, all mm
  - `DocumentModel(blocks: list[Paragraph | ListItem | Table | PageBreak], page: PageSetup = PageSetup(), header: list[Paragraph] = [], footer: list[Paragraph] = [], title: str = "", lang: str = "en")`
- Produces, in `html_mcp_web/docx_export.py`:
  - `FACES = {"serif": ("Times New Roman", "Batang"), "sans": ("Arial", "Malgun Gothic"), "mono": ("Consolas", "Malgun Gothic")}`: (`w:ascii`/`w:hAnsi`, `w:eastAsia`)
  - `NUMBER_FORMATS = {"decimal": "decimal", "decimal-leading-zero": "decimalZero", "lower-alpha": "lowerLetter", "lower-latin": "lowerLetter", "upper-alpha": "upperLetter", "upper-latin": "upperLetter", "lower-roman": "lowerRoman", "upper-roman": "upperRoman", "hangul": "ganada", "hangul-consonant": "chosung"}`; an unknown ordered type is `decimal`
  - `BULLETS = {"disc": "•", "circle": "◦", "square": "▪"}`; a quoted string type is its trimmed text; anything else is "•"
  - `write_docx(model: DocumentModel, out_path: Path) -> dict[str, Any]`, returning `{"path", "paragraphs", "lists", "tables", "pictures"}`

- [ ] **Step 1: Write the failing tests** (no browser; each builds a `DocumentModel` by hand, writes it, and reads it back with `docx.Document` and its XML):
  - `test_the_page_is_a4_with_word_margins`: `w:pgSz` has `w:w="11906"` and `w:h="16838"`; `w:pgMar` has top, right, bottom and left `"1440"`, header and footer `"720"`.
  - `test_headings_and_captions_take_word_styles_and_the_page_look`: `heading=2` gives style name `Heading 2` with run size `Pt(14)`, bold True and colour `RGBColor(0, 0, 0)` written out, so the style's blue does not show; `caption=True` gives `Caption`; `align="justify"` gives `WD_ALIGN_PARAGRAPH.JUSTIFY`; `line_height=16.5` gives `w:spacing` with `w:line="330"` and `w:lineRule="atLeast"`; `space_before=6` gives `w:before="120"` and `w:after="0"`.
  - `test_runs_keep_their_marks`: bold, italic, underline, `sup`, `sub`, size 10.5 and colour `C00000` read back. A run with `link="https://example.com/a?b=1&c=2"` sits in a `w:hyperlink` whose `r:id` names an external relationship with that target.
  - `test_every_run_names_its_east_asian_face`: a serif run in a body paragraph, a table cell, a list item and the footer all have `w:rFonts` with `w:ascii="Times New Roman"` and `w:eastAsia="Batang"`. A sans run has `Arial` and `Malgun Gothic`. With `lang="ko"`, the Normal style's `w:lang` has `w:eastAsia="ko-KR"`.
  - `test_lists_number_through_their_own_definitions`: list 7 has level 0 `decimal` with `start=3` and level 1 `hangul`, in three items written as two separate `ListItem` runs of the same `list_id` (the cut case). List 9 is level 0 `disc`. Every list 7 paragraph has one `numId` and the list 9 paragraphs another. In list 7's `w:abstractNum`, `w:lvl w:ilvl="0"` has `numFmt` `decimal`, `lvlText` `%1.` and `start` `3`, and `ilvl="1"` has `ganada` and `%2.`. List 9 level 0 has `bullet` and `•`. Item indent: `indent_left=36, first_line=-18` gives `w:ind w:left="720" w:hanging="360"`. Parametrize `hangul-consonant` to `chosung`.
  - `test_tables_keep_merges_widths_borders_and_head`: 3 × 3, widths `[72, 144, 144]` give `w:gridCol` `1440`, `2880`, `2880`. Cell (0,0) has rowspan 2 and cell (0,1) colspan 2, so `table.cell(0,0)._tc is table.cell(1,0)._tc` and `table.cell(0,1)._tc is table.cell(0,2)._tc`. A `Border(1.0, "000000")` top gives `w:top w:val="single" w:sz="8" w:color="000000"`, and a None side `w:val="nil"`. Row 0 has `w:tblHeader`, `fill="EEEEEE"` gives `w:shd w:fill="EEEEEE"`, and the cell texts read back.
  - `test_pictures_are_embedded_at_their_drawn_size`: a 30 × 15 PNG made with Pillow, as `Picture(png, 72, 36)` in a centred paragraph, gives `inline_shapes[0]` of `Pt(72)` × `Pt(36)`.
  - `test_header_and_footer_carry_a_page_field`: the header text reads back; the footer paragraph has `w:fldChar w:fldCharType="begin"`, a `w:instrText` whose stripped text is `PAGE`, and `w:fldChar w:fldCharType="end"`.
  - `test_a_page_break_is_a_word_page_break`: `w:br w:type="page"` stands between the two paragraphs.
  - `test_an_empty_document_still_opens`: `blocks=[]` reads back with at least one paragraph.
- [ ] **Step 2: Add the dependency and run them.** `.venv/bin/pip install -e ".[mcp,dev]"`. If PyPI cannot be reached, use `.venv/bin/pip install --no-index --find-links /home/users/orot/github/labdeck python-docx`; the 1.2.0 wheel and its lxml and typing_extensions wheels sit there untracked, for Python 3.11. Then `.venv/bin/python -m pytest -n 0 tests/test_docx_export.py -v`. Expected: FAIL, ImportError.
- [ ] **Step 3: Implement `write_docx`** on `docx.Document()`, the default template, which has Heading 1 to 6, Caption and List Paragraph. Lengths go in twips: `Twips(round(mm / 25.4 * 1440))` and `Twips(round(pt * 20))`. Each run gets every mark written explicitly. python-docx has no API for `w:eastAsia`, hyperlinks, fields or numbering definitions, so build those with `OxmlElement` and `qn`: hyperlinks through `part.relate_to(url, RT.HYPERLINK, is_external=True)`, and one `w:abstractNum` plus one `w:num` per `list_id` in `document.part.numbering_part`. Merge table cells before filling them. Import `docx` inside the function.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add pyproject.toml html_mcp_web/document/model.py html_mcp_web/docx_export.py tests/test_docx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A page model of a document is written as an editable docx"
```

### Task 10: Reading the built page into the model

**Files:**
- Modify: `html_mcp_web/document/model.py` (add `JS_READ`, `JS_SHOT`, `read_document`)
- Test: `tests/test_docx_export.py`

**Interfaces:**
- Consumes: the built page of Task 5; `chrome()` from `html_mcp_web/chrome.py`; the model of Task 9.
- Produces: `read_document(html_url: str, project_dir: Path) -> DocumentModel`. It raises `ValueError("the artifact has no section.page")` for a page without pages, and `FileNotFoundError(f"image {src!r} is not a file inside the project")` for an `img` outside the project or missing (the pptx exporter's rule).

- [ ] **Step 1: Write the failing browser tests** (`@needs_browser`, built with `build_document`, the PNG made with Pillow in `tmp_path/fig/box.png`):
  - `test_the_built_page_reads_back_as_its_blocks`. The content is a Korean document (`data-lang="ko"`) with a header, a footer with `span.page-number`, an `h1`, and a paragraph holding `<b>굵게</b>`, `<a href="https://example.com/">링크</a>` and `$x^2$`. Then come an `ol` whose second item has a nested `ol`, a `figure` with the PNG and a `figcaption`, a table with a `thead` row, a `rowspan` and a `colspan`, an `hr.page-break` and a last `p`. Assert:
    - the block kinds in order;
    - `heading == 1` on the first block;
    - the bold run's text and `bold`, the link run's `link`;
    - a math run whose `picture.data` starts with `b"\x89PNG"`;
    - the list items' levels `[0, 0, 1, …]`, one `list_id`, formats `decimal` at level 0 and `hangul` at level 1;
    - a centred paragraph whose one picture's data equals the PNG file's bytes, followed by a `caption=True` paragraph;
    - the table's `header_rows == 1`, its spans, and its widths summing to the table's drawn width × 0.75 within 1 pt;
    - a `PageBreak` before the last paragraph;
    - a footer run with `field == "PAGE"`;
    - `page` equal to `PageSetup()` within 0.1 mm.
  - `test_a_paragraph_and_a_list_cut_by_a_page_come_back_whole`: a 60-item `ol` and a paragraph long enough to cross a page. The paragraph is one `Paragraph` whose joined text equals the source text with spaces collapsed and contains no "‐". The 60 items share one `list_id`. Then `write_docx` gives all 60 one `numId`.
  - `test_a_table_taller_than_a_page_keeps_every_row`: 80 rows give a `Table` with `rows == 80`.
  - `test_an_image_outside_the_project_or_missing_stops_the_read`: parametrized over `../<name>-outside.png`, a file Pillow writes beside `tmp_path`, and `fig/missing.png`. Each raises `FileNotFoundError` whose message holds the `src`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_docx_export.py -k "read or cut or taller or outside" -v`. Expected: FAIL, no `read_document`.
- [ ] **Step 3: Implement.**
  - Chrome and waiting: launch with `--window-size=1400,900` and `--force-device-scale-factor=3`, and wait as `export_pptx` does (`JS_READY`). Then add a style that sets `section.page` to `transform: none; margin: 0 auto` with `!important`, as pptx's `JS_SETUP` does but keeping the page's size. The served `/artifact` URL that Task 11 reads gets `artifact.css`, which scales and offsets the page; a `file://` build does not.
  - What `JS_READ` returns: one JSON object holding the page setup, title, lang, header, footer and blocks.
  - Walk: every `section.page` in order, then each `.column` child, by this table:

    | page element | model |
    |---|---|
    | `h1` to `h6` | `Paragraph(heading=n)` |
    | `p`, `pre`, a leaf `div` or `blockquote` with text | `Paragraph` |
    | `figcaption` | `Paragraph(caption=True)` |
    | `ul`, `ol` | a `ListItem` per `li`; nested lists add 1 to `level`; `list_id` is the top list's `data-block`; `format` is the computed `list-style-type`; `start` comes from the first item's `ol.start` |
    | `table`, also inside `div.table-fit` or a `figure` | `Table`; the grid columns come from the cells' left edges, `header_rows` from `thead` rows; a cell's `p` or `div` children are its paragraphs, and a list in a cell becomes one paragraph per item, its marker written as text |
    | `img` with a raster `src` | a picture run, its bytes from the project file or the data URI |
    | inline `svg`, `.svg-html`, `canvas`, an svg `img`, `.katex`, `.katex-display` | a picture run from a screenshot of the element, marked `data-model-shot="N"` and taken by `JS_SHOT` |
    | `figure` | its children in order |
    | `hr.page-break` | `PageBreak` |
    | any other container | its children in order |

  - Merging: a column child whose `data-block` equals the last top-level block's continues it. A paragraph appends its runs; a list continues its items.
  - Lifted from `pptx_export.py`'s `runsOf`, `paraOf` and table walk, with these changes:
    - `.ln` counts as inline and `.ls` adds nothing;
    - letter and word spacing are dropped;
    - `.pour-hyphen` is skipped;
    - `span.page-number` becomes a run with `field: "PAGE"`;
    - `face` is `mono` when the computed family matches `/mono/i`, `sans` when it matches `/sans/i`, `serif` otherwise;
    - underline comes from `u`, `ins` or `text-decoration-line` on the element or an ancestor inside the block;
    - size is px × 0.75 rounded to 0.5 pt, colour is six hex digits;
    - `indent_left` and `indent_right` are the block's offsets inside the column; `first_line` is `text-indent`, and for an item minus its list's `padding-left`; `space_before` is the gap to the previous block in the same column, 0 at a column's top and for a continued part.
  - Page setup: the page from `section.page`, the margins from `.page-body`, header and footer from `.page-header` and `.page-footer` (12.7 when absent), all in mm rounded to 0.1.
  - Do not change `pptx_export.py`.
- [ ] **Step 4: Run them.** Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/document/model.py tests/test_docx_export.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "A built document is read back as its blocks, cut parts joined"
```

### Task 11: Export DOCX from the page and over HTTP

**Files:**
- Modify: `html_mcp_web/docx_export.py` (add `export_docx`), `html_mcp_web/server.py` (`_export_docx`, `export_docx`, `download_docx`, `default_docx_path`, `_attachment`, two routes beside the pptx ones at `:2085`), `html_mcp_web/static/index.html:46` (the button), `html_mcp_web/static/page/export.js`, `html_mcp_web/static/page/artifact-tabs.js:76`
- Test: `tests/test_docx_export.py`, `tests/test_document_browser.py`

**Interfaces:**
- Produces:
  - `export_docx(html_url: str, out_path: Path, project_dir: Path) -> dict[str, Any]`: `write_docx(read_document(html_url, project_dir), out_path)`. Nothing is written when the read fails.
  - `POST {base}/export/docx` with optional `{"out": <path in the project>}`, defaulting to `export/<alias_file_name>.docx`, returns the dict. An `out` outside the project gets 400; a layout other than `document` gets 400 `docx export applies to document artifacts`; a failure gets 503 `docx export failed: <error>`. Like the pptx route, it reads the screen URL under `pdf_lock`.
  - `GET {base}/download/docx`: built in a temporary folder, content type `application/vnd.openxmlformats-officedocument.wordprocessingml.document`, `Content-Disposition` from `_attachment(f"{alias}.docx")`.
  - `_attachment(name: str) -> str`: `attachment; filename="<name, or document.docx when name is not ASCII>"; filename*=UTF-8''<urllib.parse.quote(name, safe="")>`.
  - Button `<button id="download-docx-btn" class="download-btn" type="button" role="menuitem" data-label="Export DOCX" title="Export the document as an editable docx">Export DOCX</button>` after Export PPTX, hidden unless `artifact.layout === "document"`.
  - `export.js` exports `downloadName(disposition: string, format: string) -> string`. It returns the decoded `filename*=UTF-8''…` when present, else the quoted `filename`, else `` `${format}.${format}` ``. `download()` uses it, so the saved file keeps a Hangul name.

- [ ] **Step 1: Write the failing tests.**
  - `test_export_route_writes_inside_the_project` (browser), modelled on `tests/test_pptx_export.py`'s route test, on a project with `memo` (a built document), `보고서` (the same document in its own folder) and `talk` (a plain slides page). Assert:
    - `POST /artifacts/memo/export/docx` with `{"out": "export/memo.docx"}` writes that file, which `docx.Document` opens, and whose `w:pgMar` has `w:left="1440"` and `w:top="1440"` (the served page reads as the built file does);
    - `{"out": "../x.docx"}` gives 400;
    - `/artifacts/talk/export/docx` gives 400, and `/artifacts/memo/export/pptx` gives 400;
    - `GET /artifacts/memo/download/docx` has `Content-Disposition` `attachment; filename="memo.docx"; filename*=UTF-8''memo.docx` and leaves the project's file list unchanged;
    - `GET /artifacts/%EB%B3%B4%EA%B3%A0%EC%84%9C/download/docx` has `attachment; filename="document.docx"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C.docx`.
  - `test_a_document_without_pages_fails_to_export_and_writes_nothing` (browser): a `document` artifact whose main is `<!doctype html><html><body></body></html>` gives 503 whose text starts `docx export failed: the artifact has no section.page`, and `export/` does not exist.
  - `test_the_menu_offers_the_export_of_each_kind` in `tests/test_document_browser.py`: open the review page of a project holding `memo` (document) and `talk` (slides), as the top-bar tests in `tests/test_browser.py` do. On `memo`, `#download-docx-btn` is shown and `#download-pptx-btn` hidden; on `talk`, the reverse. In the page, `(await import("/static/page/export.js")).downloadName("attachment; filename=\"document.docx\"; filename*=UTF-8''%EB%B3%B4%EA%B3%A0%EC%84%9C.docx", "docx")` returns `보고서.docx`, and with only `filename="memo.docx"` returns `memo.docx`.
- [ ] **Step 2: Run them.** `.venv/bin/python -m pytest -n 0 tests/test_docx_export.py tests/test_document_browser.py -v`. Expected: FAIL with 404 and missing elements.
- [ ] **Step 3: Implement** to the interfaces. `export.js` wires `docx` the way it wires `pptx`, and `artifact-tabs.js` sets the button's `hidden`. The pptx route stays as it is.
- [ ] **Step 4: Run them, then** `tests/test_pptx_export.py`. Expected: PASS.
- [ ] **Step 5: Commit.**

```bash
git add html_mcp_web/docx_export.py html_mcp_web/server.py html_mcp_web/static/index.html html_mcp_web/static/page/export.js html_mcp_web/static/page/artifact-tabs.js tests/test_docx_export.py tests/test_document_browser.py
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "Export DOCX hands a document over as an editable Word file"
```

### Task 12: Documentation

**Files:**
- Modify: `templates/KITS.md`, `templates/README.md`, `templates/SKINS.md`, `README.md`, `INSTALL.md`

- [ ] **Step 1: KITS.md.** Add "Article 12. Documents" at the end, in the file's clause format; no renumbering.
  - 12.1: one column on A4 with 25.4 mm margins; paragraphs cut at a page's foot, lists between items, heads kept with two lines; tables and figures move whole; nothing floats, and no page ends on its foot by stretching.
  - 12.2: the content file, as in the template README of Task 4. `data-author`, `data-meta` and `section` are not used, and `section`, `aside.script`, `cite`, `ol.references` and a bare `hr` stop the build.
  - 12.3: the builder adds no text.
  - 12.4: what Export DOCX makes of each part:
    - headings become Heading 1 to 6;
    - lists get Word numbering, with `hangul` as 가, 나, 다 and `hangul-consonant` as ㄱ, ㄴ, ㄷ;
    - tables keep their merges, borders and widths;
    - images are embedded;
    - math and inline SVG become pictures at three times the page's resolution;
    - the header and footer carry a page-number field;
    - faces map to Word faces as in Task 9's `FACES`, with the East Asian face set on every run.

  Amend 1.4 (Article 12 for documents), 2.1 and 2.3 (a document needs neither, see 12.2), Article 8 (a new 8.3 pointing to 12.4), 11.1 and 11.2 (a document is checked like a report's column, without the column-foot warning, with heads up to `h6`).
- [ ] **Step 2: The other files.**
  - `templates/README.md`: one sentence on what a document makes, pointing to the template README and KITS Article 12.
  - `templates/SKINS.md`: a "Document skins" section mirroring "Report skins", with `html_mcp_web/document/skeleton.css`.
  - `README.md`:
    - the opening line names documents and Word;
    - add a Document example link beside the other two;
    - Init lists document (A4, one column) and its defaults;
    - the export section becomes "Export to PowerPoint, Word, PDF and PNG", with Export DOCX;
    - the configuration table's `layout` row lists `document`;
    - the `guideline` row names `neutral-document`, which extends `neutral-report`.
  - `INSTALL.md`: the template and guideline lists, and python-docx in what the `[mcp]` extra brings.
- [ ] **Step 3: Check.** `grep -n "slides or report\|slides (16:9) or a report" README.md INSTALL.md templates/*.md html_mcp_web/agent/init.md` shows no place left naming two kinds where three exist. Read each changed section once as an agent would.
- [ ] **Step 4: Commit.**

```bash
git add templates/KITS.md templates/README.md templates/SKINS.md README.md INSTALL.md
git -c user.name=orot -c user.email=87887802+OR0T@users.noreply.github.com commit -m "The kits and the README describe documents and Export DOCX"
```

### Task 13: Whole-suite check, the owner's look, and the PR

- [ ] **Step 1:** `.venv/bin/python -m pytest -q`. Expected: no failure beyond `/tmp/html-mcp-baseline.txt`.
- [ ] **Step 2:** `git status --short` shows only the five `*.pre-gemini-model-20261029` files; `git log --format='%an <%ae>%n%b' origin/main..main | grep -ci "co-authored\|claude"` prints 0.
- [ ] **Step 3:** Export the example document and a Korean variant (`data-lang="ko"`, nested `ol`) with Export DOCX into `/tmp/`. Hand both to the owner to open in Word, as the spec asks before each PR. Wait for the owner's word.
- [ ] **Step 4, only after the owner's go-ahead and the issue's answer:** `git push fork main`, then `gh pr create -R MiiKiyoshi/html-mcp-web --head OR0T:main --title "Documents: one column on A4, exported to Word" --body-file <draft>`. The body links the issue, lists what PR 1 holds and what PRs 2 and 3 will add, and carries no Claude footer.

## Later plans

- PR 2, Export HWPX, as a plan written after PR 1 merges:
  - `hwpx_export.py`, which writes the same `DocumentModel` through python-hwpx `HwpxDocument.new()`;
  - python-hwpx in `[mcp]` and `[dev]`;
  - the routes `export/hwpx` and `download/hwpx` and an Export HWPX button;
  - headings and lists through Hangul's 개요 styles, with `hangul` numbering as Hangul's 가나다 format;
  - the header and footer with a page-number control;
  - tables with merges, and images;
  - Batang and Malgun Gothic or Hangul's own faces as the East Asian face.

  Before planning, read python-hwpx 7.x for its document, style, numbering and validation API. The owner opens samples in Hangul before the PR.
- PR 3, import and patch-on-export, needs these decisions before its tasks:
  - the maintainer's answer on the KITS 1.3 exception and the upload route;
  - the `data-src` path syntax and the `data-run` mapping;
  - the config key that names `received.docx` or `received.hwpx`;
  - the look of locked boxes.

  It will add:
  - `html-mcp-web import <file>`, with `--accept-loss` for a lossy `.hwp`;
  - a parser per format into blocks carrying `data-src`, `data-run`, `data-locked` and `data-field`;
  - a page size taken from the received first section;
  - a zip-level patcher with lxml that rewrites only changed parts and leaves every other entry byte-identical;
  - change reports;
  - a layout check that judges only changed blocks;
  - row splitting for tables longer than a page, which received forms need;
  - tests on received files built with lxml in the shapes Word and Hangul write.

## Calls made in this plan

1. Names: kind `document`; template, guideline and example folder `neutral-document`; built file `document.html`. The issue asks the maintainer.
2. `neutral-document` extends `neutral-report` and restates only 1.2, 4.7, 5.1, 5.8 and Article 6. This keeps PRODUCTION.md's bracketed report clause numbers valid for documents. `guideline_files_for` now picks a chain by its last neutral member, so the chain [neutral-report, neutral-document] serves documents and a report falls back to neutral-report alone.
3. The pour is switched to one column by `#report-flow[data-columns="1"]` inside the existing `PAGINATE_SCRIPT`, with each switch named in Task 5. The report path is guarded by a byte-for-byte rebuild of the example report and the existing report tests.
4. Document markup the spec leaves open:
   - blocks sit directly in `body`;
   - `header` and `footer` are direct children of `body`, with `span.page-number` for the page's number;
   - a page break is `hr.page-break`;
   - `section`, `aside.script`, `cite`, `ol.references` and a bare `hr` stop the build;
   - `data-author` and `data-meta` are ignored.
5. The look is in the engine's `document/skeleton.css` (Task 4 values: 11 pt, justified, no hyphenation, grid tables, `hangul` second-level numbering in Korean). The skin holds only faces. The Libertinus fonts are copied into the template (about 444 KB) so the template still works when copied to the user folder.
6. Tables move whole between pages in PR 1. One taller than a page overflows, the layout check reports it, and the docx keeps every row. Splitting tables between rows waits for PR 3, where long received forms need it.
7. The page reader is copied and adapted from `pptx_export.py` into `document/model.py`, not refactored out of it, so slides export does not change. PR 2 reuses it.
8. Parts of a cut block are joined through a `data-block` index the builder stamps on each top-level block. A word cut by the pour gets its hyphen in `span.pour-hyphen`, which the reader skips.
9. Word styles come from python-docx's default template (Heading 1 to 6, Caption, List Paragraph). Every run carries its full formatting so the template's theme look never shows. The faces are fixed in `FACES` and not set by the skin in PR 1. A Korean document gets `ko-KR` as its East Asian language.
10. Line spacing is written as "at least" the page's line height. The space before a block is the gap measured on the page, and the space after is 0, since CSS margins collapse and Word's do not.
11. Page geometry is measured in mm, rounded to 0.1, and written in whole twips: A4 is 11906 × 16838, 25.4 mm is 1440, 12.7 mm is 720.
12. Inline math becomes an inline picture inside its paragraph, keeping the paragraph's text editable. It is not one picture of the whole paragraph as in pptx.
13. A list inside a table cell becomes paragraphs with their markers as text.
14. In a document, `figure()` counts drawings, the figures that hold no table, in document order.
15. The docx download sends `filename*=UTF-8''…` beside an ASCII fallback, and the ⋯ menu's download reads `filename*` first, so Hangul aliases survive. The pptx route's header stays as it is.
16. python-docx goes in both `[mcp]` and `[dev]` as python-pptx does, and is imported inside the export only.
17. Commits go on local `main` (AGENTS.md). The PR opens from the fork's `main` after the owner's go-ahead, so PR 2 starts after PR 1 merges. The issue draft lives beside this plan in labdeck and is posted by the owner.
