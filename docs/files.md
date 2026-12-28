# Files

Anyone signed in can browse, manage, preview, edit, search, download and upload files anywhere the server's user can read or write, the same reach as the terminal. File names and contents are never logged.

## Browsing

- A list view (columns for name, size, modified date, kind and permissions, all sortable and resizable, folders first) and a grid view with image thumbnails.
- The toolbar has back, forward and up, a path you can click or edit (`Cmd/Ctrl+L`), a filename search under the current folder, a hidden-file switch, new folder and upload.
- The sidebar holds Home, Trash, your bookmarks and recent folders. On a phone it opens as a sheet.
- The open folder updates when its contents change.
- A listing stops at 50,000 entries. A search returns up to 300 names and stops after 10 seconds or 100,000 entries.

## Selecting and changing files

- Select with a click, `Shift`, `Cmd/Ctrl` or a drag box. Arrow keys move, typing finds a name, `Enter` opens and `Space` opens Quick Look.
- `F2` renames, `Cmd/Ctrl+A` selects all, `Cmd/Ctrl+C`, `X` and `V` copy, cut and paste, `Cmd/Ctrl+Backspace` (or `Delete`) moves to the Trash, `Cmd/Ctrl+Z` undoes the last rename, move or trash, and `Cmd/Ctrl+I` shows Get Info with owner, group, sizes and `chmod` checkboxes.
- Drag items onto a folder, the path bar or a sidebar place to move them. You can also open a new tmux session in the current folder.
- Several files or a folder download as one ZIP, made while it downloads, with up to 50,000 entries.

## Uploads

Drag files or folders onto the screen, up to 2 GiB per file. A transfers panel shows progress and speed, with cancel and retry. When a name is taken you choose to replace, keep both or skip, for that file or for all that remain.

## Previews and editing

Quick Look and the file view show these, and the arrow keys step through a folder.

| Files | What you see | Limits |
|---|---|---|
| Images (`png`, `jpg`, `gif`, `webp`, `svg`), audio, video | The picture or a player | Audio and video play only if your browser can decode them |
| PDF | The reader of the [Papers](papers.md) screen, without handwriting | |
| Markdown, CSV and TSV, HTML | Rendered. HTML runs no scripts and loads nothing from the network | Rendered up to 2 MiB, larger files show as text. A table shows up to 5,000 rows |
| Source code and plain text | Highlighted text | |
| Logs, netlists and libraries, number tables, JSON, JSON Lines | Viewers of their own, described below | |
| GDSII (`.gds`, `.gds2`, `.gdsii`, also gzipped) | Layout viewer | OASIS (`.oas`) is not drawn |
| `docx`, `pptx`, `xlsx` (and their macro and template forms), `hwpx` | Read-only view | |
| `doc`, `ppt`, `xls`, `xlsb`, `hwp` and their templates | Download only | |
| Archives (`zip`, `jar`, `whl`, `tar`, `tar.gz`, `tgz`) | The list of what is inside, as folders, with sizes and dates. Nothing is unpacked | 20,000 entries. A `tar.gz` is read up to 1 GiB unpacked, and any archive for 10 seconds. `xz`, `zst`, `bz2`, `7z` and `rar` are download only |
| NumPy (`npy`, `npz`) | The type, shape and order of an array and its first values as a table; of an array of more than two dimensions, its first 2-D slice. Nothing is unpickled | 100 rows by 50 columns, 1,000 arrays of a `npz`. Values of object and structured arrays are not shown |
| Jupyter notebooks (`ipynb`, format 4 and 3) | Cells in order: Markdown, code, and outputs as text, errors and PNG or JPEG pictures. Nothing runs; HTML and SVG output shows as its plain text, or in a frame that runs no scripts | Up to 8 MiB; a larger or broken notebook shows in the JSON or text viewer. An output is cut after 100,000 characters, and at most 30 frames are drawn |
| LVS and DRC results, told by their content: Calibre LVS report, DRC summary report and ASCII results database, KLayout `.lyrdb`, Netgen LVS output | Passed, failed or unknown, then what failed, the most first. Each item opens its line in the text | See below |

Text files up to 2 MiB can be edited in place, in UTF-8 or CP949. labdeck does not save over a file that changed on disk without asking. Symbolic links and `.gz` files cannot be edited. UTF-16 files are not shown.

### Large text files

labdeck picks the viewer from what the file holds and then from its name. Only the lines on screen are loaded, so a log of several gigabytes opens at once.

- **Logs** open at the end and can follow new lines. You can see error and warning counts, jump between them, filter to them, find text, go to a line, wrap lines and show or drop ANSI colours. Find takes literal text, not regular expressions, and ignores case for English letters only.
- **Netlists and libraries** are coloured and have a list of the names they define, up to 20,000.
- **Number tables** show as a table or a line plot (up to 64 columns, up to 8 plotted at once).
- **JSON** up to 8 MiB shows as a folding tree, larger files as lines. A **JSON Lines** record opens as a tree up to 512 KiB.
- A very long line is cut at 4 KiB, with the number of bytes left out.
- A `.gz` file is unpacked first, up to 1 GiB of its contents, and cannot be followed.

### LVS and DRC results

- "Passed" is shown only when the whole file was read, nothing in it says otherwise, and it shows a pass: the Calibre LVS banner says CORRECT, the DRC summary's total is 0 with every rule run, or Netgen's final result is a unique match. The Calibre results database and `.lyrdb` hold no verdict: with no violation in them they show as unknown. A file that was cut off, is still being written or cannot be read with certainty shows as unknown.
- A Calibre DRC results database has no line that says the run is whole, so it never shows as passed. Look at the summary report.
- A file is read for up to 20 seconds, and lines are looked at up to 4 KiB. Up to 1,000 items are listed. The original text is one button away.

### Layouts (GDSII)

- Pan, zoom (wheel, trackpad or pinch), zoom to a box, rulers that snap to corners and edges, layers on and off, top cells and all cells, and how many levels of cells to draw.
- A KLayout `.lyp` file named like the layout, or the only one in its folder, gives layer names, colours and order.
- Limits: a file of 1 GiB, 768 MiB after unpacking, 1.5 GiB of memory once read, 15 million shapes, 60 million points, 100,000 cells, 100 levels and 1,024 layers. A very dense view is drawn only in part and says so.

### Office documents

- Files up to 200 MiB. One that takes too long or too much memory to read is shown in part or refused, and the screen says which. Password-protected and broken files say so.
- Fonts are substituted, so line breaks can differ from the original.
- Some things are only marked or left out: SmartArt and embedded objects, charts in Word and Hangul documents, charts and pictures in spreadsheets, conditional formatting and table styles. Floating positions in Word documents are not kept, unusual shapes on slides are drawn as boxes, and slide charts are drawn simply.
- EMF and WMF pictures are drawn, or marked when they cannot be. Compressed `.emz` and `.wmz` pictures and WDP pictures are not drawn.
- External pictures are never fetched.

## Safety

- Every change needs a signed-in device and a request from labdeck's own page.
- labdeck refuses to write to or delete its own state folder, and to delete, move or rename `/`, your home folder or a mount point. A symbolic link is changed itself and not followed.
- Deleting moves to the FreeDesktop Trash (`~/.local/share/Trash`, or the mount's `.Trash`). Where a mount has no usable trash, labdeck asks before deleting for good.
- A file is replaced in one step, and never without asking.

## Attachments and messages

- Files attached to Claude Code or Codex are stored under `~/.local/share/labdeck/attachments` and their path is inserted into the message. Each attachment can be up to 100 MiB and is deleted after 30 days.
- Typing `/` in a Claude Code message suggests commands and skills from the pane's project, `~/.claude`, and installed plugins.
- In Codex, type `/` at the start of a message or use the slash button for common commands. Use the terminal to finish any interactive choices.
- When a session starts waiting for an answer, labdeck shows a notice and puts the count of waiting sessions in the page title. No notifications are sent while the app is closed.
