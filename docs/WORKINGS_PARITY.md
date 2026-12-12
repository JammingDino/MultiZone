# Workings parity audit (12 Dec 2026, w1)

The user, 12 Dec: "work through Workings and ensure we have every feature from that app in our boards feature… It
should feel similar to use too." The port checklist in [WORKINGS.md](WORKINGS.md) was written a feature at a time and
said 31 of 34 were ported. This audit goes module by module through the original instead, and asks how it *feels*.

**How it was checked.** The original is `JammingDino/draw-plan-order` v0.7.19 (49cc173), cloned read-only to
`~/Development/draw-plan-order-ref` and served on :5291. Its README (the user-facing spec), every module's header
comment and the tuning constants were read, plus the source of `app.js` (input, keys), `ui.js` (rail, panels),
`press.js`, `taps.js`, `tools.js` (constants), `recognize.js` and `camera.js`. Both apps were driven side by side in
Playwright's Chromium at 1200 x 800, dark (`ww1-parity.mjs` in the harness; shots in
`~/Development/MultiZone2-shots/parity/`). Ours was read in `Board/BoardTab.tsx`, `Board/paint.ts`, `lib/board*.ts`
and `lib/ink.ts`. Nothing was tried on real touch or a real pen (no device here): rows about fingers and pens are
read from the code.

**Status column:** **ok** the same (or ours deliberately different and kept, with why), **closed** a gap closed in
this round, **gap** still open, **won't** not planned (with why). The last section counts them.

## The feel gaps, by how much a user of the original would notice

| # | What a Workings user notices first | Original | Ours before this round | Status |
| --- | --- | --- | --- | --- |
| F1 | Where the tools are | A floating **tool rail** down the left (select, pen, highlighter, eraser, shapes, text, note, node, connector, laser, pan; flyouts on hold or a second tap), a **style panel** down the right that changes with the tool or selection, a **zoom bar** bottom left with the zoom in % | One centred strip of 40 small icons in two rows; no zoom readout; colours and sizes for everything in one row | closed: rail, style panel and zoom bar (below) |
| F2 | One-letter keys | R O L A D shapes, C connector, N node, Q laser, Y graph, S symbols, M measure, F page, Ctrl+A, Ctrl+R turn, F2 / Enter edit, Ctrl+0 / Ctrl+= / Ctrl+- zoom, Shift+1 fit, Ctrl+' paper, F5 present, 1-8 colour (recolours a selection), mouse side buttons undo and redo, Esc falls back to select | V P B H E T K G F and 1-6 only; R drew with the pen | closed (M, N not: see the tables) |
| F3 | After drawing a box | The box tool stays in hand and nothing is selected ("Keep drawing tool after each shape", on) | Switched to select with the box selected | closed: `boardStickyTools` (on, as the original) |
| F4 | Shapes look different | Rectangles have rounded corners (10), weight 3, a fill, five line styles, opacity | Square corners, weight 2, no fill, solid only, opaque | closed: corners, weight from the size, fill, dash, opacity |
| F5 | Hold the pen still for a menu | Pen or finger held 500 ms: a ring fills, locks, the menu opens on lift (or 350 ms later); hold then drag draws a selection | A finger only, through the browser's context menu (no ring); a pen never | closed: pen and finger, ring, hold then drag draws a box from the hold point (the original also offers a lasso) |
| F6 | Double-click | Edits text, notes, labels with any tool; on bare board with select it starts a text box | Only with select or lasso; bare board did nothing | closed |
| F7 | Selection handles | Eight handles (sides too), a turn ring on a stalk above, the box turns with what it holds | Four corner handles, dashed box, no free turning | closed: eight handles and a turn handle on a stalk; boxes turn (`rot`), words, notes and pictures go round upright; the selection box stays upright |
| F8 | A finger pans | One finger always pans; the pen draws (Settings can hand touch to the tool) | One finger draws (the phase 1 brief); the board's One finger setting says Pans | ok, kept: an existing per-board setting, default left as it is |
| F9 | Hold to snap | Line, arrow, rect, ellipse, **diamond, triangle** | Line, arrow, rect, ellipse | closed |
| F10 | Shift and Alt while drawing | Shift: square / circle, 15 degree lines; Alt: from the centre; Alt+drag a selection duplicates it | None | closed |
| F11 | The eraser shows its size | A ring round the pointer (and the pen's eraser end before it touches) | A cell cursor | closed (the ring follows a mouse or pen in range) |
| F12 | Decision trees by keyboard | Select a node: Tab adds a child, Enter a sibling, placed in free space, joined by an elbow, label open | None | closed for boxes, diamonds and ellipses |
| F13 | Text panel | Size S / M / L / XL (14, 20, 30, 46), font Clean or Hand, align | One size (18) | closed: sizes, font Clean or Hand, align |
| F14 | The zoom pad | A writing strip along the bottom (Samsung Notes): write large in it, it lands small in a box on the board, the box steps along a line | A round zoom slider called the zoom pad | closed: the Zoom pad button opens the writing strip (back, on, new line, larger, smaller, tab drag); our round zoom slider stays |
| F15 | Ruler and protractor | Stencils laid over the board from the zoom bar, moved and turned, drawn along (the protractor's curve too), not saved | Ruler and protractor are items on the board; a stroke begun on an edge or arm runs along it | closed: Ruler and Protractor stencils from the zoom bar, moved, turned by the knob, drawn along (the curve too, with the angle); our ruler and protractor items stay |
| F16 | Any colour | Every colour row ends in a rainbow swatch for any colour; picked colours kept in a second row (9); an eyedropper | Six fixed colours | closed: any colour, the recent row, and an eyedropper that reads the board's own pixels (works in WebKit) |

## Module by module

### app.js: input, selection, keys

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Long-press delay | 500 ms (Settings → Touch and hold), +300 ms on what select can drag | Browser's context menu (about 500 ms), touch only | closed: our own timer, `boardHoldMs`-like `boardHoldDelay` 500, pen and touch |
| Menu once armed | Opens on lift, or after 350 ms more still | Opened at once | closed (350 ms) |
| Hold then drag | Draws a box or lasso from the hold point, any tool | None | closed (a box; the tool stays in hand) |
| Right click | Instant long-press: click menu, drag box selection | Same (`boardRightClick: menu`) | ok |
| Middle drag, Space drag | Pan | Pan | ok |
| Mouse side buttons | Undo, redo | Browser back and forward (nothing) | closed |
| Hit tolerance | touch 16, pen 10, mouse 8 px | Per item, about 4-6 px | closed |
| Handle pad | touch 12, pen 6, mouse 3 px | 10 px at any pointer | ok |
| Tap | 280 ms, slop touch 12 / pen 6 / mouse 4 px | Two-finger taps only | ok for what we have |
| Double tap | 380 ms, slop touch 28 / pen 12; the two dots drawn are taken back | Browser dblclick; a pen's dots stay | closed: the dots are taken back (the browser's double-click timing stays) |
| Palm | A finger within 1 s of the pen, or a contact over 70 px, is a palm | Second finger cancels the stroke | closed |
| Finger on a selection with select | Drags it; elsewhere pans | Draws (finger draws by default) | ok with finger-draws; with Pans set: gap |
| Selection made with another tool | Pen inside it drags it | Lets go | closed |
| Escape | Drops selection; with none, back to select | Drops selection only | closed |
| Ctrl+A | Select all | Menu only | closed |
| Ctrl+D, Ctrl+G, [ ], Shift+H/V | Yes | Yes | ok |
| Ctrl+R / Ctrl+Shift+R | Turn 90 clockwise / back | Shift+R only | closed |
| F2, Enter | Edit the selected text or label | Double-click only | closed |
| Ctrl+0 / Ctrl+= / Ctrl+- | 100% / 1.25x / 0.8x about the middle | None | closed |
| Shift+1 | Fit | Button only | closed |
| Ctrl+' | Cycle paper | Menu only | closed |
| Ctrl+S | Save now, "Saved" | Saves 400 ms after every change | ok |
| Ctrl+M boards, Ctrl+, settings, Ctrl+\ fold panels | Yes | Sidebar; app settings; none | ok (the app's own); fold: closed (panels fold) |
| 1-8 | Colour; recolours the selection | 1-6, the tool only | closed (1-8 with the original's eight) |
| Alt+1..8 | Pen favourites | Pen setups | ok |
| Alt+drag | Duplicates | None | closed |
| Ctrl+drag | Moves without smart guides | Guides always | closed |
| Paste, drop pictures and PDFs | Yes; a dropped PDF lands where dropped | Paste pictures; drop a flowchart; PDFs by button | closed: pictures land where dropped; a PDF opens the pages panel with its path (where the window can read it) |
| Autosave | 0.5 s after the pen lifts; "saved" in the top bar; rescue on unload | 400 ms; no "saved" | ok (no word shown) |

### ui.js: rail, style panel, bars

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Tool rail | Left, vertical, flyouts on 420 ms hold, right click or a second tap; badge on flyout tools | Top strip | closed |
| Style panel | Right, per tool: pen (colour, 5 sizes, opacity, smoothing, nib, favourites), highlighter (8 pastel colours, 4 sizes), eraser (mode, size), shape (kind, stroke, fill, hatch, weight, line, ends, head size, opacity, corners, sides), text (colour, size, font, align), note (colour), selection (the same plus W, H, X, Y, Turn, Arrange) | Colours and sizes in the strip; the rest in the right-click menu | closed for colour, size, opacity, line, fill, corners, text size, font, align, note colour, W/H/X/Y; head size, hatch and smoothing in the panel: gap (they are in the menu) |
| Zoom bar | −, %, + (click % for 100%), fit, paper, pages, search, ruler, protractor, zoom pad | Fit, search in the strip | closed: −, %, +, fit, paper, search, ruler, protractor, zoom pad (pages are the page strip) |
| Top bar | Menu, title, undo, redo, insert picture/PDF, export, calculator, microphone, theme, settings, "saved" | Undo, redo, send to chat, PDF, flowchart, present, history, sound in the strip | closed (the board's own top cluster); theme and title are the app's |
| Folding | Each of the four folds away; Ctrl+\ all | None | closed (style panel folds; Ctrl+\ hides all) |
| Palette | ink, grey, blue, sky, green, amber, red, violet (lighter set in dark) | ink, red, blue, green, yellow, violet | closed |
| Highlighter colours | yellow, mint, blue, pink, orange, lilac, green, rose | The pen's | closed |
| Note colours | 8 | 6 | ok |
| Any colour, recent row, eyedropper | Yes | No | closed |
| Toasts | Undo after scribble-erase; "what it recognised" on snap; two-finger undo says what | Note line for undo/redo | closed for snap and scribble-erase (a note that goes by itself); two-finger undo says Undo |

### tools.js and freehand.js: drawing

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Pen sizes | 1.5, 3, 5.5, 9, 16 | 1.2, 2.2, 4.2 (what the first three draw) | closed: five (adds 6.9, 12.3) |
| Pressure curve, taper, smoothing, chisel | Yes | Matched in round three | ok |
| Hold to snap | 550 ms, 7 px | 550 ms, 7 px | ok |
| Shapes in the flyout | rect, ellipse, circle (from centre), diamond, triangle, polygon, line, arrow, polyline, force, moment, arc | rect, ellipse, diamond, polygon, arc, connector, elbow | closed: line, arrow, triangle, circle; round two: polyline (a line through `pts`, filled head), force (heavy arrow), moment (three-quarter arc, head where the drag ends) |
| Sticky tools | On | Off | closed |
| Shift / Alt | Square, 15 degrees / from the centre | None | closed |
| Readouts beside the pen | Length and angle, W x H while drawing | Only the measure tool | closed for lines (length, angle) and boxes (W x H) |
| Select: drag over a PDF page selects the ink on it; hold 300 ms lifts the page | Yes | Drags the page | closed (round two): a box picks a picture or page only when it holds it whole; 300 ms still lifts it, and the hold menu waits 300 ms more |
| Eraser | Object or part, 26 across, ring | Matched (13 px radius), cell cursor | closed: ring |
| Text sizes | 14 / 20 / 30 / 46 | 18 | closed |
| Text font Hand, align | Yes | No | closed |
| Polyline Enter to finish | Yes | No polyline | closed (round two): Enter, or a tap on the last point; Esc drops it |

### recognize.js

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Line, arrow, rect, ellipse | Yes | Same thresholds | ok |
| Diamond (corners near the box's mid-sides) | Yes | No | closed |
| Triangle (3 corners, fill 0.34-0.68) | Yes | No | closed (a 3-sided polygon) |
| Scribble erase | Yes | Yes | ok |
| Weight from the stroke's average nib | Yes | Stroke width | ok |

### press.js: long-press menu and action bar

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Menu on bare board | Paste, Paste here, Picture or PDF, Select all; Calculator, Measure from here, New calc block here, Set drawing scale, New graph here, New page here, Search, Export PDF, Present, Board history; Undo / Redo | Paste here, Select all, Fit view, Frame here; tools; pen setups; calc block; chisel; search; PDF; present; undo / redo | ok (ours has more); Paste (system clipboard), Picture or PDF, Measure from here, New graph here: gap |
| Menu on an item | Copy, cut, duplicate, delete, colour, arrange, align, turn, flip, lock, group, style, link, Play from here, Dimension this… | Same set (round five) | ok |
| Ring while holding | Fills over the last 340 ms before firing (never before 120 ms), locks, shows box or lasso | None | closed (fills, then the menu) |
| Action bar | Above the selection (16 px gap, kept 60 px from the top), after a pen or finger | Same (`boardActionBar`) | ok |
| Menu look | Rounded panel, 4 big tiles across the top, then rows with icons, Undo / Redo at the foot | Same shape | ok |

### taps.js

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Two-finger tap undo, three redo | 320 ms, 160 ms join, 14 px | Yes | ok |
| Two fingers held keep undoing faster | 550 ms, then 280 ms falling to 90 ms (x0.82) | No | closed |

### camera.js and zoom

| Behaviour | Original | Ours | Status |
| --- | --- | --- | --- |
| Range | 0.05x-24x | Same | ok |
| Wheel | Pans; Ctrl zooms at 0.0035 a unit; Shift pans across | Same; Shift: deltaX only | closed: Shift+wheel pans across |
| Fit | Pads 90 px, at most 200% | Pads, at most 100% | ok |
| View per board remembered | Yes (`dpo:view:`) | Per page while open | closed (per page, in this browser) |

### Feature modules

| Module | Original | Ours | Status |
| --- | --- | --- | --- |
| guides.js | Smart guides, gaps, Ctrl to skip | Yes; Ctrl skips since this round | ok |
| editor.js | A textarea scaled with the camera | Same | ok |
| frames.js (pages) | Page tool F: A4…16:9 sheets, rulings, Pages list with thumbnails and ⋮⋮ reorder, Page Up/Down | Frames with paper sizes and rulings, a Frames list; Page Up/Down step frames | ok; thumbnails and drag-reorder: gap |
| present.js | F5; laser in hand; corner arrows | Button, F5 since this round; L laser, I ink | closed |
| stencils.js | Ruler and protractor overlays | Items | closed (F15) |
| zoompad.js | Writing strip | Zoom slider | closed (F14) |
| links.js | Chain badge on the item, tap it, toast with Back; link to a page or a board | Menu and Ctrl+click; boards only | closed (round two): the badge (same look), a tap follows, the note has Back; links to a frame or a page of this board too. A board opens beside (our tabs) and Back closes it |
| search.js | Ctrl+F, PDF words, shades others | Same since round five and 8b097c7 | ok |
| history.js | Kept at most every 10 min, thinned by age (hour / 3 h / day / week), Restore, Open as a new board, Ctrl+Shift+H | 20 versions after 5 quiet minutes; Restore | closed (round two): thinned by age as the original (named versions always stay; cap 60); Ctrl+Shift+H closed; Open as a new board: gap |
| audio.js | Mic records; clip on the board; ink picked out as it plays; Play from here | Records; replays the drawing; slider | ok (ours replays); clip item, Play from here: gap |
| repeat.js, style.js | Row or circle; copy/paste style, Ctrl+Alt+C/V | Same; keys since this round | closed |
| symbols.js | Strip of parts by tab, drag to span, wires with junction dots, R1 naming, Change to | 15 symbols stretched to a box | closed (round two): Wire tool (square-cornered, tied to the parts at both ends), junction dots where three conductors meet, parts named as placed (R1, C1, U1, k1); spanning, the strip and Change to: gap. Our labels sit under the part, the original's over it |
| graph.js | y = f(x), 3D surfaces, pen-written functions | y = f(x) | ok; 3D: gap |
| cad.js | Dimensions (aligned, radius, diameter, angle, attached), measure M (distance, angle, path, area), scale with calibrate, snap markers with a word | Dimensions, ruler, protractor, measure, scale, snap points | closed (round two): radius and diameter (drag from a circle or tap it), ends attached to what they land on (they follow it moving, growing, turning), path and area measuring (a tap a corner; Enter). Calibrate and snap words: gap. The original sets a radius's label on a leader outside the circle; ours lies along the line |
| calc.js, math.js | Keypad (Ctrl+K), tabs, history, chips; complex, matrices, calculus | Calculator panel, units only | closed (round two): keypad tabs Basic, Func, Matrix, Units (keys type at the caret, wrap a selection); complex numbers (`i`, `10∠30°`, re, im, arg, conj, roots of negatives) and matrices (`[1, 2; 3, 4]`, det, inv, ᵀ, trace, powers, `A \ b`), in calc blocks too. Ctrl+K stays the app's command palette (won't). Calculus, history and chips: gap |
| tex.js | `$…$` inside text and notes, Copy as LaTeX, Typeset beside it | A separate maths item | closed (round two) for text: `$…$` and `$$…$$` typeset in place by the original's (Pandoc's) dollar rule, so "$5 and $10" stays money; in PNG, PDF and SVG too. Notes, Copy as LaTeX: gap |
| inkmath.js | Handwritten sums answered on `=` | No | won't: thousands of lines of recogniser; the chat reads a board's picture |
| pdf.js | Pages tiled at any zoom, dark-inverted in dark mode | One texture up to 8192 px; not inverted | closed: dark inversion; tiles past 1000%: gap |
| exportpdf.js, exportdlg.js, png.js | Export dialog with preview; PDF vector, PNG tiled 2x, SVG, `.board` | PDF of the board or a frame, PNG of a selection; no SVG, no dialog | closed (round two): Export (top bar and the board menu) opens a dialog with a preview: PDF, PNG or SVG; every page, this page, the selection or the view; transparent background; the file name. SVG is vector, drawn by the same painting code into an SVG writer. Margin, theme and region choices, a vector PDF: gap |
| store.js, format.js, merge.js | IndexedDB, versioned format, merge two machines | Database rows, app sync | ok / won't (merge: boards sync through the app) |
| desktop.js, sw.js, perf.js | Folder saving, updates, offline, Ctrl+Shift+P | The app's own | ok |
| ext.js | Feature registry | React components | ok (not user-facing) |

## Round two (12 Dec, w1)

The nine open rows were closed, biggest first, each checked against the original side by side (Chromium, 1200 x 800,
dark; `pw/ww1-parity3.mjs <step>` for ours and `pw/ww1-parity3-orig.mjs` for the original; shots in
`~/Development/MultiZone2-shots/parity2/`). What a user of the original sees:

- **Links:** the same blue chain badge at the top right of a linked item; a tap on it follows the link and the note
  that follows has **Back**. "Link to…" now also offers a frame or another page of this board.
- **PDF pages:** a quick drag over a page gathers the ink written on it (the page only when boxed whole); holding still
  300 ms lifts the page to move.
- **Polyline, force, moment** in the shapes flyout, drawn as the original's (press, drag, lift for each corner; a tap on
  the last point or Enter finishes; the moment's head lands where the drag ends, anticlockwise).
- **Circuits:** a Wire tool joins parts with square-cornered wires tied at both ends; dots where three conductors meet;
  parts are named R1, R2, C1… as placed.
- **Dimensions:** radius and diameter; a dimension's ends stay on what they were drawn on; path length and area
  (with the perimeter) measured a corner at a time.
- **Calculator:** the keypad in tabs, complex numbers and matrices.
- **Inline maths:** `$…$` in a text box is typeset where it stands.
- **Export:** a dialog with a preview, PDF, PNG or **SVG** (vector).
- **History:** thinned by age as the original's, so a week-old board still has its yesterday and last week.

Known limits fixed: an arrow tied to a turned box meets the turned edge (was its unturned box); the ruler opens with its
knob clear of the style panel on a narrow pane; the zoom pad paints the board under its box once and then only the
stroke being written (it painted every item on every pen sample).

## Counts

Counted from the status column when round two ended.

- **Feel (F1-F16):** 16 found. 15 were gaps, one (F8, a finger pans) is ours kept on purpose. All 15 closed.
- **Module rows:** 89 behaviours compared. 32 the same or ours kept, 56 gaps closed (47 in the first round, 9 in round
  two), none open, 1 won't. Several "closed" rows still carry a smaller open part, named in their cell.
- **Hand-off: the smaller parts still open, biggest first:** symbols that span a drag, the parts strip and Change to;
  the calculator's calculus, history and variable chips; `$…$` in notes and Copy as LaTeX; the export dialog's margin,
  theme and region, and a vector PDF (ours is a picture per page); calibrating the scale from a line, and snap markers
  with a word; history's Open as a new board; head size and hatch in the style panel; page thumbnails and drag-reorder;
  PDF tiles past 1000%; a polyline or moment tied to what its ends touch (they stay where drawn).
