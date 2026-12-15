Documents: write in HTML, hand over docx and hwpx

I would like to add a third kind of artifact, `document`, and send it in three pull requests. Before I open the first one, I would like to know whether the plan below fits the project.

## What it adds

A document is one column on A4 with Word's default margins (25.4 mm). It is written as HTML, reviewed on the same page as slides and reports, with the same comments, layout check and Call agent, and exported to an editable `.docx` and `.hwpx`. A received `.docx`, `.hwpx` or `.hwp` can be imported into HTML, edited there, and exported again; that export writes back only the paragraphs and cells that changed and leaves the rest of the received file byte for byte.

## Why

Word and Hangul documents come back often, both new ones and forms someone else made. HTML is the cheapest format for an agent to read and write, and the review page already shows it as pages.

## Three pull requests, in order

1. The `document` kind: config, template, guideline, an example, the report's pour switched to one column, the layout check on one column, and Export DOCX in the menu.
2. Export HWPX.
3. Import of a received file, and export that patches the received file, including its fillable fields (Hangul's 누름틀, Word's content controls and check boxes).

## Dependencies

python-docx (MIT) in PR 1 and python-hwpx (Apache-2.0, needs only lxml) in PR 2. Both are pure Python and would go in the `[mcp]` extra beside python-pptx, imported only inside the export.

## What stays the same

Slides and reports build and behave exactly as before. Chrome stays the only renderer: no LibreOffice or Hangul Office. Nothing writes `.hwp`; a received `.hwp` is converted only after the user accepts that the conversion loses some of it.

## Questions

1. Are the names `document` for the kind and `neutral-document` for the template and guideline all right?
2. May python-docx and python-hwpx go in the `[mcp]` extra, as python-pptx does?
3. Is the order of the three pull requests all right?
4. An imported paragraph has to keep the received run formatting so the export can write it back. I would carry it as data on the run (`data-run`), which is an exception to KITS 1.3 for imported content only. Is that acceptable?
5. Should PR 3 add an upload route and a runtime config write so an import can start from the page, or should import stay on the command line?
6. May `neutral-document` extend `neutral-report` and restate only the clauses that differ, so the report's clause numbers stay valid for documents?
