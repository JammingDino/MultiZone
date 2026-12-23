# Panes feel (20 Dec 2026)

The user: the window's panes "feel more like a cool idea than a good implementation", and the gap between them takes
room from the app. This note is what was confusing, what changed, and the numbers. The checks are
`pw/w3-panesfeel.mjs` in the harness (laptop 1067×711 at 150%, 4K at 100%, 4K at the 125% interface size, 390 px),
run against production builds of the commit before this work and of this branch.

## What was confusing

- **The gap.** 6 px between panes and 6 px around the window edge, on top of each pane's own border, so every pane
  sat in a frame of its own.
- **Grabbing a divider.** The grab zone was 10 px. The same for a finger, which is about 10 mm wide. A press just
  beside it went to the pane underneath, and a finger could scroll the chat instead of resizing it.
- **A finger held on a tab.** Pressing, waiting a moment, then dragging (the usual way to pick something up on a
  touch screen) never dragged. The browser's long press cancelled the drag. In the test, 0 of 3 touch tab drags
  landed (onto a tab bar, onto an edge, reordering).
- **Reordering tabs in a narrow pane.** In a narrow pane the picked tab shows its name and the others show only an
  icon. Pressing a tab widened it, but the reorder still used the widths from before the press. Tabs overlapped as
  they slid, and the drop could land one place off or back where it started.
- **Escape.** It cancelled a tab drag but not a divider drag (the divider stayed 60 px off where it started) or a
  chat dragged in from the sidebar.
- **Where a split lands.** A drop onto a pane's edge showed a grey slot with no words, so it looked like a hole, not
  "this opens here". Dropping into a tab bar showed "Add as tab" with an outline.
- **Slivers.** A pane could be dragged down to 80 px wide or 62 px tall, where nothing in it works.
- **Dead zone.** 6 px for every pointer type, and 5 px for drags from the sidebar. A pen or finger tap that wobbled a
  little became a drag.

## What changed

| | Before | After |
|---|---|---|
| Gap between panes, and at the window edge | 6 px | **2 px** (setting: `paneGap`, 0–24, default 2) |
| Share of the panes area that is pane (laptop / 4K) | 95.5% / 98.7% | **98.5% / 99.6%** |
| A chat pane in the test layout, laptop | 567×329 | 573×335 |
| Divider grab zone: mouse | 10 px | 12 px (the line shows after 60 ms, was 150 ms) |
| Divider grab zone: finger / pen | 10 px | **28 / 20 px** (the press goes to the nearest divider) |
| Drop on the line between two panes | ±4 px | ±8 px (the window edge stays 8 px, so it doesn't cover the top tab bars) |
| Smallest pane | 80 × 62 px | **180 × 154 px** at 100%, 225 × 184 at 125% (follows the interface size) |
| Dead zone before a press becomes a drag | 6 px (sidebar 5) | mouse 6, pen 8, finger 10 (sidebar the same) |
| Finger: hold on a tab, then drag | cancelled | drags; holding still opens the tab's menu, as before |
| Escape while dragging a divider / a sidebar chat | ignored | puts it back |
| Reorder in a narrow pane | landed wrong | lands where the pointer is (widths read every move) |
| A drop on a pane's edge | grey slot, no words | accent outline, "Open beside" |

Kept as they were, because they already worked: splits keep their ratios when the window is resized (since 23 Dec all but the side columns, below; checked by
widening the window by 30% and narrowing it back: same ratios to 0.001), double-clicking a divider evens the split,
arrow keys move a focused divider, and the phone layout (390 px) has no tiled panes, so none of this applies there.

### How

- `paneGap` was already a theme setting (`PATCH /api/theme`, Settings → Appearance → Panes). Only the default moved,
  in `src/lib/themes.ts` and `src-tauri/src/theme.rs`. The theme stores only the values someone changed, so anyone who
  never moved the slider gets 2 px, and anyone who did keeps their own value.
- Trellis (the tiles library) is changed at build time by `scripts/trellis-patch.ts`, as before: the smallest pane
  (read from `--mz-pane-min-w/h`, which `Tiles.tsx` sets from `paneMinimums()` and the interface size), the seam drop
  zone, the dead zone for each pointer type, the reorder measuring, Escape on a divider, and the "Open beside" label.
- `Tiles.tsx`: a finger or pen press within reach of a divider is passed to that divider (`nearDivider()`). The tab
  bar takes a finger's touch itself, so the browser's long press can't cancel the drag, and a 500 ms hold opens the
  tab's menu. Escape cancels a drag from the sidebar, and its preview gets the same label.
- `styles.css`: a wider invisible mouse grab on dividers, and the drop slot and label in the accent colour.

## Frame cost while dragging

This is the main-thread work per frame (script, style, layout and paint): from the frame's start to a message posted
in `requestAnimationFrame`. Headless Chromium runs at 60 Hz, so the time between frames doesn't tell you anything; the
work per frame is what has to fit in 4.17 ms at 240 Hz. Production builds. The laptop runs at half CPU speed, close
to the i7-11370H. About 100 frames per drag.

| Drag | Before p50 / p95 (ms) | After p50 / p95 (ms) | Frames over 4.17 ms, before → after |
|---|---|---|---|
| Laptop, mouse: divider | 1.9 / 10.8 | 4.4 / 10.6 | 44 → 53 |
| Laptop, mouse: tab to another pane | 2.3 / 12.4 | 2.5 / 8.8 | 21 → 13 |
| Laptop, mouse: tab onto an edge | 2.7 / 8.8 | 2.8 / 8.4 | 49 → 44 |
| Laptop, mouse: reorder | 1.0 / 10.6 | 0.9 / 9.0 | 10 → 7 |
| Laptop, finger: divider | 1.4 / 14.1 | 1.0 / 13.6 | 34 → 46 |
| Laptop, finger: tab onto an edge | (didn't land) 1.3 / 11.8 | 1.6 / 6.9 | 38 → 55 |
| 4K, mouse: divider | 1.8 / 6.5 | 2.6 / 9.5 | 8 → 13 |
| 4K, mouse: tab onto an edge | 2.9 / 5.8 | 2.1 / 4.1 | 13 → 5 |

What this shows: tab drags got no slower, and their slowest frames (p95) are a little lower. Divider drags are still
the heaviest, and many frames go over the 240 Hz budget. The divider's p50 moves a lot from run to run. A trace shows
why: the resized chat's own scroll handler (`MessageThread` `onScroll`, which re-lays out the visible turns as the
width changes) took anywhere from 0.1 ms to 94 ms over the same drag, depending on where the chat was scrolled to. It
did that on both builds at the same gap. The rest is the browser laying out and painting the chats as they rewrap
(about 1.5 ms layout and 1 ms paint a frame at laptop speed). Making divider drags fit 240 Hz is follow-up work
(freeze a chat's turn layout while a divider moves, or debounce that scroll handler), not something this change did.

## The side columns keep their width (23 Dec, T259)

The user: the sidebar "feels like it is getting cramped, and when you resize windows it is often given lower priority and
ends up shrinking". It had a fifth of the row, so 318 px in a 1600 px window was 198 px in a 1000 px one.

- **The sidebar and the workspace have widths of their own**, `sides` in the layout: `{sidebar, workspace}` in rem, so they
  follow the interface size. A new layout has 18 and 26. The chats, boards and files share the rest as before. Only a drag
  of a side column's own divider, Ctrl+plus / minus, or the API changes a width.
- **When room runs out**, in this order: the workspace gives way once the chats have less than 30 rem, down to a pane's
  smallest (180 px at 100%), though never below the share of that room it was last dragged to; then the chats go to their
  smallest; then the sidebar, down to 15 rem (or narrower, if that's where it was dragged). Below that Trellis draws the
  whole row a little smaller, and from 767 px the phone layout takes over with the sidebar as a drawer. The widths kept
  don't change, so a bigger window has them back.
- **Where:** the rule is `sideRow` in `src/lib/sideWidths.ts`, and `scripts/trellis-patch.ts` makes Trellis lay out every
  row with it (nested ones too), so it holds on each frame of a resize. `Tiles.tsx` hands over the widths in `--mz-sides`.
- **What counts as a side column:** a pane, or a column of panes, with nothing but panels in it. The sidebar in one pane
  with a chat, or above one, is part of that pane and shares as chats do. Two workspace columns share the one width.
- **Dividers:** a double-click on a side column's divider gives its usual width. A divider between two other panes stops
  at a side column instead of pushing it. Ctrl+plus on a chat takes from the other chats, then the workspace, then the sidebar.
- **Over the API:** `GET /api/layout` has `layout.sides`, and `PUT` takes it back changed. `PUT` still takes shares: a
  changed share of a side column in the outermost row becomes its width. `sizes` are the shares a row was last given.
- **Layouts from before** get the width they show, at least 15 rem, and at least the usual 18 if the sidebar still had its
  first fifth or more (a small window had squeezed it, not the user).
- `sideColumns: "share"` (Settings > Appearance > Panes, "Side columns grow and shrink") is the old way.
- **Frames while the window is resized** (production builds, Chromium on the Mac mini, 60 sizes in a row, old and new in turn):

  | Work in a frame | Before | After |
  |---|---|---|
  | Laptop, 1600 to 1000 wide, slowed twice, median (5 runs) | 5.3–5.5 ms | 2.6–3.4 ms |
  | The same, 95 of 100 frames | 6.8–7.1 ms | 5.4–5.8 ms |
  | 4K, 3840 to 2400 wide, median (4 runs) | 3.0–3.1 ms | 2.1 ms |
  | The same, 95 of 100 frames | 3.7–4.1 ms | 2.4–2.5 ms |
  | The same, worst frame | 7.6–9.9 ms | 3.7–7.0 ms |

  The sidebar no longer wraps its rows again at each size (61 widths before, one now).



## Not checked

- Real Windows (WebView2), a real touch screen and a real pen. Touch was emulated through Chromium's touch input.
  There is no pen emulation, so the pen code paths (20 px divider reach, 8 px dead zone) ran in tests only as pointer
  types.
- A 240 Hz display. The numbers above are work per frame, not frames shown.
- Dragging a chat from the sidebar with a finger: the list scrolls instead, as before. That needs its own
  hold-to-pick-up.
- At the 125% interface size, Trellis's tab bar stays 34 px high (it isn't sized in rem). Left to the work on that
  scale.

Screenshots: `scratchpad/panes-feel/` (before-/after- laptop, 4k, 4k-125, phone, and drop-laptop, a tab partway
onto a pane's edge).

## Follow-up (T115, 20 Dec)

The three things left above. Checks: `pw/w3-pperf.mjs` (divider drag frames, only while the divider is held, plus
the 400 ms after letting go), `pw/w3-styletrace.mjs drop`, `pw/w3-heldprobe.mjs`, `pw/w3-sbtouch.mjs` and
`pw/w3-tabbar.mjs` in the harness, on three 32-turn mock chats, production builds of the commit before and after.

**Divider drag.** While a divider is held (Trellis marks its root `data-resizing`), `MessageThread` only keeps the
reader's place, or follows the bottom, and runs its full measuring pass once when the divider is let go. Its scroll
handlers return before reading any layout, which a scroll event did ahead of the frame's own layout. Trellis's
`user-select`, `pointer-events` and `cursor` for a held divider are all inherited, so picking it up and letting it go
restyled every element. One transparent sheet over the panes (`.trellis[data-resizing]::after`, styles.css) now takes
the pointer and shows the cursor instead.

| Work per frame (ms), mouse | Before p50 / p95 | After p50 / p95 | Over 4.17 ms, before → after | Letting go, worst frame |
|---|---|---|---|---|
| Laptop (half speed), chats at the bottom | 6.0 / 10.4 | 5.0 / 10.1 | 63% → 62% | 29-43 → 14-20 |
| Laptop, chats scrolled up | 5.8 / 8.4 | 4.9 / 8.0 | 61% → 59% | 25-37 → 12-23 |
| 4K, chats at the bottom | 3.9 / 4.7 | 3.2 / 4.0 | 24% → 4% | 30-33 → 16-20 |
| 4K, chats scrolled up | 4.0 / 5.1 | 3.4 / 4.2 | 36% → 5% | 37-43 → 13-17 |

Per frame on a long laptop drag, the scroll handlers went from 0.5-0.8 ms to 0.01 and style from 0.9-1.0 to 0.3. The
laptop is still over 4.17 ms on most frames: the rest is the browser re-wrapping both chats' text (about 0.9 ms layout
and 0.6 ms paint a frame at half speed). Only holding the text at its old width until the divider is let go would
remove that; it would look clipped mid-drag, so it was left for the user to decide.

**A finger on a sidebar chat.** The row lets the browser pan only up and down (`touch-pan-y`, not on a phone), so a
sideways move reaches the drag. A rest of 250 ms (under the browser's long press) marks the row held; after that a
`touchmove` listener refuses the browser its scroll, so a move in any direction drags. A swipe up or down before that
scrolls as before.

**Tab bars.** `tabBarMetrics()` (trellisLayout.ts): 34 px and 12 px at 100%; text 12 × size, bar 22 + text (37 px at
125%), at least 44 px under a coarse pointer, where the close and pane-menu buttons also get a 44 px press.
