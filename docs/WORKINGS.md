# Workings inside MultiZone

The user's drawing app, **Workings** (formerly Draw · Plan · Order), is to stop
being developed on its own and move into MultiZone: real-time drawing that
stays light, and stronger annotation beside a source. This file says what is
built, how it fits together, and what each later phase takes over.

- **Source:** GitHub `JammingDino/draw-plan-order`, v0.7.x, about 24k lines of
  plain JS in about 40 modules, no build step. There is no checkout under
  `~/Development`; clone it read-only to compare behaviour.
- **The design picked (7–8 Dec):** A and C together, from the three-way
  artifact (https://claude.ai/artifact/7FNgaWPWbav2K8MQkWBKd1).
  - **A, boards are tabs:** a board is a tab like a chat or a file. It docks,
    splits and floats with everything else, and the sidebar lists the boards.
  - **C, the study desk:** a source (a PDF or notes in a study project) opens
    with its board beside it, to annotate while you read.
- **Not an embedded frame.** The 4 Dec idea (Workings in a sandboxed iframe)
  is dropped. Its features are rebuilt here in React, a phase at a time.

## Phase 1 (built, 10 Dec)

| Part | Where |
| --- | --- |
| `boards` table: title, optional project, strokes as one JSON array | `src-tauri/migrations/087_boards.sql` |
| List, get, create, update (rename or replace strokes), delete, and a `boards-changed` event | `src-tauri/src/commands/boards.rs` |
| HTTP routes `/api/boards…`, plus `POST /api/boards/:id/desk {source}` | `src-tauri/src/api/routes.rs` |
| `board:<id>` tab ids: name, icon, layout | `src/lib/tabLayout.ts`, `trellisLayout.ts`, `Tiles.tsx`, `MobileTiles.tsx` |
| The canvas | `src/components/Board/BoardTab.tsx` |
| Zoom, erase and load maths, tested | `src/lib/board.ts`, `scripts/board.test.mjs` |
| Boards in the sidebar: new, open, rename (F2 or the pencil), delete | `src/components/Sidebar/BoardTiles.tsx`, `BoardRow.tsx` |
| The desk button on each source in the Study panel | `src/components/Workspace/StudyPanel.tsx` (`openOnDesk`) |

**The canvas:**
- **Tools:** pen, highlighter, eraser and pan; six colours and three sizes;
  undo and redo (Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y).
- **Ink:** a pen's pressure sets the width (`w × (0.5 + pressure)`). Mouse and
  touch draw at 0.5. Coalesced pointer events keep a fast pen's line smooth.
  The highlighter is see-through and drawn under the ink.
- **The colour "ink"** is the theme's text colour, so a board reads in both
  light and dark.
- **Moving around:** the wheel pans; Ctrl + wheel or a trackpad pinch zooms
  about the cursor. On touch, one finger draws and two fingers pan and zoom.
  A second finger cancels the stroke the first one started. The middle mouse
  button pans. Flipping a Surface Pen to its eraser end erases.
- **Eraser:** takes whole strokes, and one drag is one undo step.
- **Saving:** the whole stroke list is saved 400 ms after a change. Each window
  tags its saves, so only the *other* windows reload. Deleting a board closes
  its tab everywhere.

**The desk:** the Study panel's pen button on a source opens the file as a tab
and, in a pane to its right, the project's board named after that file. The
board is made the first time. Over the API: `POST /api/boards/:id/desk`.

**Differences from Workings, on purpose for now:**
- A finger draws here, where in Workings it always pans. The phase 1 brief
  asked for one finger to draw and two to pan.
- A board opens at the origin, at 100%, with no "fit to content".

**Limits (marked `shortcut:` in the code):**
- Strokes are saved as one array, capped at 24 MB. Split them into rows if
  boards grow that big.
- Every change redraws every stroke. Cache the settled ink in a bitmap if
  big boards lag.

## Phases 2–4 (built, 10 Dec)

- **Items:** a board is a typed list in drawing order: `stroke`, `shape`
  (`k`: line, arrow, rect, ellipse), `text`, `note`, `image` (a data URL).
  Migration `090_board_items.sql` turns each old board's strokes into stroke
  items (the old column is left alone). The API returns `items` and, for old
  clients, `strokes`; a `strokes` write replaces only the stroke items.
  Per-board `paper`, `paperColor`, `touch` and `pressure` ride on the same
  `PATCH /api/boards/:id`.
- **Ink** (`src/lib/ink.ts`, ported from Workings' `freehand.js` and
  `recognize.js`): a live low-pass on the pen, curves through the midpoints of
  the samples, pressure feels (light, normal, firm), hold still 550 ms to snap
  to a line, arrow, rectangle or ellipse (judged on the raw pen, not the
  steadied line), scribble-to-erase, paper plain, lined, grid or dots, and
  paper colours (ink flips dark or light to suit).
- **Objects** (`src/lib/board.ts`, `Board/paint.ts`): select (box) and lasso,
  move, resize from a corner, Delete, text boxes and sticky notes (double-click
  to edit), images by paste (shrunk to 1200 px). Everything goes through the one
  undo stack.
- **One finger:** the paper menu's "One finger" is Draws (default) or Pans;
  two fingers always pan and zoom.

**Not done:** triangle and diamond snaps, text boxes sized by an estimate not
measured. Not tried on real touch or a pen.

## Phases 3–4 and the gaps (built, 10 Dec)

| Part | Where |
| --- | --- |
| `board_read` / `board_write`, the `boards` tool group (moderate, in the Research and Code presets and Everything, in no other) | `src-tauri/src/tools/boards.rs` |
| Mermaid `flowchart` / `graph` parser and layered layout | the same file; `POST /api/boards/:id/flowchart {mermaid}` |
| Send to chat (PNG of the selection or board, plus its text) | toolbar button; `src/components/Board/exportPng.ts`, `composerDraft.files` in the store |
| PDF pages on a board | toolbar button, the Study source list's picture button, `POST /api/boards/:id/pdf {path, pages}` |
| `.dpo` / `.board` import | sidebar button, `POST /api/boards/import-dpo {path, projectId?}`; `commands/dpo_import.rs` |
| Copy, cut and paste a selection; fit to content; note colours | `BoardTab.tsx`; `fitView` in `lib/board.ts` |

- **The tools.** `board_read` with no id lists the boards; with one it gives a
  board as lines: `#n note [colour] x,y WxH: text`, `#n text …`, shapes, and each
  arrow as `#a -> #b` (the items its ends touch), with the pen strokes counted
  and boxed. `board_write` takes `nodes` (`note`, `box`, `ellipse` or `text`,
  with `x`/`y` when placed by hand), `edges` between node ids, a `direction`, or
  `mermaid`; with `title` and no `board_id` it makes a board (in the chat's
  project) and opens it beside the chat. Nodes without a position are laid out
  below what is on the board: layers by longest path, loops' closing edges
  ignored. Not a phone-only tool: boards are in the database, so the phone keeps
  them (they are not in `needs_computer`).
- **Mermaid** carries nodes in `[ ]`, `( )`, `(( ))`, `{ }`, edges `-->`, `---`,
  `-.->`, `==>` with `|label|` or `-- label -->`, chains and `;`. Subgraphs,
  `style`, `class`, `click` and anything else are listed as left out. A diamond
  is a diamond (an ellipse before phase 5). Pasting or dropping a flowchart on a board works too.
- **Send to chat** goes to the focused chat's composer, or to the new-chat
  screen when none is open.
- **PDF pages** are rendered by the app window (PDF.js; 1568 px on the long
  edge as JPEG), laid out 800 units wide, three to a row, below what is there.
  Over the API this needs the real window: a browser tab cannot answer, so the
  call waits 45 s and fails. A board holds 24 MB of items, about 45 pages.
- **`.dpo` import** maps strokes (a multiply or see-through stroke is a
  highlighter), rect, ellipse, line and arrow, text, notes, pictures (from the
  `.board` file, or beside a `.dpo` as `.dpo/<id>.bin`), flow-chart nodes and
  edges (an arrow between the boxes), frames (an outline, its name, and the
  first one's paper), and calculations and ink results as text. A pink note on
  the new board lists what was left out: PDF pages, graphs, dimensions, symbols
  (their labels stay), controls, other shape kinds, and fills, rotation, dashes
  and arrowheads. Test file: `src-tauri/tests/fixtures/dpo-every-item.json`.
- **Limits:** copy and paste keep to this page's memory, not the system clipboard.
  (Arrows are connectors since phase 5.)

## Phase 5: engineering tools (built, 10 Dec)

| Part | Where |
| --- | --- |
| Connectors, diamond, shape labels, tree layout | `lib/board.ts` (`relink`, `bindEnds`, `edgePoint`, `connectorPath`), `Board/paint.ts`, `tools/boards.rs` (`tree_layout`), `POST /api/boards/:id/tree {root, direction?}` |
| Units per board (migration `091_board_units.sql`) | `unit` px, mm, cm or in, and `scale` (how many units one board unit is), on the board and `PATCH /api/boards/:id` |
| Dimension, ruler, angle (protractor), symbols | items `dim`, `ruler`, `angle`, `symbol`; `lib/symbols.ts` (the original's 31 parts, each its own size; 15 until round three) |
| Units calculator | `lib/calc.ts`; the calculator button in the shapes group |
| Typeset maths | item `math` (TeX), KaTeX in a layer over the canvas |
| Graph | item `graph`; `lib/graph.ts`, the same evaluator as the calculator |

- **Connectors.** A line or arrow with `a` and `b` (the `id`s of two items) follows
  them: after any move, resize, paste or load the canvas puts its ends back on the
  items' outlines (`relink`; an ellipse and a diamond are met on their curve or
  corner, a box on its edge, an elbow on the middle of the facing side). Delete an
  item and the connector lets go of that end and stays put. Any item that can be
  attached to gets an `id` the first time (shapes, text, notes, pictures, graphs, maths,
  symbols). Made by the connector and elbow tools (drag from one item to another), by a
  pen line or arrow snapped on an item, by `board_write` edges (`route: "elbow"`),
  by Mermaid, by `.dpo` edges and arrows bound to shapes, or by writing `a` and `b` over
  `PATCH`. A closed shape has a label (`s`, double-click to type), a connector's label sits on it.
- **Tree layout.** The tree button (or `POST /api/boards/:id/tree {root: id or #n,
  direction: down|right}`) lays out everything reachable from the root along connectors
  (`a` to `b`): the root stays, each level is a row, parents sit over their children, children keep their
  left-to-right order. A node reached twice keeps its first place. Done in Rust, so the API and the button share it.
- **Measuring.** A dimension shows `length x scale` in the board's unit (`100.0 mm`),
  or its own text `s`; `off` is how far its line sits to the side (negative: above a
  left-to-right line). The ruler is ticked at 1, 2 or 5 times a power of ten of the unit.
  The protractor is drawn as one arm (drag from the corner), then a click for the other, and
  reads the angle in degrees. Choosing a unit in the paper menu sets the scale that makes a board
  unit a printed pixel (1/96 inch) at 100%; the number can be edited.
- **Calculator.** `5 km + 300 m` is `5.3 km`, `1 h to min` is `60 min`, `F = 2 kN`
  then `M = F*3 m` is `6 kN·m`. Dimensions are checked (`5 m + 3 s` says so). It keeps the
  unit the sum was written in, else a named SI unit. Multiplication by juxtaposition binds
  tighter than `/`, `in` converts only before a unit name (use `to` for inches). No temperatures,
  complex numbers, matrices or calculus (Workings has them). Its lines are put on the board as plain text.
- **Maths** is typeset with KaTeX, already a dependency (`rehype-katex`, loaded at start), in a
  layer over the canvas. (A PNG of the board has it typeset since phase 6.)
- **Graphs.** `y = f(x)` for up to six functions, sampled 400 times over `x0` to `x1`, drawn on the canvas
  with a grid, ticks and a legend. Without `y0` and `y1` the y range is the 2nd to 98th percentile of the curves
  (so `tan` is readable); a curve breaks where it is not a number or leaps across the plot. `deg: true` makes trig take degrees.
  Select a graph to edit its functions and ranges. It does not reuse the chat's `plot_function` (function-plot):
  that draws SVG, these have to be canvas items that move, resize and export with the board.
- **The tools.** `board_write` `marks`: `dimension`, `ruler`, `angle`, `symbol`, `graph`, `math`, plus `unit`
  and `scale`; node `kind: "diamond"`. `board_read` lists them (dimensions in the board's unit, an angle in degrees,
  connectors as `#a -> #b`).
- **`.dpo` import** now maps diamonds (decisions), edges and arrows bound to shapes as attached connectors (elbow
  edges as elbows, labels kept), linear dimensions, angles, symbols whose kind we have (a resistor keeps its label), graphs
  (functions, x range, y range unless auto, degrees) and the drawing scale. Still dropped: PDF pages, 3D graphs, radius and diameter
  dimensions, reflex angles, other symbols (their label stays as text), other shape kinds, fills, rotation, dashes, arrowheads.
- **Limits:** a dimension is not attached to the shape it measures; angle and dimension handles do not exist, set `off` or the points over the API; symbols
  cannot be rotated and are stretched to their box; none of it tried on touch or a pen. (Since 10 Dec, w3: a connector moved alone lets go of its items, and a selected line or arrow has end handles to drag off or onto items; the calculator is `POST /api/calc` and a `calc` mark; see "Round two" below.)

## Phase 6: pages, presenting, history, sound (built, 10 Dec)

| Part | Where |
| --- | --- |
| Migration `092_board_pages.sql`: `pages` on `boards`, tables `board_versions` and `board_audio` | `src-tauri/migrations/` |
| Pages: `lib/boardPages.ts` (split and join), the page strip `Board/PageStrip.tsx`, `pages` on `PATCH /api/boards/:id` | `BoardTab.tsx` (`goPage`, `setPageList`, `setAll`) |
| Present mode | `BoardTab.tsx` (`startPresent`, `presentPointer`), `POST /api/boards/:id/present` |
| History | `commands/boards.rs` (`snapshot`, `restore_version`), `Board/HistoryPanel.tsx`, `/api/boards/:id/versions…` |
| Sound | `Board/useBoardSound.ts`, `commands/boards.rs` (`set_audio`), `/api/boards/:id/audio` |
| Maths in a PNG | `Board/mathImage.ts`, `Board/exportPng.ts` |

- **Pages.** A board has `pages: [{id, name}]` (empty is one page). An item's `pg` is its page's id; none means
  the first page, so every old board is one page and nothing in the old data changes. The canvas holds only the
  page in front, so every index in the canvas code is still an index into that page's items; the other pages wait
  in a list and are put back together when it saves (the first page's items carry no `pg`). The strip under the
  board: previous and next, one tab a page, add (after this one), rename (pencil or double-click), move earlier
  or later, delete (asks first when the page has items). Each page keeps its own view; undo starts afresh on
  a page change. Over the API: `PATCH {pages}` (dropping a page from the list drops its items when `items` are not
  sent too); `POST …/flowchart` and `…/pdf` take `page` (1-based); `board_write` takes `page` (a number, or a name
  that is made when new) and `board_read` marks lines on later pages `[p2]`. Send to chat sends the page in front.
  `.dpo` import: a frame stays a frame (see Frames below), on one page, as the original has them; before 0.23.5 two or more frames became one page each.
- **Present.** The toolbar's presentation button, or `POST /api/boards/:id/present {page?, on?}` (the board's tab
  has to be open), makes the board fill the window, fitted to the page and enlarged to fit (up to 4x). Keys: right,
  down, Page Down, Space or Enter for next; left, up, Page Up or Backspace for previous; Home, End; `L` laser, `I`
  ink; Esc leaves. A swipe of a finger or pen turns the page (not a mouse drag, which would flip pages while
  pointing). The laser is a red dot that follows the pointer; ink is red, drawn with the pointer down, and fades
  2.5 s after it lifts. Nothing drawn while presenting is kept. Leaving puts the view back.
- **History.** Before the first save that follows five quiet minutes, the board as it was is kept (thinned out by age,
  60 a board at most; one you named stays; an unchanged board adds nothing). The History button lists them, newest first;
  "Keep this" names the board as it is now. Restore puts a version back and first keeps the board as it was
  ("Before a restore"), so a restore is undone by restoring that. Open tabs reload. Over the API:
  `GET/POST /api/boards/:id/versions`, `POST …/versions/:versionId/restore`.
- **Sound.** The microphone button records while you draw; each stroke (and anything else added) carries `at`,
  ms into the sound (a stroke also `d`, how long it took). Stop saves the sound with the board (one a board, 24 MB;
  `PUT /api/boards/:id/audio {src: data URL, ms}`, `GET` it back, `DELETE` it and the times). Play replays the
  drawing in time with the sound: what was drawn later is not there yet and a stroke in progress grows as it was
  drawn; a slider scrubs; the whole board is back when it stops. Drawing is off while it plays. The board answers
  `recordingMs`. It uses `MediaRecorder` directly: the dictation recorder hands its audio to a transcriber and
  keeps none. **Limits:** an item moved while recording stays where it ended. (Page changes and erasing are replayed since 10 Dec, w3.)
- **Maths in a PNG** (Send to chat, `boardPng`): typeset by KaTeX in an SVG picture with its fonts inlined, drawn
  over the board's other items. Where the webview taints a canvas holding such a picture (Safari), the PNG is made
  again with the TeX as text, as before. A connector's label now sits beside a steep line, not through it. Dimension
  labels were left alone: they already sit along and above their line.
- **Not done:** merging a board changed on two machines; none of it tried on touch or a pen. (Dimension labels nudge apart and versions keep each picture once since 10 Dec, w3.)

## Later phases (a proposal, not scheduled; 1 to 6 below are built)

Grouped from the Workings README. Each phase ships alone.

1. **Ink quality:** smoothing, shape recognition (hold still at the end of a
   stroke), scribble-to-erase, curves through far-apart samples, pressure
   curves, paper patterns and colours.
2. **Selection and objects:** lasso and box select, move and resize, text
   boxes, sticky notes, images by paste. These need a typed item list (`stroke`,
   `shape`, `text`, `note`, `image`) in place of strokes alone, so a
   migration from `strokes` to `items` comes first.
3. **Annotating sources:** PDF pages laid out on the board to write on (the
   desk, one step further), and a picture of a screen to mark up.
4. **The AI on both sides:**
   - Send a board, the view or a selection to the chat as a picture, with its
     text.
   - `board_write` / `board_read` tools, so a model can add notes, nodes and
     edges.
   - Mermaid arriving as native nodes.
5. **Engineering tools** (built, see Phase 5 above):
   - Flow-chart nodes and connectors, and decision trees.
   - Dimensions, ruler and protractor, symbols.
   - The units calculator, typeset and handwritten maths, and graphs.
6. **Pages, presenting, recording sound, board history** (built, see Phase 6 above).
7. **Boards on the phone** (built, 10 Dec, w3): see "On the phone" below.

Phases 3 and 4 above are built; `.dpo` files are read.

## On the phone

*10 Dec 2026 (w3).* The standalone phone (`?phone=1`, 390 px) opens boards from the sidebar like the
computer. Since 12 Dec the tools are the original's rail down the left; the style panel starts folded to a tab on
the right in a narrow pane, the zoom bar sits above the page strip, and the board's top bar keeps undo, redo and send
to chat with the rest behind "More tools" (`aria-label="More tools"`). One finger draws (or pans, by the board's One finger setting), two
fingers pan and zoom, and the page strip fits and scrolls its tabs. "Import a Workings board" is not
offered on the phone (it needs a file path from a native dialog).

**Sync.** Boards ride the phone sync (migration 093; rules in
[PHONE_STANDALONE.md](PHONE_STANDALONE.md#phase-b-sync)). A board is one row (title, items, pages, paper,
touch, pressure, unit, scale), so its pages and items travel with it.

- A delete wins over an edit on the other side and never comes back.
- A board changed **differently** on both sides keeps the computer's version as the board and saves the
  phone's as a copy "<title> (this phone)" on both devices (the chat rule, mirrored). The same change on
  both sides is not a clash. A board changed on one side just arrives.
- **Not synced:** board versions (per-device history, up to 20 per board) and board audio (up to 24 MB).
  A synced board keeps strokes' `at` stamps, but the sound stays where it was recorded, so the replay
  slider is only there on that device. A board whose row is over 32 MB is not sent.
- Pushes are batched at about 1 MB like every other row; a board's own limit is the 24 MB of items the
  API already enforces, so one board is one batch.
- An open board tab reloads when a sync changes it (`boards-changed`, source `sync`); a tab being saved
  at that moment keeps its own edit and syncs it next time.

## Round two (10 Dec, w3)

**Crisp at any zoom.** Strokes are vectors drawn at zoom x pixel ratio every frame; what showed as "low resolution" once
zoomed in was the stroke itself: points were rounded to a tenth of a unit and a mouse reports whole pixels, so a line
drawn at 100% is a staircase at 800%. Now points keep a thousandth of a unit, and a finished stroke is steadied the way the
original app does it (`relax`: a gaussian along the line, corners kept, ends where the pen was, radius from the Smoothing
setting), plus the pointer's own last position so the end no longer stops short. Zoom goes from 0.05x to 24x (the original's
range). The canvas follows a pixel-ratio change (moving between screens, browser zoom). Old strokes keep the points they
have. Pictures are drawn from their own pixels, so they are as sharp as the file; PDF pages are rendered once at 1568 px on
the long edge and soften past about 200%.

**Big boards.** Settled items are painted into an offscreen bitmap at the current zoom x pixel ratio and the frame draws that
(per page; thrown away when items, theme, paper, units or size change); items outside the view are skipped. When a board
takes over 6 ms to paint, a pan or zoom shows the old bitmap carried to the new view and repaints crisp 100 ms after the view
stops; faster boards repaint every frame as before. 20,000 strokes and 6 pictures, 1440x900 (frame time over a scripted
60-step pan, 30-step zoom and an 80-point stroke): zoom p95 100 ms -> 18 ms, drawing p95 167 ms -> 19 ms, worst frame 218 -> 31 ms;
pan was already at one frame (its worst frame, the first, is the same). While dragging, erasing or resizing the bitmap is
rebuilt every move (the items change), so those still cost a full paint on a board this size.

**Right click.** (round five, 10 Dec) Right click and a pen's barrel button open the original's press menu by default
(`boardRightClick: "menu"`; it was "erase"): a click opens it, a drag draws a box selection. The menu suits what is under the
pointer: on an item or a selection, Copy / Cut / Duplicate / Delete, Colour, Paper (notes), Size (thin, medium, thick, - and +),
Smaller / Bigger, Flip, To front / To back, Group, Lock, Edit the text, Align and space, Frame the selection, Paper size (a
frame), Link to a board, Copy style / Paste style, Copy as a picture, Paste here, Send to chat, Undo / Redo; on a locked item,
Unlock; on bare paper, Paste here, Select all, Fit, Frame here, the tools, "Add here…", Frames on this page, "Measure…" (calculator,
measure, drawing scale), "Board…" (search, export, PDF, present, clear the panels, history, info, notebook, share as a pack, chisel
nib), Unlock all, Pen setups.
On touch a held finger (500 ms) opens a short one under the hand (tools, Paste here, Add here, colours, sizes, "More…"): slide to a choice and let go (`boardHoldMenu`, on; a held pen too, and the right button after 260 ms). Erase, pan, select and nothing stay as choices.

**Adding things** (21 Dec). One list (`components/Board/addMenu.ts`: chats, goals, automations, filling frames, windows, widgets, notes,
maths, pages, frames) in three places: "Add here…" in the right-click menu (it lands where you clicked); the toolbar's Add button
(cards with a search; it lands in the middle of the view); and the same panel kept open beside the board, or along the bottom where
there is no room beside it (a phone), to drag from by mouse, pen or finger. `boardAddDocked` (off) keeps it open at the side,
`boardAddShown` brings it out or puts it away; both over the settings API, which also opens and closes the pop-up on the board in front.

**Settings -> Boards** (app settings, over `PATCH /api/settings/app_settings`): `boardRightClick`, `boardTool`,
`boardColour`, `boardSize` (0-4: fine, medium, thick, bold, marker), `boardPressure` (on or off), `boardPressureAmount` (0-0.95, 0.6), `boardOpacity` and `boardHighlighterOpacity` (0.1-1; what a board's pens start with), `boardSmoothing` (0-1), `boardHoldMs` (0 = never snap),
`boardScribbleErase`, `boardWheel` (`pan`|`zoom`), `boardHoldPen` (a held pen opens the menu too, on),
`boardHoldDelay` (200-1500 ms, 500), `boardToolsShown`, `boardStyleShown`, `boardTopShown`, `boardBottomShown`, `boardClear` (panels folded away; a phone shows one bar while `boardToolsShown` or `boardBottomShown` is on), `boardStyleMore` (the style details beside the colours, off; on a narrower board they close when another panel opens), `boardControlSize` (0 = by screen, else a factor), `boardStickyTools` (keep a shape tool after drawing, on), and for new boards `boardPaper`, `boardPaperColor`; `boardTouch` (`auto`|`draw`|`pan`) is for every board. New
boards made over the API or by an agent take the paper, colour and finger setting too. Defaults are today's, except right
click (menu, as the original; it was erase) and smoothing (0.5, the original's default; it was none).

**Other round-two items.**
- *History:* a version holds a picture as `blob:<sha256>` and the picture is stored once per board (`board_blobs`, migration
  `094_board_blobs.sql`, which also adds `events` to `board_audio`); at most 20 versions and 48 MB of them per board. A board
  with 1.5 MB of picture and 6 versions went from 9 MB of versions to 1.5 MB once plus 1 KB each. The sync format is
  unchanged (versions were never synced). The items cap stayed at 8 MB (24 MB since 0.23.9); what changed is that HTTP carried only 2 MB (axum's
  default), so a board with pictures could not be saved or created over the API or from the browser; board routes now take 32 MB.
- *Replay:* a recording stores page changes and erased items (`events` on the audio: `{at, k:"page", id}`,
  `{at, k:"erase", page, item}`); replay shows the page in front at that time and an erased item until it was erased.
- *Labels:* dimension and ruler labels slide out along their normal until they clear the labels placed before them (also in
  a PNG). A connector can be moved alone (it lets go of items not moved with it) and a selected line or arrow has end
  handles: drag one off its item, or onto another.
- *Calculator:* `POST /api/calc {text}` -> `{lines: [{src, out, err?}]}` and a `calc` mark in `board_write`
  (`{type:"calc", x, y, text}` writes `sum = answer` lines as text and returns the answers). It is a Rust port of
  `lib/calc.ts` (`src-tauri/src/calc.rs`): two copies, held to the same answers by `src/lib/calc-cases.json`, which both sides' tests read: change both, and add a sum there. Also fixed `2^-2`, which failed in the board's own calculator.
- One-letter tools: V select, P or B pen, H highlighter, E eraser, T text, K note, G lasso; 1-6 pick a pen colour.

## Differences from the original (draw-plan-order, read 10 Dec)

Fixed: finished-line steadying (`relax`) and the end gap; zoom range; one-letter tool keys; right click now configurable
(the original makes it an instant long-press: a selection box or a menu).

Matched on 10 Dec (round three, w3): the stroke's pressure curve (the original's smoothstep, thinning 0.6, scaled so a mouse draws the set width) and
tapered ends (0.6 of the width at the tip, full by 2.5 widths in); live smoothing that depends on pen speed (a slow hand is pulled most, from the
Smoothing setting) and samples closer than half a screen pixel dropped; pen sizes 1.2 / 2.2 / 4.2 (what the original's 1.5 / 3 / 5.5 draw with a
mouse) and highlighter 10 / 22 / 40 at 40% (highlighter lines are now smoothed too); the eraser at 26 px across at any zoom, along the whole path of a
fast rub, with a second mode that rubs out only the part it touches (Settings -> Boards -> Eraser, `boardEraser`: `object`|`partial`); Space-drag
pans; the wheel zooms by 0.0035 per unit. PDF pages re-render at zoom x pixel ratio (up to 8192 px a side, only the pages in view, the last four
kept) once the view is still; a picture is kept at up to 2400 px. Strokes saved before the finish-steadying (all points on a 0.01 grid) are
steadied as they are drawn, behind the Smoothing setting, never in the stored points (radius: the setting's, at most 4 pen widths).
Kept as ours: one finger draws by default (the setting says otherwise), 1.2 / 2.2 / 4.2 as three sizes, the eraser measured in screen pixels
(the original's is in board units, so it shrinks as you zoom), no taper setting.

Still not the same: strokes are drawn piecewise with round caps at their own width (a very fast pressure jump can show a step the
original's one outline smooths); a PDF page is one texture up to 8192 px, not tiles, so past about 1000% it softens (a window
opened remotely keeps the 1568 px page); the original's frames are sheets with ruling and a pages list, ours are rectangles
with a paper size. The rest is the checklist below. Round five (10 Dec) changed the lines that said "not here" about the press menu,
lock, align and distribute, favourites, search, links, the laser tool, the chisel nib and frame paper sizes.

## Port checklist (draw-plan-order, 10 Dec round five)

Ported (P), not yet (N), won't (W, with why). Ordered by how much a user of the original would miss it.

P  press menu on right click and long press (above), with colour, size, scale, lock, align, group
P  pen setups (the original's favourite pens): Settings -> Boards `boardPens` (up to 8: tool, colour, width, nib, pressure,
   smoothing, hold), toolbar bookmark button, menu, Alt+1 to 8
P  lock in place (`lk` on an item): not picked, moved or erased; Unlock from the menu on it or on bare paper
P  align left / centre / right / top / middle / bottom, space across / down (groups move as one)
P  search the board (Ctrl+F, toolbar, menu): text, notes, maths, labels, frame names, graph functions, all pages
P  links between boards (`ln` on an item): menu Link to a board, Follow the link, Ctrl+click
P  laser pointer as a tool (toolbar, menu), not only in Present
P  chisel nib (`nib: "chisel"` on a stroke; `boardNib` setting, pen setups, menu)
P  frame paper sizes (A4, A3, A5, Letter, 16:9, 4:3, square, turn sideways) and copy a selection or frame as a picture
P  copy style / paste style
P  arcs take a second click for their bulge (to either side); boxes, ellipses, polygons and arcs snap to points like the measuring tools; a stroke begun on a ruler edge or a protractor arm runs along it
P  zoom pad (`boardZoomPad`: touch, always, off): a round pad, drag up to zoom in, down to out, double-tap to fit
P  cropping by dragging a picture's edges (menu: Crop by dragging the edges); crop by tenths stays
P  calc block toolbar button (shapes flyout), and the menu row
P  save the whole board as a PDF, a page for each board page (menu, toolbar)
P  a frame's own ruling (lined, grid, dots) and a Frames on this page list (menu) that goes to one
P  regular polygons (tool; Sides in the menu), arcs (tool; drawn as ink), a measure tool (length, angle, deltas; nothing kept), arrow / dot / filled heads at either end of a line (menu: Line ends)
P  hatching on closed shapes; dimensions, rulers and protractors snap to ends, corners and middles (`boardSnapPoints`)
P  stencils, as far as drawing goes: a stroke begun on a ruler's edge runs straight along it (our ruler is an item)
P  calc blocks: text with `calc` draws each line's answer after it (menu: New calc block here, Calculate each line)
P  cropping a picture, a tenth at a time from any side, and back to whole (menu; `cr` on the image)
P  save a frame (or any selection) as PNG or a one-page PDF (native `write_export_bytes`); copy as a picture
P  repeat: copies stepped right or down, or in a ring of 6 or 12 (menu)
P  turn 90 degrees (menu, Shift+R, arrange bar): points turn; words, pictures, symbols and graphs stay upright and move round, notes and frames swap sides
P  equal-gap guides: dragging spaces a box evenly between neighbours (or as the pair before it), with each gap's size labelled
P  pen pressure curve, taper, steadying, sizes, highlighter, eraser (object and partial), scribble erase, shape snap on hold
P  smart guides, snap to grid, flip, nudge, duplicate, front / back, group, frames, tap undo
P  pages, presenting (frame by frame), history, sound recording and replay, PDFs, pictures, `.dpo` import
P  connectors that follow items, elbow routes, tree layout, flowcharts, graphs, typeset maths, calculator, units, symbols,
   dimensions, ruler, protractor
N  search inside a PDF's text layer; the original's quieter shading of the other matches
P  the action bar that follows a selection (`boardActionBar`: touch, always, off): copy, cut, duplicate, delete, arrange, turn, flip, group, edit
P  a small padlock drawn on locked items
P  ruler and protractor as stencils laid over the board, the protractor's curve drawn along (was won't; reconsidered and
   built 12 Dec as an overlay that is not saved, F15 in the parity audit)
W  handwritten maths recognition (inkmath): the original's own recogniser is thousands of lines; the chat reads a board's picture instead
W  merging a board changed on two machines by hand: boards sync through the app's own sync

Counts (lines above): ported 32, not yet 1, won't 2.

### This round (12 Dec, w1): the parity audit

The checklist above was a feature at a time. [WORKINGS_PARITY.md](WORKINGS_PARITY.md) goes module by module through the
original and asks how it feels; it found 15 feel gaps and 56 behaviour gaps the checklist missed or called done; 15 and 47 are closed.
Closed this round:

P  the original's chrome: tool rail down the left with flyouts (420 ms hold, right click or a second click), a foldable
   style panel down the right (colour, any colour and recent colours, fill, size, opacity, line style, corners, text
   size, note colour, pen setups, eraser mode, arrange), a zoom bar with the zoom in %, Ctrl+\ hides them all
P  shapes as the original draws them: rounded corners (10), weight from the size, fill, five line styles, opacity;
   line, arrow and triangle tools; the shape tool stays in hand (`boardStickyTools`)
P  Shift while drawing (squares, circles, 15 degree lines), Alt from the centre, Alt+drag duplicates
P  hold to snap finds diamonds and triangles
P  the original's keys: R O L A D C Q Y S F, Ctrl+A, Ctrl+R / Ctrl+Shift+R, F2 / Enter, Ctrl+0 / = / -, Shift+1, Ctrl+',
   F5, Ctrl+Alt+C / V, Ctrl+Shift+H, Page Up / Down, 1-8 colours (recolour a selection), mouse side buttons, Esc to select
P  Tab adds a child box, Enter a sibling, joined by an elbow arrow, label open
P  double-click edits with any drawing tool; on bare board it starts a text box
P  hold the pen (or finger) still: a ring fills, then the menu (`boardHoldPen`, `boardHoldDelay`); the eraser shows its ring
P  eight handles (sides stretch one way), the original's selection outline, and a turn handle on a stalk: boxes turn
   (`rot` on a shape), words, notes and pictures go round upright; Shift keeps to 15 degrees
P  hold then drag draws a selection with any tool, and the tool stays in hand: a press on the selection moves it
P  the original's palettes (eight colours, a lighter set in dark, pastel highlighters) and five pen sizes
P  the zoom pad: a strip along the bottom to write large in, landing small in a box that steps along the line
P  ruler and protractor stencils over the board (zoom bar), moved, turned by the knob, drawn along (the curve too)
P  text font (Clean or Hand, `font: "hand"`) and align (`al`); W, H, X, Y fields; an eyedropper; a circle tool
P  dropping picture files where they land; a dropped PDF opens the pages panel
P  picking reach per pointer (16 / 10 / 8 px), the palm rule, two fingers held keep undoing, readouts beside the pen,
   PDF pages dark on dark paper, each page's view kept, notes that say what a snap or scribble did

### Round two (12 Dec, w1): the nine open rows

All nine closed, each compared with the original side by side (the audit's "Round two" section):

P  links: the chain badge on a linked item, a tap follows it, a note with Back; links to a frame (`ln: "#id"`) or a
   page (`ln: "@pageId"`) of this board as well as to a board
P  a drag over a PDF page or picture gathers the ink on it (the page only when boxed whole); holding still 300 ms lifts it
P  polyline, force and moment tools; a line or arrow can run through points (`pts` on a shape: moved, scaled, turned,
   flipped and exported with it)
P  a Wire tool between symbols (an elbow line, `r: "elbow"`, tied at both ends), junction dots where three conductors
   meet, parts named as placed (R1, C1, U1…)
P  radius and diameter dimensions (`k: "r" | "d"`), dimension ends attached to what they land on (`ar`, `br`: an id and
   where on its box), path and area measuring
P  the calculator keypad (Basic, Func, Matrix, Units); complex numbers and matrices in the calculator and calc blocks
P  `$…$` and `$$…$$` in a text box typeset in place (Pandoc's dollar rule), on the board and in every export
P  an export dialog with a preview: PDF, PNG or SVG; every page, this page, the selection or the view; SVG is vector
P  board history thinned by age (every version from the last hour, one per three hours for a day, one a day for a
   fortnight, one a week for eight weeks; named versions stay)
P  fixed: arrows on a turned box meet its turned edge; the ruler's knob clear of the style panel; the zoom pad paints
   only the stroke being written
N  still open (smaller parts): symbol spanning and the parts strip, calculus, `$…$` in notes, the export dialog's margin,
   theme and region and a vector PDF, calibrate and snap words, Open as a new board (the audit's hand-off list)

### Round three (12 Dec, w1): the hand-off list

All of round two's hand-off list, each compared with the original side by side (the audit's "Round three" section):

P  symbols: the original's 31 parts (`lib/symbols.ts`, from its own table); a part spans the drag and turns with it
   (`rot`, radians); the parts strip (Circuit / Logic / Mech, Wire); Change to; a wire names the terminal it is tied to
   (`ap`, `bp`); labels above the part. `board_write` symbol marks take the new kinds and `rot` in degrees; `.dpo`
   import keeps every kind and its turn
P  calculator: d/dx, ∫, lim, solve (numeric), list statistics, a Calc keypad tab, variable chips, answers tap back in;
   Ctrl+Shift+K opens and closes it
P  `$…$` in sticky notes; Copy as LaTeX and Typeset beside it for a calc block, graph or maths item
P  export: a vector PDF (`Board/pdfCtx.ts`, the SVG writer's PDF twin), paper A4/A3/Letter, margin, theme, a region
   dragged on the board
P  Calibrate scale from a selected line or dimension; snap markers with a word (end, midpoint, centre, quadrant,
   intersection)
P  history: open a version as a new board (`POST /api/boards/:id/versions/:versionId/copy`)
P  style panel: hatching (`hatch: true | "back" | "cross"`) and head size (`hz`: 0.7, 1, 1.4, 2)
P  the Pages list with small pictures; drag a page to reorder
P  PDF pages past 1000%: the part in view drawn again as a tile
P  a radius or diameter reads off a leader outside the circle
P  a polyline ties its ends to what it starts or ends on
N  still open: the audit's new hand-off list (PDF dpi and PNG scale, the dialog's choices in Settings, pictures in the
   Frames list, hover snap markers, Calibrate from Measure, Up/Down in the calculator, audio clips, 3D graphs)

