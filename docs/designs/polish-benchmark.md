# Polish benchmark

The aim: every part of the app should feel finished and like it belongs, not bolted on. This page lists every
surface, a rubric to mark each one, what good apps do better, and the marks round by round.

Pictures live outside the repo (they show test data): `scratchpad/polish/roundN/<surface>--<variant>.png`, with the
same names every round, so a second marker can compare them blind. Variants: `laptop` (1600×1067 at 1.5×), `4k`
(3840×2160 at 1×) and `phone` (390 px, touch), each `dark` and `light`. The harness scripts are `w4p-sweep.mjs`
(every surface) and `w4p-firstrun.sh` (first run, on a fresh profile).

## Surfaces

| # | Surface | How it is shot |
|---|---|---|
| 01 | Home (new chat) | `@home` |
| 02 | Sidebar | a chat's right-click menu; the drawer on the phone |
| 03 | Chat: steps, code, table, maths, guests | the shared chat |
| 04 | Chat: long answer with code and maths | |
| 05 | Chat: tool steps | |
| 06 | Composer: zone menu | **Quick** on home |
| 07 | Composer: slash menu | `/` in a chat |
| 08 | Tabs and panes | two chats side by side and a board tab |
| 09 | First run | a fresh profile |
| 10 | Settings, all 23 pages | `@settings:<page>`, Connections first |
| 11 | Zone editor | Settings → Zones → a zone |
| 12 | Goals | sidebar |
| 13 | Automations | sidebar |
| 14 | Everything (search) | `@everything` |
| 15 | Command palette | Ctrl+K |
| 16 | Projects | `@projects` |
| 17–20 | Boards: bars, pen panel, notebook, export | a board, then **Paper and pen**, **Notebook**, **Export** |
| 21 | The agent's browser pane | `@ws:browser` in a chat |
| 22 | Help | sidebar |
| 23 | Notices | a chat whose answer failed |
| 30 | Guest page | a shared chat's link |

## Rubric

Each criterion is marked 0 to 10. A surface's mark is the mean, rounded to one place.

| Criterion | 0 | 5 | 10 |
|---|---|---|---|
| **Consistency** (spacing, type, icons, radii) | Every part has its own sizes, fonts and icon set | One system mostly, with a few odd sizes, colours or icon weights | One spacing scale, one type ramp, one icon set and weight, one radius family everywhere |
| **Hierarchy** | Everything shouts equally; the eye has nowhere to land | The main action is findable but competes with secondary ones | One clear focus; secondary things recede; headings, labels and help text are distinct steps |
| **States** (empty, loading, error, disabled) | Blank areas, raw errors, buttons that look live but aren't | Most states exist, some are plain text or missing | Every state is designed: a helpful empty state, quiet loading, a clear error with a way out, an obvious disabled look |
| **Motion and feedback** | Jumps, flashes, nothing answers a press | Hover and press answer; some things snap or animate unevenly | Every press answers at once; opening and closing ease the same way everywhere; smooth at 240 and 120 Hz; reduced motion honoured |
| **Keyboard, focus and touch** | No visible focus; targets under 24 px; keyboard dead ends | Focus visible on most things; some small targets | Visible focus everywhere, logical order, Escape closes, targets 32 px+ with a mouse and 44 px+ by touch |
| **Wording** | Long, technical, inconsistent labels | Mostly short; some long or mixed-case labels | Short, plain, sentence case, one word for one thing |
| **Fit** (laptop 1600×1067 @1.5, 4K @1, 390 px) | Cut off, overlapping or scrolling sideways at one size | Works at all three; wasted or cramped space at one | Uses each size well: nothing truncated that matters, nothing lost in empty space |
| **Belongs** | Looks like a different app was pasted in | Mostly matches; one or two parts look bolted on | Indistinguishable from the rest: same surfaces, borders, controls and voice |

## Reference apps, looked at for real

Public pages only, opened in Playwright Chromium, no sign-in (pictures in `scratchpad/polish/refs/`). ChatGPT's page
answered with a "just a moment" check and was skipped, as was Raycast's manual (404).

| App | What it does better, concretely |
|---|---|
| **Linear** (product picture, docs) | Neutral greys rather than blue-tinted ones; borders barely there, separation from a 2–3% lightness step instead. Section headers in sentence case ("Favorites"), not spaced capitals. One icon size (16) and weight in the sidebar. The composer's controls are quiet chips (icon, label, chevron) and the send button is a small neutral circle. Segmented tabs are soft pills. |
| **tldraw** | One compact tool bar, one style panel in a tidy grid; the active tool is a filled accent square; everything else is grey. No more than two floating bars on screen at once. |
| **Excalidraw** | The empty canvas teaches: hand-drawn hints point at the menu, the tools and help, and disappear once you start. |
| **Raycast** | The palette is the product: big input, grouped results with small grey section labels, a footer with the key for the main action. |
| **Things** | Generous whitespace and one accent; every control has the same corner radius and height. |
| **Notion** | Buttons in three clear weights (filled black, tinted, outlined) and nothing else. |
| **Claude** (product page) | Calm: one serif heading, muted body text, small pill buttons; a notice card in the corner with a single close. |
| **Cursor, Zed** | Dense but readable: monospace only where it is code, small grey labels, thin 1 px dividers, no colour unless it means something. |
| **Apple HIG** (Layout) | Touch targets 44 pt; content aligned to one leading edge; grouped controls share a background. |
| **Microsoft Fluent 2** (Layout) | A 4 px spacing ramp; elevation shown by a shadow plus a lighter surface, never by a heavy border; focus as a 2 px ring with an inner gap. |
| **Workings** (docs/COMPETITORS.md, docs/designs/workings-feel-gaps.md) | Board feel: exact handle reach per pointer, a 3 px dead zone, generous hit areas for pen and finger. |

## Marks

(Filled in below, round by round.)
