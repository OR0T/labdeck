# datadeck: worksheets and graphs, edited by hand and by the agent

datadeck is a working name; the owner may rename it.

## Why

The owner draws data graphs for papers, reports and slides from measurements, simulation
results and parameter sweeps. Origin does this well but is a Windows desktop program: it does
not run on the Linux server where the data lives, not on the iPad the owner works from, and an
agent cannot drive it. Spreadsheets arrive as xlsx files and have to be read, computed and sent
back.

The owner wants one tool, like Origin, where worksheets and graphs live together: data goes in
columns, graphs are drawn from columns and follow them when the data changes, and the same
project can be edited by hand on the page and by Claude through MCP. It should be faster and
steadier than the commercial tools, which is why it is written in Rust, and its 3D graphs
should look good and be easy to read.

Until now every figure, data charts included, was drawn as a Figma frame (`figma-figures`
skill). Data graphs move to datadeck; diagrams stay in Figma (decided by the owner on
2026-12-15).

## Goals

- Worksheets of named columns, with units, comments and a role per column (X, Y, Z, X error,
  Y error, label), holding from a few values to hundreds of millions of rows.
- Spreadsheets as Excel has them: cells, formulas, formats, several sheets, read from and
  written to xlsx with the formulas still working.
- Graphs drawn from columns, redrawn when the data changes:
  - 2D: line, scatter, line and symbol, error bars, two Y axes, log axes, several series,
    panels in a grid.
  - 3D: surface, surface with contour projection, wireframe, contour, heatmap, 3D scatter,
    3D bars.
  - Statistics: bar, histogram, box plot, violin.
- Analysis whose results land in new columns and recompute when their input changes: curve
  fitting (linear, polynomial, exponential, Gaussian, Lorentzian, user formula) with a result
  table and residuals; column formulas, summary statistics, interpolation, derivative and
  integral, sort and filter; FFT, smoothing, filters and peak finding.
- Everything editable by hand on the page (axes, ranges, colours, fonts, symbols, 3D view,
  cell values, fits) and by the agent, and each sees the other's change at once.
- Comments on cells, columns and parts of a graph, with Call agent, as html-mcp has.
- Export of graphs to SVG, PDF and PNG for papers and slides, the page and the export drawn by
  the same code so they look the same. Export of sheets to xlsx and CSV.
- Smooth on an iPad: pan, zoom and 3D rotation follow the finger at the display's frame rate
  with millions of points.

## Non-goals

- Not a general replacement for Excel: no pivot tables, macros, VBA, charts inside xlsx, or
  conditional formatting in the first release.
- No Origin project (`.opju`) import.
- No collaborative editing by several people at once in the first release. One owner, plus
  the agent.
- No desktop or mobile app. The page runs in the browser, opened directly or through labdeck.

## Anti-goals

- Never lose work: a crash, a dropped connection or a bad agent edit must not lose more than
  the last unsaved second, and every saved state can be gone back to.
- Never draw a graph that misrepresents the data: decimation for speed must keep every peak and
  trough that a full drawing would show, and the page must say when a view is decimated in a
  way that could matter (for example a scatter with more points than pixels).
- Never send the agent raw data by the megabyte. The agent works from summaries and asks for
  slices.

## Constraints

- Rust for everything except the page's shell, which is TypeScript and React as in labdeck.
- Runs on the Linux server as the account's own process; the page works in Safari 26 on
  iPadOS 26, Safari and Chrome on the Mac, and Chrome on Linux.
- WebGPU where the browser has it (Safari 26 and current Chrome do), WebGL2 otherwise, through
  wgpu on both.
- The agent connects over MCP with rmcp, the official Rust SDK.
- labdeck relays the page the way it relays html-mcp and tex-mcp pages, and lists it among
  the review tools.

## Approaches

1. **A tool of its own, Rust server and web page** (chosen on 2026-12-15). A repository of its
   own, a server per account, a page in the browser, MCP for the agent. Works without labdeck
   and can be given to other labs; needs its own page token and page shell.
2. **An application inside labdeck.** Fastest to a first screen, since labdeck has sign-in,
   windows and files, but it cannot be used without labdeck and ties its releases to labdeck's.
3. **A native app.** Fastest of all, but does not reach the iPad or the server. Ruled out.

Within approach 1, graphs are drawn by datadeck's own renderer rather than a JavaScript
charting library, so that millions of points stay smooth, 3D looks the way the owner wants,
and export is drawn by the same code as the page.

## Design

### Parts

A Cargo workspace:

| Crate | Holds | Runs on |
|---|---|---|
| `datadeck-data` | columns, worksheets, matrices, the project model, operations, undo | server and browser (wasm) |
| `datadeck-sheet` | Excel-style sheets on IronCalc: cells, formulas, xlsx in and out | server and browser |
| `datadeck-analysis` | fitting, statistics, interpolation, calculus, FFT, filters, peaks | server and browser |
| `datadeck-plot` | graph specs, scales, ticks, layout, legends, the scene a graph draws to, decimation | server and browser |
| `datadeck-render` | draws scenes with wgpu; headless for PNG | browser, and server for export |
| `datadeck-export` | SVG and PDF from scenes, xlsx and CSV from sheets | server |
| `datadeck-server` | the HTTP and WebSocket server, files, sign-in, MCP | server |
| `web/` | the page: React shell, panels, menus, the wasm module | browser |

The same data, analysis and plot code runs on both sides. While the owner drags an axis or
rotates a view, the browser computes and draws without asking the server; the server stays
the keeper of the project and of every change.

### Two kinds of sheet

Origin's worksheets and Excel's spreadsheets answer different needs, and one engine does not
serve both well:

- A **worksheet** is columns of one type each (number, integer, text, date), stored column by
  column in Apache Arrow's layout. It holds hundreds of millions of rows, and graphs and
  analysis read it directly. Column formulas (`col(B) = col(A)^2`) and analysis results are
  columns with a recipe, recomputed when their inputs change.
- A **spreadsheet** is an IronCalc model: cells, Excel formulas, number formats, merged cells.
  It reads and writes xlsx. A range of it can be used as columns by graphs and analysis,
  which see it as a worksheet view.
- A **matrix** is a grid of Z values over X and Y ranges, for surfaces, contours and heatmaps,
  made from a worksheet (X, Y, Z columns, gridded by interpolation) or imported directly.

An imported xlsx becomes spreadsheets. A CSV or a large data file becomes a worksheet. The
owner can turn one into the other.

### Received xlsx files go back with everything in them

A received xlsx can hold what datadeck does not model: Excel charts, conditional formatting,
pivot tables, macros, notes, data validation, pictures. They must survive (decided by the owner
on 2026-12-15). So datadeck keeps the received package, as the document tool does for docx:
IronCalc reads the cells and formulas and computes them, and saving writes back into the
received zip only the sheet parts whose cells, formulas or formats changed, plus the shared
strings and styles those changes need. Every other entry is copied as it is. A changed
formula's cached value is updated, and `calcChain.xml` is dropped so Excel recalculates on
open. A new spreadsheet made in datadeck is saved by IronCalc directly.

### Importing data files

| Format | Read by |
|---|---|
| CSV, TSV, whitespace-aligned text tables | datadeck's own reader, with header and unit detection |
| SPICE raw files (ngspice, HSPICE, LTspice; ASCII and binary) | datadeck's own reader; each vector a column, each sweep or Monte Carlo run a sheet |
| Spectre PSF (ASCII and binary) | datadeck's own reader, following the published PSF layout |
| EDA reports (Innovus, PrimeTime, Genus: timing, power, area summaries) | a table reader for the common report layouts, with the report's own column names |
| NumPy `.npy` and `.npz`, Parquet, HDF5 | Rust readers (Arrow's Parquet reader; a pure-Rust HDF5 reader, or the HDF5 library on the server) |

Imports run on the server, so a reader need not build for wasm.

An import is a live link by default (decided by the owner on 2026-12-15). The server watches
the source file; when a rerun rewrites it, the server reads it again and matches columns by
name, so graphs, formulas and fits that use them follow. A column that disappeared is kept
empty and marked on the page, not deleted. The link can be cut, which keeps the data as a
copy.

### The project on disk

A project is a folder, so the agent's own file tools and git can see it:

```
paper-figures.datadeck/
  project.json          books, sheets, graphs, layout of the page
  data/                 worksheet columns, in content-addressed Arrow IPC chunks
  sheets/<id>.xlsx      spreadsheets, as IronCalc saves them
  graphs/<id>.json      graph specs
  history/              saved states, as lists of chunk addresses
  ops.log               changes since the last saved state
  .gitignore            data/, history/ and ops.log
```

The server is the only writer of the folder while it runs. The agent changes a project through
MCP, which records the change as an operation the owner can undo. The one exception is a graph
spec: the server watches `graphs/`, and a valid spec written there by hand or by git becomes an
operation like any other; an invalid one is refused and named on the page. Git is meant for
`project.json`, `graphs/` and `sheets/`; the large data stays out of it.

Every change is an operation appended to `ops.log` and applied to the model; a save every few
seconds of quiet writes the changed files atomically and records the state in `history/`.
Columns are stored in chunks named by their content, so a saved state costs only the chunks
that changed and a column nobody touched is stored once however many states point to it.
After a crash the server replays `ops.log` over the last saved state. Undo and redo walk the
operations, the agent's included, so the owner can undo what the agent did.

History keeps every saved state for a day, one an hour for a week, and one a day after that;
chunks no kept state points to are deleted. A state can be named to keep it for good.

### Graph specs

A graph is a JSON spec: layers, each with plots that name their columns by book, sheet and
column, axes with scale, range, ticks and labels, legend, colours, symbols, fonts and the 3D
view. Defaults come from a theme, so a small spec draws a finished graph. The agent reads and
changes specs through MCP operations (set a property, add a plot), which are checked against
the schema before they apply; a hand edit on the page produces the same operations.

### Drawing

- `datadeck-plot` turns a spec and its data into a scene: lines, markers, triangles, text and
  images in graph coordinates, with layout done (axis labels, ticks, legend).
- `datadeck-render` draws the scene with wgpu: lines as instanced segments, markers instanced,
  surfaces as lit triangle meshes with perceptual colour maps (viridis and its family by
  default), contours from marching squares, text from glyphs of the graph's fonts.
- Labels are rich text: subscripts, superscripts, Greek letters, units and inline TeX math
  (`$V_{DS}$`, `μm²`, `$10^{-3}$`). `datadeck-plot` lays them out with a TeX math subset of its
  own, so the page and the export set them identically.
- A theme names the fonts. The paper theme uses a Times-like serif and its math italic so
  figures match the paper's text; the slide theme uses a sans serif; Hangul falls back to Noto
  Sans KR or Noto Serif KR. Fonts are bundled with datadeck (open licences only).
- Large data: each worksheet column keeps a min-max pyramid built once, so a line of any length
  is drawn from at most a few points per pixel column without losing peaks. The browser holds
  the pyramid levels it needs for the current view and asks the server for finer ones as the
  owner zooms. Scatter beyond the pixel count becomes a density image, with a note on the page.
- 3D: orbit, pan and zoom by mouse, trackpad or two fingers; the view can be typed in or saved.
  Lighting, mesh smoothing and a ground grid are on by default so surfaces read clearly.

### Export

- SVG and PDF are written from the same scene as the page: text, axes, lines and markers as
  vectors. Text stays text, with the fonts embedded as subsets, so it can be selected and
  searched in the PDF. A layer with more marks than the page has pixels is written as an image at the
  export resolution, while axes and text stay vector, so files stay small.
- 3D graphs export as vector triangles, sorted back to front, up to a mesh size where the file
  would grow too large; beyond that, the mesh is an image and axes and labels stay vector.
- PNG renders headless on the server through wgpu at any resolution. The server has NVIDIA
  GPUs that jobs also use; datadeck uses one when Vulkan offers it and falls back to rendering
  on the CPU, which the golden-image tests also use so they do not depend on a GPU.
- Each exported figure carries a link back to its graph, the project's path and the graph's id
  (`data-datadeck="<project>#<graph>"` in html-mcp, `% datadeck: <project>#<graph>` in
  tex-mcp), which stays valid when the server's port or token changes. Export is explicit: the
  agent's `export` or a menu on the page. datadeck remembers where each graph was exported,
  and the page marks an export older than its graph so it can be exported again.
- `~/.claude/hooks/figma_figure_guard.py`, the `figma-figures` skill and the figure rule in
  `~/.claude/CLAUDE.md` accept a datadeck link for data graphs as they accept a Figma link for
  diagrams. The owner approves those changes when release 1 is ready.

### The page

Laid out like Origin: a project explorer of books, sheets and graphs; sheets as virtualised
grids that scroll through millions of rows; graph windows; a property panel for whatever is
selected; a toolbar of graph types and analyses. On an iPad the panels fold to fit, pinch
zooms, two fingers rotate a 3D view, and long press opens what right click opens on a Mac.

### The agent

MCP tools over rmcp, in the spirit of html-mcp's:

- `overview`: books, sheets, graphs, column summaries (name, unit, count, min, max, mean, a few
  rows). No bulk data.
- `read`: a slice of rows or cells, capped in size.
- `apply`: a list of operations (set cells, add a column with a formula, run an analysis, change
  a graph spec), applied atomically, undoable, shown to the owner at once.
- `image`: a PNG of a graph or a sheet range, so the agent sees what it changed.
- `read_comments`, `write_comments`, `listen`: the comment loop and Call agent, as html-mcp.
- `export`: a graph to SVG, PDF or PNG into a path, for html-mcp and tex-mcp projects.

A guide file tells the agent how specs and operations work, and the plugin makes it read the
guide first, as html-mcp's does.

### Sign-in and serving

One server per account, on a port of its own, behind a page token as html-mcp's pages are,
and reached through labdeck's relay (which passes WebSockets and can carry the token as a
header) or an SSH forward. No passwords, TLS or accounts of its own in the first release.
Files are the account's own; nothing is shared across accounts.

### Stability and speed

- Unit and property tests for every analysis against reference values (fits, FFT, statistics);
  golden-image tests for the renderer; round-trip tests for xlsx and Arrow files; fuzzing of
  xlsx and CSV import; browser tests in Playwright on phone, tablet and desktop sizes, as in
  labdeck.
- Targets:
  - a 10-million-point line pans and zooms at 60 frames per second on the owner's iPad;
  - a 1000 × 1000 surface rotates at 60 frames per second there;
  - a 100,000-row xlsx opens in under two seconds;
  - a fit of 100,000 points finishes in under a second.
  CI benchmarks the server side and headless drawing on every change; the iPad targets are
  checked by hand on the owner's iPad before each release. With WebGL2 instead of WebGPU the
  output must be the same and may be slower.

## Releases

Each step ends with something the owner can use (order proposed and accepted on 2026-12-15):

1. Worksheets and spreadsheets with xlsx and CSV in and out, column formulas, 2D line and
   scatter graphs with error bars, two Y axes, log axes, several series and panels, rich-text
   labels, SVG, PDF and PNG export, the agent's MCP tools and comments, iPad use, and the
   decimation that keeps 10 million points smooth, and live imports of CSV, text tables, SPICE
   raw files, Spectre PSF, `.npy` and `.npz`. Large data is designed in from the start because
   adding it later would change the storage and the drawing. Received xlsx files keep what
   datadeck does not model from this release on.
2. 3D: surface, contour, heatmap, wireframe, 3D scatter and bars, matrices. Imports of EDA
   reports, Parquet and HDF5.
3. Analysis: fitting, basic computation, signal processing.
4. Statistics graphs, and Excel formula coverage widened from the files the owner receives.

## Calls made while writing

The owner did not decide these: two kinds of sheet (Arrow worksheets beside IronCalc
spreadsheets), the project as a folder with an operation log that only the server writes
(graph specs excepted), content-addressed history pruned by age, JSON graph specs, decimation
by min-max pyramids, density images for huge scatters, vector 3D export up to a size limit,
rich-text labels with a TeX math subset, theme fonts embedded as subsets, figure links by
project path and graph id with explicit export, one server per account behind a page token,
GPU export with a CPU fallback, release 1's 2D scope, and the speed targets checked by hand
on the iPad, and which release each import format lands in.

## Left to the builder

- The exact JSON schema of graph specs and operations.
- The page's component structure and the look of panels, within labdeck's style.
- How IronCalc ranges are exposed as worksheet views.
- Which fit algorithm (Levenberg-Marquardt is the expected default) and which crates for FFT
  and statistics, provided they compile to wasm.
- The repository's name and licence, once the owner picks the tool's name.
