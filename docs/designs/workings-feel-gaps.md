# Boards: feel gaps against Workings (2026-12-15, w2)

The user's first priority for boards is that they *feel* like the original Workings app, not only that they have its
features. The parity rounds of 12 Dec (`docs/WORKINGS_PARITY.md`) matched the features and most of the timings. This
pass read both codebases for the exact numbers: delays, slop, reach, zoom, defaults, undo and keys.

- **Workings:** `~/Development/draw-plan-order-ref` (v0.7.19). Line numbers are in that tree.
- **MultiZone, before this pass:** `feat/0.21` at efe50290. Line numbers are in that tree.
- **Checked live:** `pw/w2feel.mjs` in the harness (Vite + Playwright Chromium, pointer events, CDP pen and touch), at 1280
  (17 of 17) and 390 px with `?phone=1` (21 of 21). Unit tests: `scripts/board-feel.test.mjs`.

## Gaps found and fixed

| Behaviour | Workings value (file:line) | MultiZone value before (file:line) | Fix |
| --- | --- | --- | --- |
| Press on an unselected item with select, then drag | Takes it and moves it in one drag (`js/tools.js:868-879`) | Drew a selection box; you had to click it first (`BoardTab.tsx:1886`) | Takes it and moves it. Pictures and PDF pages keep their gather-the-ink rule |
| Shift+press on an item | Adds it to the selection, or drops it (`js/tools.js:870-872`) | Replaced the selection (`BoardTab.tsx:2250`) | Adds or drops it |
| Shift+box selection | Adds to the selection (`js/tools.js:881`) | Replaced it (`BoardTab.tsx:2250`) | Adds to it |
| Inside an empty box | Only its outline is hit; inside, a drag draws a selection (`js/scene.js:1043`) | Not applicable (no press-to-move before) | An empty shape is taken by its outline, a filled one anywhere inside |
| Dead zone before a move | 3 px (`js/tools.js:1030`) | None: a click with 1 px of wobble moved the item and made an undo step (`BoardTab.tsx:2076`) | 3 px, for moves and handle drags |
| Shift while moving | Keeps to one axis (`js/tools.js:1028`) | Nothing | Keeps to one axis |
| Resize handle reach | Half the handle's hit square plus a pad: mouse 5.5+3, pen 11+6, finger 11+12 px (`js/app.js:2454`, `js/render.js:1293`) | 10 px for every pointer (`BoardTab.tsx:1848, 1867`) | Mouse 9, pen 17, finger 23 px |
| Turn handle reach | Square of 24 (30 after a pen or finger) plus the pad (`js/render.js:1304`) | 10 px (`BoardTab.tsx:1870`) | Mouse 15, pen 21, finger 27 px |
| A line's end and bend handles | hit + pad + 2: 13 / 18 / 30 px (`js/tools.js:891`) | 10 px (`BoardTab.tsx:1868`) | 13 / 18 / 30 px |
| Handle size after a pen or finger | 13 px (8 with a mouse); turn disc 13 at 38 px up (10 at 28) (`js/render.js:1148, 1312`) | 8 px, turn disc 10 at 30 px, always (`BoardTab.tsx:379, 385`; `board.ts:405`) | 13 px, turn disc 13 at 40 px after a pen or finger |
| Double tap with a pen or finger | Its own detector: 380 ms, 28 px (finger) / 12 px (pen), taps under 280 ms; one action per pair with the browser's dblclick (450 ms guard) (`js/app.js:2455-2459, 1005-1047`) | The browser's dblclick only, which Windows does not make for a finger and not reliably for a pen (`BoardTab.tsx:2256`) | Its own detector with the same numbers and guard |
| Double-click reach | The pointer's hit reach: 8 / 10 / 16 px (`js/app.js:1087`) | 2 px on words, 4 px on shapes (`BoardTab.tsx:2265`) | 8 / 10 / 16 px |
| A pen's two dots on a double tap | Taken back only if the double tap did something; a colon stays (`js/app.js:1038-1050`) | Always taken back, so a quick colon written with the pen vanished (`BoardTab.tsx:2259-2263`) | Taken back only when something was edited or a text box opened |
| Drag after an armed hold or right press | 5 / 10 / 16 px (`js/app.js:2461`) | 6 px (right press), 6 / 10 px (hold) (`BoardTab.tsx:2034, 2047`) | 5 / 10 / 16 px |
| Hold menu on something the select tool can drag | 300 ms longer (`js/app.js:2460, 784`) | Only on a lifted picture (`BoardTab.tsx:1902`) | 300 ms longer on any item or handle |
| Turning settles | Near a 15 degree step (within 0.06 rad) it settles; always with Shift (`js/tools.js:1139-1144`) | Only with Shift (`BoardTab.tsx:2114`) | Settles near a step, always with Shift |
| Shift+1 fit | The selection if there is one, else everything; 90 px clear; at most 200%; an empty board goes to 100% in place (`js/app.js:1677-1681`, `js/camera.js:32-34`) | Everything; 40 px; at most 100%; empty went to the origin (`BoardTab.tsx:1236`, `board.ts:427`) | As Workings |
| Undo depth | 200 steps (`js/scene.js:97`) | 100 (`BoardTab.tsx:632`) | 200 |
| A resized box's line | Keeps its weight; only ink scales (`js/scene.js:1149-1165`) | Scaled with the box, so a box made bigger got a heavier line (`board.ts:325-336`) | Shapes, dimensions and angles keep their weight; strokes and text still scale |
| Ctrl+S | Saves now and says "Saved" (`js/app.js:1188`) | Nothing; in a browser tab it opened the browser's Save page | Saves now, says "Saved" |
| Note tool tap | A 190 square centred on the tap; a drag sets its size; then select (`js/tools.js:684-700`) | 160 by 120 with its corner on the tap; a drag did nothing; tool stayed (`BoardTab.tsx:2236`) | As Workings, with the box shown while dragging |
| Note colour | `#ffe58a`, eight colours (`js/app.js:40`, `js/ui.js:84`) | `#fde68a`, six (`BoardTab.tsx:94-96`) | The original's yellow and eight |
| Text tool tap | First line on the tap (`y - size × 0.68`), then select (`js/tools.js:718, 722`) | Box's top on the tap; tool stayed (`BoardTab.tsx:2236`, `2267`) | As Workings, for the tool and for a double-click on bare board |
| Pressure for a pen that reports none, and a finger | 0.35; a finger's own pressure, else 0.6 (mouse 0.55) (`js/app.js:2390-2395`) | 0.5 for a finger; a pen reporting none drew at 0 (`BoardTab.tsx:1002`) | The original's widths. On our scale (its mouse 0.55 is our 0.5) they are 0.307 and 0.546; a finger's real pressure is kept |
| Text tool drag | Sets the width the words wrap to (past 12 units), shown while dragging (`js/tools.js:708-731`) | Always grew with the words (`BoardTab.tsx:2236`) | A dragged text box keeps that width (`w` on a text item: saved, scaled on resize, wrapped in every export) |
| A finger with one finger set to pan | On the selection it takes it: with select, on a handle or a chosen item; with another tool, inside the selection (`js/app.js:661-662, 670-671`) | Always panned (`BoardTab.tsx:1866`) | As Workings |
| Laser | A red trail behind it, 900 ms, 12 px thinning to 2, fading (`js/tools.js:789-805`) | A dot, no trail (`BoardTab.tsx:527-536`) | The trail, on the board and when presenting |

## Checked and already the same

Hold to snap 550 ms and 7 px (`js/tools.js:8-9`); hold for the menu 500 ms (`js/app.js:782`), the ring's 340 / 120 ms
(`js/taps.js:143-144`), menu after 350 ms still (`js/app.js:2462`), hold slop 10 / 6 px (`js/taps.js:142`); picking up a
page 300 ms (`js/tools.js:14`); two-finger tap undo and the held repeat (`js/taps.js:18-22`); palm rule 1 s / 70 px
(`js/app.js:2463-2464`); item reach 8 / 10 / 16 px for the menu (`js/app.js:2453`); zoom 5%-2400% (`js/camera.js:8`); the
wheel (pans; Ctrl zooms at 0.0035 a unit; Shift sideways) (`js/app.js:1058-1066`); Ctrl+= / Ctrl+- / Ctrl+0 1.25, 0.8,
100% about the middle (`js/app.js:1192-1194`); smart guides 6 / 9 / 11 px (`js/guides.js:28`); stencil edge 18 px
(`js/stencils.js:23`); flyouts on a 420 ms hold; duplicate offset 24 (`js/app.js:1283`); pen sizes and default (size 3,
`js/app.js:33`), text size 20, eraser 26; neither app has pan inertia or zoom easing. Keys: every Workings key is
there (`js/app.js:1163-1260`); ours adds arrow-key nudging.

## Changed defaults

Each matches Workings because the user asked for parity. A user of MultiZone may notice them:

- **Select tool:** a press on an item and a drag moves it straight away (it used to draw a selection box).
- **Resizing a box, dimension or angle** keeps its line weight (it used to grow and shrink with it).
- **After placing a text box or a note** the select tool is in hand (the text or note tool used to stay).
- **A note tapped down** is 190 by 190, centred on the tap, in `#ffe58a` (was 160 by 120 from the tap, `#fde68a`). The
  note colours are the original's eight.
- **Text** sits with its first line on the tap, not below it.
- **Shift+1 / Fit** fits the selection when there is one, and zooms up to 200% (was everything, up to 100%).
- **A click with a little wobble** no longer moves an item or adds an undo step.

- **Finger ink** is a little heavier (the original's 0.6 against its mouse's 0.55), and a pen that reports no pressure
  draws at the original's 0.35 instead of at nothing.

### From the 15 Dec hand review (branch `work/w1-review-b`, lands after 0.23.8)

Where the original's way and a better way differ, the better way was taken:

- **The hold menu is short.** A held pen, finger or right button opens eight tools, the colours, five sizes, your pen setups
  and "More…" (rest on it and the full list opens). It is under the hand: hold, slide, let go. A quick right click still
  opens the full menu. The original's calculator and other extras sit one step further away, under "More…".
- **The right button, held still,** opens that menu after 260 ms; a right drag started at once still draws a selection.
- **One finger pans once a pen has been used** on this device (`boardTouch: "auto"`); until then it draws. "Draw" and "pan"
  fix it either way, from the zoom bar or Settings > Boards.
- **Every panel folds away** to a small tab on its edge and stays that way (`boardToolsShown`, `boardStyleShown`,
  `boardTopShown`, `boardBottomShown`); Ctrl+\ clears the board in one press (`boardClear`).
- **The style panel** is centred on the right edge, the tool rail on the left.
- **Fit (Shift+1)** fits into what the rail and the style panel leave open, so nothing lands under them.
- **Controls are 1.25 times larger** on a board at least 1200 by 1100 in a window 3000 px or wider at 100% scaling
  (`boardControlSize`: 0 = this rule, or a fixed size). They do not grow and shrink with the zoom: they are reached for by
  habit. Selection handles follow the same size.
- **The wheel** works over the panels too (a panel that can scroll keeps it). Zoom by wheel notch and by button glides, and a
  flicked finger carries on.
- **The grid** fades between steps as you zoom instead of swapping.
- **Level and upright lines** under 8 px fill whole screen pixels, so they are crisp at every zoom; a line thinner than a
  pixel fades instead of breaking up.
- **The page strip** hides previous, next, move and delete while there is one page.

## Left (small)

- **Laser trail in board units:** done. The trail points and width are in board units (`laserWidth`), so it scales with the zoom as Workings'.
- **Not checked:** a real pen or touch screen (CDP pen and touch only), the native window, WebKit.
