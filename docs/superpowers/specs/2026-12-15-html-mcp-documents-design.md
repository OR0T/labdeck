# Documents in html-mcp-web: write in HTML, hand over docx and hwpx

## Why

html-mcp-web lets an agent write slides or a report in HTML while the owner reviews the
rendered page and comments on it, and it hands slides over as an editable PowerPoint deck. The
owner also writes Word and Hangul documents: new ones from scratch, and forms received from
others (project applications, report forms) that must come back in their own format with their
own layout intact. Both happen often, so both belong in the same review loop.

HTML is the cheapest thing for an agent to write and read. The XML inside a docx or hwpx file
says the same sentence in five to ten times the tokens, and an agent editing it directly breaks
files easily. So the agent should always work in HTML, and the tool should translate.

The feature goes to the upstream project (MiiKiyoshi/html-mcp-web) as pull requests from the
OR0T fork, the way the shared review pages did.

## Goals

- A third kind of artifact, a document: one column, A4 pages, written in HTML like a report,
  reviewed on the same page with the same comments, layout check and Call agent.
- Export a document as an editable `.docx` and an editable `.hwpx`, from the ⋯ menu and over
  HTTP, the way Export PPTX works for slides.
- Import a received `.docx`, `.hwpx` or `.hwp` into a document artifact. The agent edits it as
  HTML; export writes the received file back with only the changed paragraphs and cells
  replaced. Every part of the file the edits did not reach keeps its exact bytes; the part that
  holds the edits differs from the received one only where the edits are (compared as
  canonical XML).
- Hangul text, Korean fonts and Korean list numbering come out right in both formats.

## Non-goals

- No pixel-exact preview of how Word or Hangul will lay the file out. The review page shows the
  HTML rendering; line breaks and page breaks can differ in the office program.
- No editing of drawing objects, text boxes, charts, OLE objects or equations of a received
  file in the first version. They stay in the file untouched and show as locked boxes.
- No tracked changes, comments inside the office file, or mail merge.
- No `.hwp` output. A received `.hwp` comes back as `.hwpx`.
- An imported document exports only to its received format in the first version. Turning a
  received docx into hwpx (or back) would be a rebuild through approach 1 and lose what HTML
  cannot express; new documents export to both.
- Spreadsheets and data graphs are out of scope; they belong to the separate data tool.

## Anti-goals

- Export of an imported file must never drop or alter content the HTML did not change. If a
  change cannot be written back safely, export fails with a message naming the paragraph,
  rather than writing a damaged file.
- Never write an hwpx that Hangul refuses to open.
- Nothing in the feature may make slides or reports behave differently.

## Constraints

- Upstream works on `main` only (`AGENTS.md`); the PRs come from branches of the OR0T fork.
- The repository must stay neutral: no raster fixtures outside `docs/`
  (`tests/test_repository_is_neutral.py`). Test documents are generated in the tests.
- New dependencies go in the `[mcp]` extra beside python-pptx: `python-docx` (MIT) and
  `python-hwpx` (Apache-2.0, lxml only). Both are pure Python. `python-hwpx` 7.x opens `.hwp`
  5.0 files too and saves only the changed parts with `mode="patch"`.
- Chrome is already required for export; no LibreOffice or Hangul Office on the server.

## Approaches

1. **HTML for everything, export rebuilds the file** (chosen for new documents). The agent
   writes HTML; export walks the rendered page and builds a fresh docx or hwpx. Cheap for the
   agent and reuses the review loop, but a rebuilt file only carries what HTML could express.
2. **HTML view anchored to the received file, export patches it** (chosen for received files).
   Import turns each paragraph and table cell into HTML that remembers where it came from;
   export replaces only the changed ones inside the original XML. Keeps every format detail
   the HTML never saw.
3. **The agent edits the office XML directly.** Rejected: five to ten times the tokens, easy to
   break the file, and no review page.

The owner chose 1 for new documents and 2 for received ones on 2026-12-15, after asking whether
a received file could be moved into HTML "perfectly" and back. A rebuilt file cannot, because
numbering definitions, tab stops, per-cell borders, sections and Hangul's character and
paragraph shape tables have no HTML counterpart; a patched one can, because it never rebuilds.

## Design

### The document kind

- `LayoutMode` becomes `slides | report | document` (`config.py`), with the places that list
  the kinds updated: the CLI's `--layout` choices and starter page size, `PRINT_PAGE_SIZES`,
  `PRINT_PAGE_INCHES`, the `html[data-html-mcp-layout]` CSS variables, and the kind gates in
  `server.py` and `static/page/artifact-tabs.js`.
- A document is one column on A4 with Word's default margins (25.4 mm). Its build reuses the
  report pour (`report/build.py`) with one column instead of two, so paragraphs split across
  pages and lists split between items exactly as they do in reports.
- A new template `neutral-document` (build shim, `skin.css`, README) and guideline
  `guidelines/neutral-document/GUIDELINE.md`, and an example project under `examples/`.
- A document has a build of its own (`document/build.py`) that shares the report's pour for
  splitting paragraphs and lists across pages but adds no text of its own: no section
  numbers, no "Table N:" or "Figure N:" labels, no title block, no references heading, and no
  floating of figures. Blocks stay in the order the content gives them, as in a word
  processor. Headings, lists and captions are numbered only where the content numbers them.
  Received forms carry their own numbering, and generated text would both double it and
  disturb the comparison on export.
- Content is a body of blocks in order: headings `h1` to `h6`, paragraphs, lists, tables,
  figures, page breaks, and a header and footer line with page numbers. `body[data-meta]` and
  `section[data-title]` are not required.
- New documents follow KITS 1.3: content names roles, and the skin gives the look. Imported
  documents are the exception: their runs carry the received formatting as data
  (`data-run`, see Importing), because that look belongs to the received file, not to a
  skin. The upstream issue asks the maintainer to agree to this exception.
- `guide` lists the document template's README and guideline, so the plugin's gate makes the
  agent read them like the others.

### One page model, two writers

Export runs the page in headless Chrome, as Export PPTX does, and reads it into a plain
document model: blocks in order (heading with level, paragraph, list item with level and
number style, table with cells and spans, image, page break), each paragraph with its runs
(text, bold, italic, underline, colour, size, font, link, superscript, subscript), alignment,
indents and spacing. The run and table readers are lifted from `pptx_export.py`'s `runsOf`,
`paraOf` and table walk; the absolute positions slides need are not.

Two writers turn the model into files:

- `docx_export.py` with python-docx (for new documents only): headings as Heading 1 to 6 styles, lists through numbering
  definitions, tables with merged cells and the page's borders, images embedded, the header
  and footer with a page-number field, fonts named per run with the East Asian font set for
  Hangul.
- `hwpx_export.py` with python-hwpx: the same blocks through `HwpxDocument.new()`, headings and
  lists through Hangul's 개요 styles, tables, images and header and footer. python-hwpx refuses
  XML combinations Hangul would reject, which is the anti-goal's guard.

KaTeX math, inline SVG and anything else the model cannot express are written as images at
three times the page resolution, as Export PPTX does for KaTeX.

### Importing a received file

`html-mcp-web import <file>` (and an Import button in the ⋯ menu) creates a document artifact
from a `.docx`, `.hwpx` or `.hwp`:

- The received file is copied into the artifact as `received.docx` or `received.hwpx` and
  named in the artifact's config. An `.hwp` is converted to hwpx by python-hwpx first. That
  conversion covers HWP 5.0's core and reports what it could not carry over
  (`conversion_report`); import shows that list and goes on only when the owner confirms it
  (`--accept-loss` on the command line, a confirmation in the page). The anti-goals then hold
  against `received.hwpx`.
- Every paragraph and every table cell becomes HTML carrying `data-src`, its address in the
  received XML (part name plus element path). Runs become spans carrying `data-run`, the
  address of the received run, and showing its bold, colour and size, so the agent sees them
  and can keep them.
- Tables keep their rows, columns and merges. Pictures are extracted and shown. Drawing
  objects, text boxes, charts, OLE objects and equations become locked boxes (`data-src` and
  `data-locked`) labelled with what they are; the layout check fails an edit inside one.
- The page size and margins come from the received file's first section.
- Fill-in controls become fields the agent and the owner can fill: Hangul's 누름틀 (click
  here fields), Word content controls and legacy form fields as an inline `span` with
  `data-field` and its value, and checkboxes as a checkbox with `data-field`. Their value is
  the only part that changes; the control itself is kept. Forms put their blanks exactly
  there, so form filling needs this (decided by the owner on 2026-12-15).
- Other inline controls (footnote and endnote references, bookmarks, other fields such as page
  numbers and dates, tabs, existing tracked changes) show as small locked marks and are kept
  as they are. Text around them can be edited; a mark must not be removed.

Comments anchor by quote as they do today; `data-src` survives the build (`Element.to_html`
keeps attributes) and the pour copies it to both halves of a split paragraph, which the patcher
merges back into one.

### Exporting an imported document

Export works on the received file itself, not through python-docx's document save, which
re-serialises every part it knows (styles, numbering, headers, relationships) and would break
the byte rule for parts nothing touched. The exporter opens the received zip, edits only the
XML parts that hold changed blocks with lxml, and copies every other entry as it is. For hwpx
the header part is edited too when an edit needs a character shape the file lacks.

It compares the built page with the received file, block by block, through `data-src`:

- A paragraph or cell whose text and runs are unchanged is left as it was.
- A changed one has its runs rewritten in place by the exporter's own run writer (python-hwpx's
  splice helpers only replace text and restyle colour and italic). A run whose `data-run` is
  unchanged keeps its received XML. A new or edited run takes the formatting of the received
  run it sits in or next to, plus the bold, italic, underline, colour and size the HTML gives
  it. In hwpx such a change points the run at a matching character shape in the header,
  adding one if the file has none.
- A new paragraph or table row without `data-src` is made by copying the XML of the nearest
  received sibling and replacing its text, so it takes that sibling's style.
- A deleted one is removed. A locked box must still be present and unchanged.
- A changed field writes only its value, in the form its control keeps it: the field's result
  text for 누름틀 and legacy form fields, the content of a content control, the checked state
  of a checkbox. A paragraph holding locked marks keeps each mark's XML where it stood among
  the rewritten runs; export fails if a mark is missing.
- The export returns what changed (python-hwpx's `MutationReport`, and the same list for docx),
  which the page shows and the agent can read.

### Review and the agent

- The review page, comments, suggestions, layout check and Call agent work unchanged.
- `layout` runs the report checks that make sense on one column (overflow, wasted last line,
  head at a page foot, justified gaps) and skips the two-column ones. On an imported document
  it judges only blocks the agent changed or added: received text is laid out by Word or
  Hangul, not by this page, and must not be reworded to please the check. The document
  guideline says so too.
- `figure` is allowed for documents as for reports.
- Export docx and Export hwpx sit in the ⋯ menu for documents, with HTTP routes beside the
  pptx ones (`POST {base}/export/docx|hwpx`, `GET {base}/download/docx|hwpx`). An imported
  document shows only its received format.
- Import starts from the command line (`html-mcp-web import`), which writes the artifact into
  the project's config the way `init` does. A page button needs an upload route and a runtime
  config write the server does not have today; PR 3 proposes it, and the upstream issue asks
  the maintainer whether to add it.

## Pull requests

Smaller PRs are easier for the maintainer to review, and each one is useful on its own:

1. The document kind: config, template, guideline, example, one-column pour, layout check, and
   Export docx.
2. Export hwpx.
3. Import and patch-on-export, for docx, hwpx and hwp, with fillable fields and checkboxes.

Before the first PR, an issue on the upstream repository describes the plan, so the maintainer
can say early if the kind's name, the dependencies or the PR order should change.

## Testing

- Unit tests build documents in the test (python-docx and python-hwpx can both write them),
  export or import them, and read the result back: text, runs, styles, numbering, merges.
- Round trip: import, change nothing, export, and compare every zip entry byte for byte. Then
  change one cell and check that every entry but the one holding it is byte-identical, and
  that this one equals the received part as canonical XML except for that cell.
- The received files for these tests must not come from python-docx or python-hwpx, whose own
  output already has their serialisation and would hide a re-serialising exporter. The tests
  build them with lxml in the shapes Word and Hangul write (XML declaration, namespace
  prefixes, attribute order), and the owner checks a few real files by hand before each PR.
- Browser tests (Chrome, `needs_browser`) for the one-column pour and for export from a built
  page, like `test_pptx_export.py`.
- Hangul cannot run on the server, so whether Hangul opens the files rests on python-hwpx's
  validation. The owner opens a sample of each in Word and Hangul before each PR.

## Calls made while writing

The owner did not decide these; the builder check raised them and they were settled here:
the byte rule for imports (above), a build of its own for documents, the KITS 1.3 exception for
imported runs, lossy `.hwp` import only after confirmation, the layout check judging only
changed blocks on imports, no cross-format export for imports, and import starting from the
command line.

## Left to the builder

- The exact `data-src` path syntax, and how runs map to spans.
- How the one-column pour is parameterised in `report/build.py`.
- Which Word styles the docx writer creates when the document has none, within the look of the
  neutral skin.
- The look of locked boxes on the page.
