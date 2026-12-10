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
| Boards in the sidebar: new, open, rename (F2 or the pencil), delete | `src/components/Sidebar/BoardList.tsx` |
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
- Strokes are saved as one array, capped at 8 MB. Split them into rows if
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
  is an ellipse. Pasting or dropping a flowchart on a board works too.
- **Send to chat** goes to the focused chat's composer, or to the new-chat
  screen when none is open.
- **PDF pages** are rendered by the app window (PDF.js; 1568 px on the long
  edge as JPEG), laid out 800 units wide, three to a row, below what is there.
  Over the API this needs the real window: a browser tab cannot answer, so the
  call waits 45 s and fails. A board holds 8 MB of items, about 15 pages.
- **`.dpo` import** maps strokes (a multiply or see-through stroke is a
  highlighter), rect, ellipse, line and arrow, text, notes, pictures (from the
  `.board` file, or beside a `.dpo` as `.dpo/<id>.bin`), flow-chart nodes and
  edges (an arrow between the boxes), frames (an outline, its name, and the
  first one's paper), and calculations and ink results as text. A pink note on
  the new board lists what was left out: PDF pages, graphs, dimensions, symbols
  (their labels stay), controls, other shape kinds, and fills, rotation, dashes
  and arrowheads. Test file: `src-tauri/tests/fixtures/dpo-every-item.json`.
- **Limits:** an arrow is a plain shape, not a connector, so moving a box leaves
  its arrows; copy and paste keep to this page's memory, not the system clipboard.

## Later phases (a proposal, not scheduled; 1 to 4 below are built)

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
5. **Engineering tools:**
   - Flow-chart nodes and connectors, and decision trees.
   - Dimensions, ruler and protractor, symbols.
   - The units calculator, typeset and handwritten maths, and graphs.
6. **Pages, presenting, recording sound, board history**, and merging a board
   changed on two machines.

Phases 3 and 4 above are built; `.dpo` files are read.
