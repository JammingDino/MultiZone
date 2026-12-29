# Polish benchmark

The aim: every part of the app should feel finished and like it belongs, not bolted on. This page lists every
surface, a rubric to mark each one, what good apps do better, and the marks round by round.

Pictures live outside the repo (they show test data): `scratchpad/polish/roundN/<surface>--<variant>.png`, with the
same names every round, so a second marker can compare them blind. Variants: `laptop` (1600×1067 at 1.5×), `4k`
(3840×2160 at 1×) and `phone` (390 px, touch), each `dark` and `light`. The harness scripts are `w4p-sweep.mjs`
(every surface) and `w4p-firstrun.sh` (first run, on a fresh profile). The test profile has ten chats (one shared with two guests,
one failed), two boards, a paused goal, one project (two chats in it) and one paused automation (round 3 on; before that the seed failed and both showed empty states).

## Surfaces

| # | Surface | How it is shot |
|---|---|---|
| 01 | Home (new chat) | `@home` | `@home` |
| 02 | Sidebar | a chat's right-click menu; the drawer on the phone | a chat's right-click menu; the drawer on the phone |
| 03 | Chat: steps, code, table, maths, guests | the shared chat | the shared chat |
| 04 | Chat: long answer with code and maths | |  |
| 05 | Chat: tool steps | |  |
| 06 | Composer: zone menu | **Quick** on home | **Quick** on home |
| 07 | Composer: slash menu | `/` in a chat | `/` in a chat |
| 08 | Tabs and panes | two chats side by side and a board tab | two chats side by side and a board tab |
| 09 | First run | a fresh profile | a fresh profile |
| 10 | Settings, all 23 pages | `@settings:<page>`, Connections first | `@settings:<page>`, Connections first |
| 11 | Zone editor | Settings → Zones → a zone | Settings → Zones → a zone |
| 12 | Goals | sidebar | sidebar |
| 13 | Automations | sidebar | sidebar |
| 14 | Everything (search) | `@everything` | `@everything` |
| 15 | Command palette | Ctrl+K | Ctrl+K |
| 16 | Projects | `@projects` | `@projects` |
| 17–20 | Boards: bars, pen panel, notebook, export | a board, then **Paper and pen**, **Notebook**, **Export** |
| 21 | The agent's browser pane | `@ws:browser` in a chat | `@ws:browser` in a chat |
| 22 | Help | sidebar | sidebar |
| 23 | Notices | a chat whose answer failed | a chat whose answer failed |
| 30 | Guest page | a shared chat's link | a shared chat's link |
| 40 | Grid: chat card far, middle, close, opened | a board with one chat card; zoomed by wheel to 150, 330 and 600 px wide (phone 110, 240, 350); then clicked into and typed in | same, by touch |
| 41 | Grid: goal frame with steps, and with none | a goal board, fitted | the same, then the goal list by the hop bar |
| 42 | Grid: arrow with its hand-over chip | two chat cards, a note and arrows | same |
| 43 | Grid: review and approval cards | three chats waiting (a tool, a question, a change) | same, then the Needs you list and the approval screen |
| 44 | Grid: self-filling frame, filled and empty | Running now, and a project with no chats | same |
| 45 | Grid: widgets (chat list, needs you, today's spend, goal progress) | one board, fitted and at reading size | hopped to one by one |
| 46 | Grid: window far and opened | the Goals list and the Browser as windows | same |
| 47 | Grid: automation frame and its edit form | a frame of three nodes; Change on a step | the automation list and its Edit form |
| 48 | Grid: Add menu (right-click, pop-up, docked) | right-click, the Add button, the dock button | the Add sheet |
| 49 | Grid on a phone: hop bar | | The Grid opened at 390 px |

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

## Words we use

One word for one thing, in everything a person reads. Setting keys, API names and text sent to models keep their own
names.

| Say | Not |
|---|---|
| this computer, this phone | machine, host, device (unless it can be either), desktop |
| folder | directory, working directory, path |
| message box | composer, input field, prompt box |
| answer | response, reply, turn, generation |
| thinking | reasoning |
| chat | session, conversation (a spoken one is fine), subchat, transcript |
| lead zone, the lead | leader, Response Leader |
| sub-agent; start one | subagent, helper agent; spawn |
| changes; one change | diff; hunk |
| held edits | staged edits, queued edits |
| trim (cut by rule), sum up (by the model), shorten (either) | compact, condense |
| read the folder, passages | index, embed, chunks |
| Default, Ask, Allow | Inherit, Auto |
| MCP server | tool server, connector |
| graphics card | GPU |
| limit, most | cap, max, depth, budget |
| on, off | enabled, disabled |
| delete (gone), remove (still exists elsewhere), sign out (a device) | clear, purge, revoke |

- Sentence case, British spelling (colour, summarise, maximise), no "please".
- A setting's explanation is one line. The rest goes behind "More". Facts about safety, money, privacy or losing work
  stay in view.
- A button says what it does: "Undo these changes", not "Revert turn".
- An error says what happened, then what to do next: "Couldn't …", never "failed" or "could not".
- Renamed a setting? Put its old name in the section's `data-search`, so people who know it still find it.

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

Marked by the worker who made the changes (w4, 17 Dec; round 6 is again the maker's own mark, from its pictures, and unchecked by anyone else; surfaces it did not touch carry round 4's), from the laptop pictures first and the 4K and phone ones for
fit. Each mark is the mean of the eight criteria. A second, blind marking of the same pictures is still to come; trust
it over these where they differ.

| Surface | Round 0 | Round 1 | Round 2 | Round 3 | Round 4 | Round 5 | Round 6 (maker) | Round 7 (maker) | Round 8 (maker) | Round 9 (maker) |
|---|---|---|---|---|---|---|---|---|---|---|
| 01 Home | 6.6 | 6.8 | 6.8 | 6.8 | 6.8 | 6.8 | 6.8 | 6.8 | 6.8 | 6.8 |
| 02 Sidebar | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 | 7.0 |
| 03 Chat (steps, code, maths, guests) | 7.3 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 |
| 04 Chat (long answer) | 7.2 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 | 7.5 |
| 05 Chat (tool steps) | 7.1 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 |
| 06 Composer: zone menu | 6.8 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.4 |
| 07 Composer: slash menu | 6.6 | 6.7 | 6.7 | 6.7 | 6.7 | 6.7 | 6.9 | 7.3 | 7.3 | 7.3 |
| 08 Tabs and panes | 6.3 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 |
| 09 First run | 6.6 | 6.7 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 |
| 10 Settings (23 pages) | 6.5 | 7.2 | 7.3 | 7.6 | 7.7 | 7.7 | 7.7 | 7.7 | 7.7 | 7.7 |
| 11 Zone editor | 6.4 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 |
| 12 Goals | 6.9 | 7.0 | 7.0 | 7.0 | 7.2 | 7.2 | 7.2 | 7.2 | 7.2 | 7.2 |
| 13 Automations | 6.1 | 7.0 | 7.0 | 7.2 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 |
| 14 Everything | 6.8 | 6.9 | 6.9 | 6.9 | 7.2 | 7.2 | 7.2 | 7.2 | 7.2 | 7.2 |
| 15 Command palette | 7.5 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 | 7.6 |
| 16 Projects | 6.0 | 6.7 | 7.1 | 7.1 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 |
| 17 Board | 6.4 | 6.5 | 6.5 | 6.5 | 6.6 | 6.6 | 6.9 | 7.0 | 7.1 | 7.1 |
| 18 Board: paper and pen | 6.4 | 6.5 | 6.5 | 6.7 | 6.9 | 6.9 | 6.9 | 6.9 | 7.1 | 7.1 |
| 19 Board: notebook | 6.4 | 6.5 | 6.5 | 6.8 | 6.8 | 6.8 | 7.0 | 7.2 | 7.2 | 7.2 |
| 20 Board: export | 6.9 | 6.9 | 6.9 | 6.9 | 6.9 | 6.9 | 7.2 | 7.2 | 7.6 | 7.6 |
| 21 Browser pane | 6.0 | 7.0 | 7.0 | 7.0 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 | 7.1 |
| 22 Help | 6.8 | 6.8 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 |
| 23 Notices | 7.1 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 | 7.3 |
| 30 Guest page | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 | 7.4 |
| **Mean** | **6.71** | **7.01** | **7.08** | **7.12** | **7.18** | **7.18** | **7.22** | **7.25** | **7.28** | **7.29** |

## What each round changed

**Round 0 (the app as it was, 0.23.10 work branch).** Lowest: Projects and the browser pane (6.0: a grey sentence for
an empty state, cut tab names), Automations (6.1: no list and no word when there are none; Settings' fixed 980×700 box
cut its rail on a laptop and was tiny on a 4K screen), tabs and panes (6.3: "Thi…", "Ter…" and "»1" in every
sections pane at laptop size). Boards 6.4: two bar sets plus floating panels; on the phone the notebook covers the
tools. Best: the palette (7.5) and the guest page (7.4).

**Round 1 (shared pieces first).**
- Sections behind the selected one show their icon, not a cut name, in any pane under 560 px (was 360): no more
  "Thi…", "Ter…" or "»1" on a laptop.
- Settings, the zone editor, Projects and the other workspace panels grow with the window (clamp 700–1100 px tall,
  980–1440 px wide) instead of a fixed 980×700.
- 35 buttons and badges painted white on the raw accent (2.8:1) now use the shared AA fill.
- The zone library's Install buttons drop their per-zone bright colours: the outlined button Configure uses, and the
  shared filled one for Install team.
- One `EmptyState` (icon, short title, one line) for sections with no chat, the browser pane, an empty folder,
  Projects, MCP and Automations.
- Phone: Quick and Add zones get a row of their own under the composer's buttons, instead of breaking onto two
  lines or lying under the folder button.

**Round 2.**
- First run lists four free services and "4 more free" instead of eight two-line rows; the whole form is on the
  first laptop screen.
- Help is one grouped list with turning chevrons instead of a stack of boxes with + and –, and says so when nothing
  matches.
- Projects with none has a New project button in the middle; "New Project" is "New project", as the sidebar says.
- Secrets and Memory use the same empty state.

**Round 3 (what the blind marker found weakest).**
- One type floor: every label size under 11 px (9, 9.5, 10, 10.5 and 11 px, 670 places) now uses one `text-2xs`
  token of 11 px, so nothing reads as 8 to 9 px on a 1.5x laptop. Print and PDF export keep their own sizes.
- Knowledge is three cards (your files, the embedding model, Everything) with short switch labels; a long folder
  path is cut in the middle, so its start and last folder stay in view, with the whole path on hover and on focus.
- Skill and skill-pack descriptions stop at two lines with More; folder paths there are cut in the middle too.
- Secrets and Live sharing say it in one line, the rest behind More; Phone & remote is one card per subject.
- Phone board: the notebook starts right of the tool rail instead of covering it; Paper and pen, missing from the
  phone's zoom bar, is in the board bar's More row and puts the notebook away. The sweep now reaches Paper and pen,
  Notebook and Export on the phone.
- The seed makes a project and an automation, so both surfaces are shot with content.

**Round 4 (the blind marking's to-do, then the next lowest).**
- Phone board: the tool rail's fold tab sits at the rail's foot, so it no longer covers the "Pressure" row of Paper
  and pen.
- Phone page bar: page names show whole ("Transcript" was cut before its +); when the tabs do run past the bar, that
  end fades instead of cutting a word.
- Settings' side list fits a laptop screen: Phone & remote, API, Usage and Data are in view without scrolling (rows
  28 px, was 34; touch keeps its 40 px).
- Projects opens on the first project on a wide pane, instead of "Pick a project"; the phone keeps the list first.
- Automations' Google section: one line on top, and the drafts option says it in one line with the detail behind More.
- Goals: the goal's kind (code, or research and writing) is the shared segmented choice, so the picked one is plain
  to see (it was two outlined buttons, one in blue text).
- The browser pane's "No browser open" sits in the middle of the pane, as every other empty section does.
- Everything: browsing lists each chat and board once (one chat filled the page with one row per indexed part); a
  search still shows every matching part.

**Round 5 (the blind marking's one worse pair).**
- Phone board: the tool rail's fold tab stays at the pill's right end, outside the scrolling tools, so it is always in
  view (it used to scroll away with the tools and sat low beside the hand tool). It lines up under the zoom bar's own
  fold chevron, and clears "Pressure" in Paper and pen. Same on a laptop (checked at 390 px and 1600x1067 at 1.5x).
- The marking left no other item; what remains is in "Not done" below and waits for decisions (boards' look, home).

**Round 6 (the five weakest surfaces, a fresh look).**
- Export: "What to export" lines up in a 3 + 2 grid instead of five buttons breaking unevenly; Margin reads None, Small,
  Medium, Large (was None, S, M, L); every button, the file name and Cancel are 44 px by touch.
- Board: the "Draw anywhere" hint stays narrow and balanced, so the pen panel and the notebook's fold tab no longer
  cut it; on a touch screen it no longer tells you to right-click. The fold tabs' touch area is 40 px wide (was 28).
- Slash menu: rows are a list of options for a screen reader, with the full description on hover; the sizes of 11.5,
  12.5 and 10 px are 12, 13 and the 11 px floor; icons 14 px like the rest; rows are 44 px by touch.
- Home and the Notebook panel looked right at all three sizes, so they are unchanged (the notebook gains the hint fix).
- Shot with `w4p-sweep.mjs` on a fresh test profile; its chat title for 07 is not in the new seed, so 07 used
  "Explain Fourier series simply". Pictures: `scratchpad/polish/round6/`.

**Round 7 (the blind marking's one worse pair, and the slash menu).**
- Slash menu: descriptions run to two lines instead of one cut line, the menu is wider (up to 36 rem, was 28) and a
  little taller; names may take 40% of a row, not 55%. Seen at laptop, 4K and 390 px.
- Board: with the notebook (or the pen panel) open, the "Draw anywhere" hint was hidden under the panel's fold tab
  ("ring o"). On a mouse screen it is now a narrow four-line block clear of the tab; touch keeps its wide one.
- Phone board: the tool strip's fading end is 32 px (was 18), so the last tool no longer shows as a half icon.
- Looked at the 4K pictures of round 6 for the first time: home, slash, board, notebook and export all fit, but the
  type is small on every one and the 4K slash menu was cut to one narrow line (fixed above). Export on a laptop has a
  large empty block under the page previews; left for the next round.
- Pictures: `scratchpad/polish/round7/` (01, 07, 17, 19, 20 at all six variants).

**Round 8 (the export dialog, then the next-lowest board surface).**
- Export fits its content: the dialog is as wide as the other panels but only as tall as the previews and choices
  need (with a floor of 600 px), so the large empty block under the page previews on a laptop is gone. The 4K size
  keeps its big fixed preview; the phone keeps the full screen.
- Phone board: the Paper and pen panel was pushed 12 px off the left edge (its corner cut) because the board's
  box could scroll sideways when the panel opened; the box now clips and cannot scroll. Its buttons are 44 px tall
  by touch (colour swatches 36 px).
- Looked at but left: the board's panel headings (BEHAVIOUR, PEN SETUPS) are spaced capitals, as the sidebar's
  and about 40 other files' are. Sentence case is what Linear does; changing one place would split the app, so it is
  a whole-app choice (see the question below).
- Pictures: `scratchpad/polish/round8/` (01, 07, 17, 18, 19, 20 at all six variants; same seed profile as round 7).
- Maker's marks: Export 7.2 to 7.6 (fit, empty state gone), Board 7.0 to 7.1, Paper and pen 6.9 to 7.1,
  Notebook 7.2 (shared clip fix only, unchanged). Unchecked by anyone else.

**Round 9 (blind marking of rounds 7 and 8, then the zone menu and the pane menu).**
- Blind marking, rounds 7 and 8 against round 6 (38 pairs, random sides, a Sonnet marker given only the rubric): round 8
  newer better in 6 of 30, older in 0, the same in 24, mean 7.16 to 7.26; round 7 newer better in 2 of 8 laptop pairs,
  older 0, mean 7.33 to 7.38. No pair got worse. Most "same" pairs are home, where only the test data differs.
- Zone menu (composer): Quick, Smart and Multizone sit in the same 20 px icon tile as the zones, so every name starts
  on one line; the greyed Multizone row says "Needs a Response Leader zone" (was "No Response Leader zone yet"); New
  zone... lines up with the rest.
- Pane menu (the ... on a pane): "Move New chat to" and "Close New chat" are "Move tab to" and "Close tab".
- Maker's marks: zone menu 7.1 to 7.4. Pictures: `scratchpad/polish/round9/` (before/ and after/; zone menu at
  laptop dark and light, 4K, phone; pane menu at laptop and 4K).
- Not done: settings pages, empty states and dialogs were not re-shot or changed this round; the phone's pane menu was not shot.

**Round 10 (settings pages, empty states, dialogs, the pane menu at 390 px).**
- Looked at all 23 settings pages at laptop, 4K and 390 px: only Saved runs and Schedules had no empty state (a blank
  page under the buttons), and Providers had a dashed grey sentence. All three now use the shared `EmptyState`.
- Empty chat list ("No chats yet"), the sidebar's no-match line and the palette's "Nothing matches" use `EmptyState`
  too (icon, title, "Try another word."). The sidebar's tag-filter empty line is the same.
- Delete confirmations: buttons 44 px by touch and a visible focus ring (they were 28 px, no ring, on every device).
- The no-boards hint in the sidebar is 44 px tall by touch.
- Pane menu at 390 px: it fits (rows 40 px+, nothing cut); left as is. Rename is inline in the list, not a dialog;
  the zone editor looked right at all three sizes and is unchanged.
- Maker's marks (unchecked by anyone else): Sidebar 7.0 to 7.1, Command palette 7.6 to 7.7, Settings 7.7 to 7.8,
  Automations unchanged. Pictures: `scratchpad/polish/round10/` (before/ and after/; 31 search, 32 palette,
  33 confirm, 34 empty chats, 35 pane menu, 36 zone editor; settings 02, 10, 12). 4K "before" exists for settings only.
- Not done: sentence-case headings and the 4K type size (both wait for the user); light theme not shot; the empty
  chat list was shot by emptying the lists in the browser, not on a fresh profile; no blind marking.

**Round 11 (blind marking of rounds 9 and 10, then the light theme).**
- Blind marking, rounds 9 and 10 against their "before" pictures (28 pairs, random sides, a Sonnet marker with Read and
  Write only, given the rubric): newer better in 13, older in 0, the same in 15; mean 7.22 to 7.48.
- Light theme shot on 13 surfaces (home, two chats with a long answer, code and a table, sidebar hover, settings
  Appearance, Chat, Providers and Zones, board, zone menu, pane menu, palette, delete dialog, slash menu) at laptop, 4K and
  phone. A text-contrast probe over 12 pages in light found two real faults: code token colours (strings 3.2:1,
  properties 3.7:1, functions 4.05:1) and the off switch, whose track was the panel border colour (about 1.3:1 on white).
  Both fixed: darker token colours on light (`codeTokens.css`), and the off track uses the stronger border colour.
- Looked at but left: light borders (`#d8dde4` on white, about 1.35:1) are soft on pills and cards; darkening
  them changes the whole light theme, so it waits for a look by the user. The probe's other hits were the dimmed
  backdrop behind dialogs and a mirrored element, not real text.
- Maker's marks (unchecked by anyone else): Settings (light) 7.8 to 7.9, Chat with code (light) 7.2 to 7.4.
- Pictures: `scratchpad/polish/round11/` (before/ all surfaces; after/ chat, long chat, settings Chat at laptop and
  phone). Not done: 4K after pictures, sentence-case headings, 4K type size.

**Round 12 (Goals pages, notebook bench, calendar automations).**
- Copy template was broken from a browser or phone (the call wrapped its body, the server answered 400, nothing showed). Fixed in the route mapping, with a test. The Goals StartBox arrow keys were clicked through and work (focus and selection move together, wrapping at both ends).
- Goals: "This week" has its title on the left and the arrows (44 px by touch) on the right, text on one edge; template names show "..." for a blank, not `{{thing}}`; the list and the blanks sit in tinted groups, blanks have capitalised labels ("Thing", "Fill in the thing"); the estimate and cap warning share one note with a warning icon (also on a goal's page); Start goal is the one filled button; inputs, folder chips, rating buttons and "All goals" are 44 px by touch.
- Notebook: live words sit in a solid panel with a "Live" tag (was dashed); bench buttons and inputs are 44 px by touch.
- Automations: the calendar-link field says what the link does; row icons and inputs are 44 px by touch.
- Maker's marks (unchecked): Goals 7.2 to 7.5, Board: notebook 7.2 to 7.3, Automations 7.4 to 7.5. The Grid was looked at (laptop, 4K, phone) and left: its cards and goal frame are fine; the pen panel opening over it is the board's own default.
- Pictures: `scratchpad/polish/round12/` (before/ and after/). Not done: light theme, blank-free templates at 4K not re-marked, no blind marking, notebook recording state not shot (no microphone), ICS import not run against a real link.

**Round 13 (the three app-wide changes the user okayed on 20 Dec).**
- Big screens: on a screen 2560 px or wider at 1x the interface starts at 125% (the existing Settings → Appearance "Interface" size, 20 px instead of 16). It is only the default: a saved choice wins, and it is the same `uiFontSize` setting over the API. (Since T179 the size follows the screen instead: `src/lib/uiScale.ts`.)
- Sentence case: spaced capitals (CSS `uppercase` plus wide tracking) removed from 40 files (sidebar Projects/Boards/Chats, palette groups, settings, zone library, Goals, step blocks, help, and more); "Keyboard Shortcuts" and "See Usage" are now sentence case. Left alone: the file-type chip on a saved file, product and zone names, anything API or test related.
- Light borders: `#d8dde4` to `#bcc3cd` (1.37:1 to 1.78:1 on white); the strong border `#b8bfc9` to `#a0a8b4` (1.85 to 2.3). Also in the agent-facing theme colours, charts and exports. Not taken to 3:1 for plain inputs: that would make every light card heavy.
- Blind marking, before against after (38 pairs: all laptop, 4K and phone for home, sidebar, settings, palette, Goals; dark and light; random sides, Sonnet marker, Read and Write only, rubric only): **new 7.26, old 7.03**; new better in 22, old in 0, the same in 16 (pairs that look alike apart from test data). Marker's reasons: sentence-case section labels, and a calmer light theme.
- Pictures: `scratchpad/polish/round13/` (before/ and after/, 60 each), marks in `blind13-marks.md`. Not done: Windows and a real 4K screen (the 4K check is a 3840 px viewport at 1x), the 125% default not checked against a saved value on an upgraded profile beyond the unit logic, other themes' (Daylight, Paper) borders untouched.

**Round 20 (the workspace Context, Study and Review panels).** None had been looked at in any round.
- Context panel: by touch the "Rolling limit" box, its number box, the two Compact cards, the expandable breakdown rows, the team bars and "View the exact request..." are 44 px tall. Every drop-down in the app is now 44 px by touch (the global floor was 36 px).
- Study and Review panels with nothing to show: a bare grey sentence became the app's usual empty state (icon, title, one line saying what to do). Study's now says what the panel is for.
- Maker's marks (own, not blind): Context panel on a phone 7.0 to 7.4, Study panel empty 5.8 to 7.0, Review panel empty 5.8 to 7.0.
- Pictures: `scratchpad/polish/round20/` (before/ and after/; laptop, 4K and phone, dark). Not done: light theme, a study project with real notes, the approval queue, update prompt and What's New (not reached), Windows, a real finger. On a phone the Workspace drawer has no Study or Review tab in its short rail, so those two were shot at laptop and 4K only.

**Round 22 (the approval queue, update prompt, What's new, and a touch check of drop-downs).** Round 20's leftover risk: drop-downs are 44 px by touch, so rows with several of them could crowd.
- Approval queue (the bar over the window): by touch the Deny and Approve buttons, "Read it" and the expand arrow are 44 px squares (they were about 30); the buttons and rows have rounder corners like the rest of the app, "Read it" is medium weight, and the expanded rows have more room between them.
- Update prompt: by touch every footer button is 44 px tall. On a phone the three buttons were squeezed in one row ("Download & install" broke onto two lines, "Skip this version" too); they now stack full width, Download first.
- What's new: "Try it" buttons, "Try the new things" and "Got it" are 44 px by touch (the first two used padding that left them about 36); the Try it list has more space between rows.
- Touch check of drop-downs (laptop and phone, Chat, Dictation, Knowledge, Data pages): all the pages with a drop-down in a row of its own were fine. One was crowded: Settings, Data, Import chats, where the Zone and Project drop-downs sat tight against their labels and the next row. They now have a wider gap, a minimum width and more room before "Choose a file...".
- Maker's marks (own, not blind): approval queue on a phone 6.6 to 7.2, update prompt on a phone 6.0 to 7.2, What's new on a phone 6.8 to 7.2, Data page Import chats on a phone 6.4 to 7.0. Laptop and 4K unchanged to the eye (mouse sizes did not change).
- Pictures: `scratchpad/polish/round22/` (before/ and after/; laptop, 4K and phone, dark and light). The update prompt and What's new were shot from a scratch page with the updater stubbed (the real one needs the Tauri window); the approval queue from the real app with the queue answered by a fake list. Not done or checked: a real updater download, Windows, a real finger, marks by a blind marker, the light-theme settings pages were shot but only dark was looked at.

**Blind marking of rounds 12-17 against round 11 (16 light-theme pairs).** Round 11 pictures against the newest matching shot (home, Settings Appearance, Chat, Providers and the palette at laptop, 4K and phone; zones list at laptop). Random sides, a Sonnet marker with Read and Write only, rubric only: newer better in 12, older in 0, the same in 4 (phone pairs that look alike apart from test data); mean 6.60 to 6.89. Every gain is the sentence-case labels from round 13 (and roomier zone cards, round 16); no surface got worse. Rounds 12, 14, 15 and 17 have no round-11 picture to pair with, so they are not covered. Marks in `blind14-marks.md`.

**Blind marking of rounds 18-19 against their before pictures (27 light-theme pairs).** Files panel (empty, tree), MCP tab (empty, list), MCP edit form, add (http, stdio) and catalog Install form, each at laptop, 4K and phone, before against after. Random sides, a Sonnet marker with Read and Write only, rubric only: newer better in 13, older in 3, the same in 11 (mostly 4K and phone pairs that look alike); mean 6.53 to 6.74 (round 18: 6.44 to 6.72, round 19: 6.59 to 6.75). Gains: finger-sized path-bar icons and empty-state buttons on phone, a button-style Done on the edit form, and an Address label on the Install form at laptop. Worse: at laptop the MCP list and the catalog, and at 4K the edit form, the older version was marked roomier (the new rows and buttons read denser). Also the Address label above the Install URL field shows at laptop but not on phone, a size inconsistency. The next round should loosen laptop and 4K spacing on the MCP list, catalog and edit form, and show the Address label at every size. Marks in `blind15-marks.md`.

**Round 21 (laptop/4K breathing room).** From the blind marks above: touch-pointer cards in the MCP list and catalog get 16 px padding and wider gaps between cards and buttons; both forms get 16 px between fields; the edit form's footnote returns. The Address/Command label was already shown at every size (the marker's phone complaint was about the old picture). Own marks, before to after: MCP list laptop 6.8 to 7.2, catalog laptop 6.8 to 7.2, edit 4K 6.6 to 7.0, Install phone 6.9 to 7.0. Pictures in `round21/`.

**Blind marking of rounds 20-22 against their before pictures (40 pairs, dark and light).** Round 20 (Context, Study, Review; dark only; laptop and phone, 5 pairs), round 21 (MCP list, catalog, edit, Install; laptop dark and light, phone dark, 12 pairs), round 22 (approval bar, settings pages, update prompt, What's new; laptop dark and light, phone dark, 23 pairs). Four 4K pairs were left out for the pair limit, and pairs identical in both pictures were skipped. Random sides, a Sonnet marker with Read and Write only, rubric only: newer better in 17, older in 6, the same in 17; mean 6.82 to 7.05 (round 20: 6.48 to 7.12, 2 newer, 2 older, 1 same; round 21: 6.77 to 7.08, 10 newer, 2 older; round 22: 6.92 to 7.02, 5 newer, 2 older, 16 same, since most settings pages changed only slightly). Gains: a designed "Nothing to review" empty state on Review, roomier MCP edit, catalog and Install forms, and full-width Download, Later and Skip buttons on the phone update prompt. Worse: the Study empty state is still one plain line where the old one had a designed "Not in a study project" state, the Context panel is slightly less roomy at laptop and phone, the MCP list at laptop (dark and light) was marked roomier before round 21, and the approval rows and welcome card at laptop light read more compact (smaller touch buttons). The next round should give Study the same empty state as Review, put the MCP list and approval-row spacing and button size back to the older roomy values, and recheck Context spacing. Marks are overall means, not per criterion. Marks in `blind16-marks.md`.

**Round 23 (the to-do from the blind marks of rounds 20-22).** Study's empty state was not worse: in the marks, pair03 had A (new) as the designed one and better, so the earlier summary read it backwards. It keeps the shared EmptyState (icon, title "Not in a study project", one-line hint). The real fixes are roominess by touch, with the 44 px targets kept: the Context panel's section, bar and row gaps; the MCP list cards (padding 20 px, bigger gaps between cards and buttons, the approval box); the approval bar and rows (padding, gap between Deny and Approve, larger "Read it") and the What's new card (row spacing, wider buttons). On a phone the approval row's countdown has its own line, so "left" is no longer cut. Own marks (not blind): Context laptop 7.0 to 7.3, MCP list laptop 6.9 to 7.2, approval rows phone 6.8 to 7.2, What's new laptop 6.9 to 7.1. Pictures in the scratchpad polish/round23.

**Blind marking of round 23 against its before pictures (25 pairs, dark and light).** Context, MCP list, approval bar with 1 and 3 rows, What's new, at laptop, phone and 4K. Five 4K pairs identical in both pictures were skipped. Random sides, a Sonnet marker with Read and Write only, rubric only: newer better in 6, older in 2, the same in 17; mean 7.20 to 7.26. Gains: What's new on phone (roomier text, bigger "Got it" button, both themes) and at laptop dark, the approval bar on phone light (larger heading and buttons), the 3-row approval list at laptop light, and the MCP list at laptop light. Worse: the MCP list at laptop dark and What's new at laptop light were marked better in the older picture; the same screen in the other theme went the other way, so these two look like marker noise, not a real fall. Context did not move at all (all four pairs the same, 7.2). Next round: give Context a visible change in spacing (it is still the tightest panel), check that the MCP list and What's new at laptop give the same roomy look in dark and light, and keep the approval row's command on its own line at laptop. Marks are overall means, not per criterion; one marker, one pass.

Round 24 (update prompt during a download, Study with notes). The download state was the weakest part of the update prompt: a 4 px bar, 12 px grey text with the percent buried in it, and an error line in muted grey. Now the bar is 8 px and round with a role=progressbar, the label and a bold percent sit on one row, the message is full-contrast text, and on a phone the "Installing" line is centred. The Study panel (decks, quizzes, sheets, scratchpad) had 11 px icon buttons and 30 px rows by touch: now rows, Open and Delete/Keep, Review now, Add sources, the link field and the "From the sources" chips are 44 px by touch, with wider gaps and 12 px section headings. Mouse layout is unchanged. Own marks (not blind): update prompt downloading, phone 6.6 to 7.2; Study with notes, phone 6.4 to 7.1, laptop 6.9 to 7.1. Pictures in the scratchpad polish/round24 (the 4k-light before set was taken after the edit, so it is not a true before). Not checked: Windows, a real finger, a real download, a Study project with indexed sources listed.

**Round 26 (surfaces no round had covered: failed-answer notice, guest join page, tool steps).** Notice: the hint under the red headline is 13 px (was 12); by touch the Dismiss X and Show details are 44 px targets (the X was about 21 px), Show details lined up with the text. Guest join page (a shared chat's link): icon tiles 44 px (were 40), name and code boxes at least 44 px, Join 48 px; same at laptop and 4K. Tool steps (collapsed, open, a failed step) looked right at laptop, 4K and phone and are unchanged. Maker's marks (own, not blind): Notices on a phone 7.3 to 7.5, Guest page on a phone 7.4 to 7.6, tool steps 7.4 unchanged. Pictures: `scratchpad/polish/round26/` (before/ and after/; laptop, 4K, phone, dark and light). Not done: the Retry button on this card shows only for causes that offer one (this empty-response cause offers none); Windows, a real finger, no blind marking; guest chat after joining not shot.

## Question for the user

**The type is small on a 4K screen at 100%.** Everything is drawn at the same size as on a laptop at 150%, so on a
4K desktop it all reads small. I did not change the default. Options:

- **A. Scale by screen.** On a screen 2560 px wide or more (and 1x), start at 125%; the user can set it back in
  Settings → Appearance. Fixes 4K with no action; a first run on a big monitor looks different from a laptop's.
- **B. Ask once.** On the first run (and once after this update) show "Make everything bigger?" with 100%, 125%,
  150% and a live preview. No surprise; one more step, and existing users only see it if they are on a big screen.
- **C. Leave it.** Keep 100%, and mention the scale setting in Help and in the 4K release note. Nothing changes;
  4K stays small until someone finds the setting.

Recommendation: **A**, with a quiet "Text size" note in the next release notes, because a big-screen user who does
nothing gets the right size and anyone who disliked it has the one setting to undo it. B is the fallback if A feels
presumptuous.

## Not done, and why

- **Round 3 marks** are the worker's own, from the laptop pictures of what changed and the phone board ones; the
  rest carry round 2's mark. The type floor is not counted anywhere. A blind re-mark should check them.
- **Round 4 marks** are the worker's own again, for the surfaces that changed; the rest carry round 3's. A blind
  re-mark should check them.
- **Boards (6.5)** gain least: their look waits for Q1. On the phone the notebook panel covers the tool rail; it
  should become a bottom sheet once the direction is chosen. The sweep cannot reach Paper and pen, Notebook or Export
  on the phone (they sit behind the board's ⋯ menu), so those phone pictures show the plain board.
- **Home (6.8)** waits for Q8–Q10; only the phone composer row changed.
- **The slash menu (6.7)** keeps its gradient on the selected row: it follows the message bubble style on purpose.
- **4K at 100%**: everything is small, not only the panels. A larger default scale on big screens is a behaviour
  change, left for a decision (options in "Question for the user").
- **Sentence-case section headings** across the app (sidebar, board panels): a whole-app change, not started.
- **Motion** was marked from code and stills only (Chromium at 60 Hz); not measured at 120 or 240 Hz here.

## Marked blind

Round 0 against round 2, by an agent that didn't make the changes and wasn't told which side was which: 56 pairs (every laptop dark view, ten phone views), on the six criteria a still picture shows. **Mean 6.18 → 6.92.** The new side was better in 48 pairs, the old in 1, and 7 looked the same. Still weak on either side: the Knowledge tab (a long path runs over, many switches without grouping), Skills (long descriptions), walls of help text in Secrets and Phone & remote, and label type about 8 to 9 px at laptop scale.

Round 2 against round 3, marked blind the same way (57 pairs): **7.06 and 7.08**, so level overall; most pairs differ only in test data. Where they differ, round 3 is better in 9 of 10 (Skills, Secrets, Knowledge on the laptop and the phone, the phone's notebook). The one worse: on a phone, the tool rail's fold tab now sits over the "Pressure" row of Paper and pen. No text was cut off by the 11 px floor. **Next round, from this marking:** that fold tab; the phone's page bar cuts "Transcript" before its +; Phone & remote is half cut at the bottom of Settings' side list on the laptop; the Projects page says "Pick a project" when one exists; Automations' Google section is still a wall of text. Round 4 did all five.

### Round 4 against round 3, marked blind (18 Dec)

57 pairs, sides in random order, marked by a fresh agent from the pictures and the rubric only. Round 4 7.57, round 3 7.49. Round 4 better in 25, round 3 in 4, the same in 28.

- Better: the Settings side list fits a laptop (most of the 25), the shorter Gmail drafts line, Goals' kind as the shared segmented choice.
- Worse: on the phone board, the tool rail's fold tab now sits low beside the hand tool and looks out of place (3 pairs). It moved there to clear "Pressure"; the next round finds it a place that is clear of both.

### Rounds 5 and 6 against round 4, marked blind (19 Dec)

30 pairs (the surfaces round 5 and 6 changed: home, slash menu, board, notebook, export; laptop, 4K and phone, dark and
light), sides in random order, a fresh Sonnet marker given only the rubric and the pair sheets. **Newer 7.03, older
6.76.** Newer better in 20, older in 2, the same in 8.

- Better: the full margin words in Export (6 of 6), the roomier slash rows by touch (2), the board's new look and
  its dock (6). Home's 6 wins are mostly test data, since the two seeds differ (a "Carry on" list on one side).
- Worse (2): the notebook open on a laptop, where the fold tab covers the end of the "Draw anywhere" hint. Round 7 fixes it.
- Also named: the phone board's half-drawn last tool (fixed in round 7), the empty block under Export's previews on a
  laptop, tiny type at 4K, slash rows cut off at the foot of the list.

**Round 25 (the to-do from the blind marks of round 23).** Cause of Context not moving: round 23 put every gap under `coarse:`, which a laptop mouse does not match, so laptop pictures were unchanged. Now the gains are in the base classes (coarse keeps its larger values). Context: section gap 12 to 20 px, bar and row gaps up (gap-2, rows 6 px). MCP list: card padding 16 px, card gap 16 px, wider button gap, roomier approval box (padding 12 px). What's new: Try it rows 16 px apart, Try it and Got it buttons wider with 13 px text, footer padding up. Both themes use the same classes, so dark and light get the same room. Approval row: unchanged, the command already sits on its own line at laptop (summary line, then the countdown line). Own marks (not blind): Context laptop 7.2 to 7.5, MCP list laptop 7.2 to 7.4 (dark and light), What's new laptop 7.1 to 7.4. Phone pictures are unchanged (touch values kept). Pictures in the scratchpad polish/round25.

**Blind marking of rounds 24 and 25 against their before pictures (48 pairs, dark and light).** Round 24 (update prompt: available, progress, ready, error, indeterminate; Study with notes; laptop, 4K, phone): 26 pairs. Eight identical pairs were skipped, plus the two non-identical 4K-light "before" pictures, which were taken after the edit. Round 25 (Context, MCP list, What's new, approval bar with 1 and 3 rows): 22 pairs; eight phone pairs were identical and skipped (the touch values were kept). Random sides, a Sonnet marker with Read and Write only, rubric only. Round 24: newer better in 9, older in 0, the same in 17; mean 7.29 to 7.44. Round 25: newer better in 4, older in 0, the same in 18; mean 7.29 to 7.36. Gains: Study with notes is roomier with bigger targets at laptop and phone; the update progress bar has a bold, right-aligned percent in every size; Context is roomier at laptop and phone. Nothing was marked worse. Most round 25 pairs (MCP list, What's new, approvals) were marked the same, so the laptop spacing gain there is too small to see. To-do for round 26 (the older picture did nothing better): make the MCP list, What's new and approval changes at laptop larger than a spacing nudge, so they show in a blind mark; give the update states other than progress (available, ready, error, indeterminate) a visible change; mark Context again. Marks are overall means, not per criterion; one marker, one pass. Marks in `blind24-marks.md`.

**Round 27 (the to-do from the blind marks of rounds 24 and 25).** Rounds 24 and 25 were mostly marked the same, so spacing nudges do not show. This round changes hierarchy and look. Update prompt: a 40 px icon tile (accent for available and downloading, green for installed, amber for failed) beside a 15 px bold headline and a muted line with the version you have; failures show their reason in an amber box under "The update didn't finish" with the title "Update problem"; the download label is plain ("Downloading", "Starting the download..."). MCP list: 16 px headings, 13 px description, commands in a dark code box under the server name, filled Approve buttons (the same as the rest of the app), rounded-lg cards and buttons, all in base classes. What's new: notes at 14 px, Try it rows as bordered cards with a 14 px bold title and an accent-outline button. Own marks (not blind): update available laptop 7.0 to 7.6, error 6.9 to 7.6, ready 7.0 to 7.5, MCP list laptop 7.4 to 7.7, What's new laptop 7.4 to 7.6. Pictures in the scratchpad polish/round27. Not done: blind marking; the Try it cards were not seen (the version in the mock has no Try it list); approval bar rows were not changed.

**Blind marking of rounds 26 and 27 against their before pictures (65 pairs, dark and light; laptop, 4K, phone 390).** Round 26 (failed-answer notice, guest join page, tool steps): 22 pairs; 2 identical pairs skipped (steps2 phone). Round 27 (update prompt states, MCP list, What's new, approval with 1 and 3 rows): 43 pairs; 11 identical pairs skipped (all approval pairs except 1 laptop-light, which is in the 43). The update-error picture was taken before the title became "Update problem"; it was marked as is. Random sides, one Sonnet marker per round with Read and Write only, rubric only. Round 26: newer better in 6, older in 0, the same in 16; mean 7.35 to 7.44. Round 27: newer better in 41, older in 1, the same in 1; mean 6.86 to 7.45. Gains: guest join page has a roomier icon grid and bigger targets in all sizes; every update state (available, ready, error, indeterminate, progress), MCP list and What's new were marked clearly better at all sizes. Not seen by the marker: the failed-answer notice and the tool steps (all 16 pairs the same). The approval row laptop-light pair was the same. To-do (what the older picture did better): one pair, update indeterminate at phone, dark (older 7.5, newer 6.7): the older picture said "Downloading" with an icon, the newer lost it; other update states at phone were marked better, so restore the word and icon there. Also: make the failed-answer notice and tool steps change enough to show in a blind mark (or accept they were already right). Marks are overall means, not per criterion; one marker per round, one pass. Marks in `blind26-marks.md` and `blind27-marks.md`.

**Round 28 (hierarchy again, on the surfaces blind marks still called same).** Same recipe as round 27: failed-answer cards (model down, unsent, usage limit, interrupted, going in circles, error) get a 36 px icon tile, a 15 px bold headline, a 13 px muted line and the filled primary button for Retry, Resume, Continue and Send now (Retry still calls resumeRun); the approval bar (`ApprovalQueue`) gets an icon tile, a bold headline with the countdown under it, filled Approve and a plain Deny, and its expanded rows put the command in a code box on its own line with the countdown below; the Context panel's sections become cards with 13 px bold headings, and its empty state gets a tile and a headline. Fix of the round 27 loss: the no-length download shows a spinner and the word Downloading again. Own marks (not blind): failed-answer card 6.9 to 7.5, approval bar 6.8 to 7.6, Context panel 6.9 to 7.4, update no-length phone dark 6.8 to 7.4. Pictures in scratchpad polish/round28. Needs a blind round to confirm.

**Round 29 (hierarchy on the in-chat approval card, tool steps and the fallback notice).** Tool approval card (ChatPanel): shield tile, 15 px bold "Allow <tool>?", 13 px muted line, filled Approve, rounder buttons, 44 px by touch. Activity rail: boxed bar with tile and count chip; step cards: tile with the tool icon, bold name, "Step N" under it. Fallback notice: card with tile, headline and reason; its buttons stay together and wrap on a phone. Own marks (not blind): approval card 6.8 to 7.5, tool steps 7.4 to 7.7, fallback notice 6.5 to 7.3. Pictures in scratchpad polish/round29 (before/ and after/). Needs a blind round.

**Round 30 (update download, file-diff approval, unsent card; interrupted and limit cards shot).** Update prompt while downloading: the progress part is a boxed card, a 20 px bold percent, a blue spinner, a 10 px bar. File-diff approval card (ChatPanel): "Show raw arguments" moves to the button row (right end, 44 px by touch) at every size instead of a loose link above it; the Rule for / Always allow / Never allow part is a bordered box with 13 px text instead of a thin rule with 11 px text. Unsent card: the held message sits in a bordered 13 px box, the hint is 13 px. The interrupted (crash and stopped) and usage-limit cards were shot for the first time (state set through the store; laptop, 4K, phone, dark, light) and looked right, so they are unchanged. Own marks (not blind): update downloading phone 7.2 to 7.5, diff approval laptop 7.0 to 7.4, diff approval phone 6.9 to 7.3, unsent card laptop 7.2 to 7.4. Pictures in scratchpad polish/round30 (before/ and after/). Not done: blind marking; Windows; a real finger; a few after pictures of the update prompt on phone show a leftover approval banner behind it (pending approval from the diff chat); the diff approval's top bar (ApprovalQueue) unchanged.

**Round 31 (The Grid: every surface joins the benchmark; w4, 22 Dec, maker's own marks, not blind).** One mock board per surface (`GS ...`, built by `w4g-build.mjs`), pictures taken once the surface's content was there, at laptop 1600x1067 at 1.5x, 4K at 1x and 390x844 with touch, dark and light; the html class was `shadows dark` or `shadows light` in every picture. Laptop and phone were looked at side by side for the surfaces below; the light and 4K pictures were looked at for a few (card close, goal, review near, widgets near, automation) and checked by the script for the rest, so a fault seen only there may be missed. Pictures: `scratchpad/polish/grid-round31/` (r1 before, r2 after).
- How long content took: a chat card, goal, widget, window and automation had their content 190 to 370 ms after opening the board (60 ms for the card when the board had been opened before). A goal list opened 40 ms after the hop; a widget at reading size was readable 240 to 430 ms after a hop, except the goal-progress widget, which stayed an empty box for over 6 s in one of four phone runs (known cause: cards are laid out only after the glide stops; here it lasted far longer than a second, so the queued fix should not assume one second).
- Fixed: on a phone the Add sheet's second lines, section names and hint are 12 px (were 11); the hop bar's "1 of 4" is 12 px; the small second lines of cards, widgets and lists (11.5 and 10.5 px) are 12 px by touch; the Add menu says "Chat list" and "Goal progress", as the hop bar and the widgets do (it said "Chats list" and "A goal's progress").
- Faults left, in w3's files (not edited): (1) `chatCards.ts` `drawGoal` and `drawAuto`: the goal and automation title use `Math.max(11, ...)`, so far out they are 11 px; raise the floor to 12. (2) `chatCards.ts` review stubs (`NEEDS_MIN` in `gridCards.ts`): far out, each card gets a minimum-size stub beside it, so on a board whose cards are 600 units apart they overlap each other and the card under them ("Tidy the logs" twice, "Write the n...", "Pick a colo"); fix by letting `reviewPlaces` stack stubs that would touch, or by drawing one "3 need you" chip when they would. (3) On The Grid the goal items' review cards land on the Needs you widget (`reviewPlaces` puts them left of the item, where the widget column is); fix by placing a stub only where no other item is. (4) Review stubs and cards say "Ready for yo...", "A question f..." with no way to read the rest until you zoom in; the tap target brings them up, but the text could keep two lines at the minimum size. (5) Chat cards' state chips are 10 to 10.5 px (`.mz-gc-chip` is set in `chatCards.ts`).
- Faults seen, not mine and not changed: the approval bar at the top takes about 150 px of a 844 px phone while a tool waits (w1's `ApprovalQueue.tsx`); the question screen's text box is 40 px tall (`ChatPanel.tsx`); a code block's "copy" button on a phone is 59x40 (`Markdown.tsx`); the board's style panel ("Select: pick something to style it") sits over the right edge of every board, including cards and widgets, by default; the board's own buttons (zoom, tools, pages) are 40 px, not 44, by touch. Each is a board-wide choice, not The Grid's.
- Seen and not understood: tapping a card on the phone while zoomed in left it scrolled off the left edge (the picture of "arrow chip" on the phone); the docked Add panel looked the same as the pop-up in my picture on laptop and phone, so docked was not really checked; the automation's Change form did not open on the laptop dark/light pictures (it did on 4K light).
- Marks, before to after (mean of the eight criteria; the same picture, only the touch text and the Add wording changed): 40 card far 7.4, middle 7.8, close 8.0, opened 7.8, all unchanged; 41 goal with steps 6.9 to 7.0, goal with none 7.2; 42 arrow 7.4 (the chip itself not seen well); 43 review and approval cards 6.3 (stubs overlap and are cut, see above); 44 self-filling filled 6.6, empty 7.4; 45 widgets 7.4 to 7.6; 46 window far 7.0, opened 6.8; 47 automation frame 7.0, edit form 7.6 (phone only); 48 Add menu: right-click 7.6, pop-up 7.4 to 7.7, docked not marked; 49 hop bar 7.2 to 7.4; goal list 8.2, automation list 8.3, chat list (widget) 7.2 to 7.4, approval screen 7.4 (all phone).
- Not checked: Windows; a real finger or pen; a real phone; docked Add; the 4K and light pictures of most surfaces by eye; panning and zoom speed at 4K (nothing touched the drawing path); idle cost (only CSS and labels changed). No blind marking.

**Round 32 (T165, 22 Dec, build cee81ce3): blind marking of every surface, mixed in with good apps.**


**HEADLINE**
- Ours 6.5 per picture (279 pictures; markers 6.47 and 6.54). Reference apps 7.75 (26 pictures; 7.77 and 7.72). Gap 1.25.
- By size: laptop 6.82, phone 6.60, 4K 5.96. Surfaces 01-30: 6.63 (laptop only 7.06). The Grid (40-49): 5.82 (laptop 6.26).
- LOWER than the last marks (mean about 7.3, maker's own). Not proof anything got worse: this is blind, mixed with good apps, six criteria not eight, includes 4K, and markers were told to be critical. Do not compare the two numbers as a trend.
- Criteria, ours/refs: consistency 6.9/8.3, hierarchy 6.1/7.7, states 6.5/7.0, wording 6.9/7.9, fit 5.3/7.2, belongs 7.3/8.4. Fit and hierarchy are the gap.
- Dark 6.48, light 6.56: no real difference.

**HOW FAR THE MARKERS DIFFER**
305 pictures, two independent model markers, 10 batches each, references mixed in. Mean gap per picture 0.32; 255 within 0.5, 298 within 1; none over 1.5 (largest 1.33), so no third marker. Both are the same model, so agreement says it is consistent, not that it is right. Re-marking the board surfaces moved single 4K pictures by up to about 1: read one picture's mark as +-0.5 to 1.

**TABLE (laptop/4K/phone as marker1/marker2; yardstick = reference pictures of that kind: chat 7.7, list with sidebar 8.2, settings 8.2, palette/menu 8.3, canvas 7.8 wide and 7.0 phone, empty state/start 8.0)**

Surface | laptop | 4K | phone | mean | yardstick | why below
---|---|---|---|---|---|---
01 Home | 7.8/7.8 | 6.9/7.0 | 7.7/7.9 | 7.5 | 8.0 | empty Files column takes a quarter; small column lost on 4K
02 Sidebar menu | 7.1/7.2 | 6.9/6.8 | 7.4/7.5 | 7.2 | 8.3 | long flat menu, no groups, covers the composer
03 Chat, shared | 7.6/7.7 | 6.4/6.2 | 7.2/7.8 | 7.2 | 7.7 | table cut under the tab bar; raw temp path in Files
04 Chat, long | 7.6/7.6 | 6.2/6.7 | 7.1/7.2 | 7.1 | 7.7 | empty right column; duplicate copy/action rows
05 Chat, steps | 7.6/7.8 | 6.3/6.5 | 6.7/7.0 | 7.0 | 7.7 | "2 steps" said twice; dead space
06 Zone menu | 7.0/7.3 | 6.3/6.2 | 7.5/7.4 | 7.0 | 8.3 | menu cuts the Carry on titles
07 Slash menu | 6.4/6.4 | 5.7/5.3 | 6.3/6.0 | 6.0 | 8.3 | long model-facing skill text, truncated
08 Tabs and panes | 6.2/6.3 | 5.8/5.6 | 6.4/6.3 | 6.1 | 8.2 | narrow columns clip titles, code, toolbar
09 First run | 6.3/6.8 | 5.5/6.0 | 6.2/5.9 | 6.1 | 8.0 | services, disclaimer, 11 chips and a form at once
10 Settings (22 pages) | 7.1/7.1 | 6.2/6.1 | 6.8/6.9 | 6.7 | 8.2 | walls of grey help text; sparse pages in a huge box
11 Zone editor | 7.1/7.2 | 6.1/5.6 | 5.9/6.5 | 6.4 | 8.2 | instructions box slices a line; footer covers form
12 Goals | 6.9/7.3 | 6.2/6.2 | 6.4/6.5 | 6.6 | 8.2 | long form of equal dim boxes
13 Automations | 6.8/6.6 | 6.1/6.3 | 4.2/4.3 | 5.7 | 8.2 | phone row broken: icons over the name, one-word column
14 Everything | 6.3/6.7 | 5.1/5.2 | 5.8/5.8 | 5.8 | 8.2 | snippets show raw markdown, LaTeX, JSON, prompts
15 Palette | 7.6/7.8 | 6.2/6.2 | 6.8/7.2 | 7.0 | 8.3 | 13-14 two-line actions of equal weight
16 Projects | 5.5/5.8 | 5.2/5.7 | 6.2/6.2 | 5.8 | 8.2 | one long form; phone nearly blank
17 Board | 6.8/6.3 | 5.8/5.5 | 6.8/6.7 | 6.3 | 7.8/7.0 | pen popover and rails over the drawing
18 Pen panel | 6.4/6.3 | 5.4/5.2 | 6.2/6.0 | 5.9 | 7.8/7.0 | two popovers plus rail; orphan icon on phone
19 Notebook | 7.2/6.8 | 5.4/5.5 | 6.8/6.2 | 6.3 | 7.8/7.0 | stray edge tabs, many panels
20 Export | 7.2/7.8 | 5.8/6.0 | 7.3/7.8 | 7.0 | 8.3 | ragged 3+2 choices; tiny dialog on 4K
21 Browser pane | 7.5/7.6 | 6.2/6.7 | 6.8/6.5 | 6.9 | 8.0 | empty pane beside clipped chat
22 Help | 7.4/7.4 | 6.5/6.3 | 7.3/7.8 | 7.1 | 8.2 | list cut mid-row, identical heavy rows
23 Notice | 7.4/7.6 | 6.3/6.7 | 7.8/7.8 | 7.3 | 7.7 | raw "(the server had an error)"; blank below
30 Guest page | 7.6/7.5 | 6.5/6.3 | 7.5/7.7 | 7.2 | 8.0 | Join looks live with no name
40 Grid chat card | 6.3/6.7 | 5.8/5.8 | 6.2/6.5 | 6.2 | 7.8/7.0 | half-clipped preview line when far out
41 Grid goal frame | 5.3/5.4 | 5.3/4.8 | 5.6/5.0 | 5.2 | 7.8/7.0 | tiny graph, blank step boxes, cut titles
42 Grid arrow | 7.2/6.7 | 6.0/5.8 | 5.3/6.7 | 6.3 | 7.8/7.0 | tiny content on an empty grid
43 Grid review cards | 6.6/6.8 | 5.4/5.5 | 5.6/6.1 | 6.0 | 7.8/7.0 | question cut mid-sentence with room all round
44 Grid filling frame | 6.8/7.0 | 6.0/5.8 | 5.9/6.0 | 6.3 | 7.8/7.0 | faint frames, tiny labels
45 Grid widgets | 5.6/5.7 | 5.8/5.9 | 5.2/5.8 | 5.7 | 7.8/7.0 | cut at pane edges, hint card covers them
46 Grid window | 6.2/6.1 | 5.7/5.5 | 5.3/5.7 | 5.7 | 7.8/7.0 | opened window runs off screen
47 Grid automation | 5.8/5.6 | 5.6/5.2 | 4.7/4.7 | 5.3 | 7.8/7.0 | blank node boxes, hint covers step 3
48 Grid Add menu | 6.2/6.6 | 5.6/5.4 | 6.7/6.5 | 6.2 | 8.3 | dense two-line grid
49 Grid on phone | - | - | 5.5/5.2 | 5.3 | 7.0 | stacked floating bars hide the card under them

Worst settings pages: Usage 5.9, Zones 6.3, Phone & remote 6.3, Data 6.4, Skills 6.5, API 6.5. Best: Notifications and Saved runs 7.8.

**TEN WEAKEST, ONE CHANGE EACH**
1. 41 goal frame 5.2: far out, show a summary (big title, progress, current step, what needs you), not a shrunken graph.
2. 47 automation frame 5.3: each node keeps its name and state at any zoom; frame says On or Off.
3. 49 Grid on phone 5.3: one bottom bar (hop, zoom and tools together); drop the second zoom control and floating chips.
4. 45 widgets 5.7: far out, one large number and label per widget; a hop fits the whole widget on screen.
5. 13 automations 5.7 (phone 4.2): a phone row layout: name and state on top, labelled actions below. A real bug.
6. 46 window 5.7: opening a window fits it whole; far out, a designed tile saying what is inside.
7. 16 Projects 5.8: an overview first (chats, folder, New chat); settings folded away.
8. 14 Everything 5.8: clean one-line snippets (no markdown, maths source, JSON or agent prompts), title as the focus.
9. 18 pen panel 5.9: one board panel open at a time, never over the content.
10. 43 review cards 6.0: the card shows the whole question and its answer button.
Just outside: 07 slash menu 6.0 (one short human line per command).

**FIVE TO REDESIGN**
Goal frame (41), automation frame (47; one "far out" design with 45 and 46), board floating bars on laptop and phone (17-19, 49), Everything results (14), Projects page (16).

**THE YARDSTICK, HONESTLY**
- Real screens (16): Excalidraw and tldraw live apps, Linear docs (filters, search, quick search, project, display, settings), Zed (3), LibreChat (2), Raycast iOS keyboard: mean 7.69.
- Marketing art or mock-ups (10): Linear features, LM Studio, Msty (2), Jan, Notion (3), Things collage, Raycast snippets: mean 7.83.
- LibreChat, Msty, Jan and LM Studio are extra (not in the doc), added for chat. Without them refs are still 7.75.
- Claude and Cursor gave no usable app picture on their public pages; ChatGPT not tried.
- Only 3 phone references (7.22), so the phone comparison is weak. Reference pictures are hand-picked demos; ours include dense and error states.

**HOW THE PICTURES WERE MADE (limits)**
- Mock provider with hand-written answers. I stripped the mock's script text from bubbles and replaced failed mock tool results with plausible ones in my throwaway profile.
- Top bar (app name) cropped off for marking; first run, guest page and some text still say MultiZone. 4K and laptop scaled to 1920 wide for markers, so 4K type may be judged a bit harshly.
- Settings: all 22 pages marked at laptop and phone dark; only 6 pages also at 4K and light. The Automations page counts as surface 13. Grid: laptop dark and light, 4K dark, phone dark.
- Board surfaces were re-shot and re-marked after my first seed put notes under the top toolbar.
- Not pictured: docked Add panel; automation Change form on some variants.
- Stills cannot show: motion, hover and focus order, touch and pen feel, speed, Windows, a real 4K 240 Hz screen or the Surface. The rubric's Motion and Keyboard/touch criteria were not marked.

## Round 34 against round 33, marked blind (23 Dec)

After T202a, b, c and T205 (calmer menus and panes, the Grid cards, plainer words). Every picture was retaken and paired with round 33, sides random; markers saw the six still-picture criteria and the sheets, not which was newer. Scores are comparable inside this table only, not with round 33's own single-picture marks. 278 pairs.

| Group | Pairs | Round 33 | Round 34 | Newer / older / same better |
|---|---|---|---|---|
| All | 278 | 6.79 | 7.10 | 164 / 4 / 110 |
| Laptop | 110 | 7.03 | 7.31 | 59 / 1 / 50 |
| 4K | 76 | 6.79 | 7.00 | 38 / 2 / 36 |
| Phone | 92 | 6.51 | 6.93 | 67 / 1 / 24 |
| Dark | 173 | 6.71 | 7.04 | 107 / 2 / 64 |
| Light | 105 | 6.93 | 7.21 | 57 / 2 / 46 |
| Settings and zone editor | 74 | 6.74 | 7.09 | 59 / 0 / 15 |
| Home, sidebar, menus, palette | 30 | 6.85 | 7.19 | 20 / 0 / 10 |
| Chats and notices | 30 | 7.24 | 7.34 | 15 / 1 / 14 |
| Panes, first run, help, guest | 24 | 6.71 | 7.17 | 10 / 0 / 14 |
| Goals, automations, search, projects | 24 | 6.90 | 7.22 | 10 / 0 / 14 |
| Boards 17-20 | 24 | 6.88 | 7.29 | 14 / 0 / 10 |
| Grid 40-49 | 72 | 6.59 | 6.85 | 36 / 3 / 33 |

By criterion (old, new, reference apps): consistency 7.13, 7.35, 8.33; hierarchy 6.39, 6.81, 8.00; states 6.94, 7.02, 7.22; wording 6.87, 7.42, 8.00; fit 5.70, 6.19, 7.33; belongs 7.70, 7.82, 8.44. Wording and hierarchy moved most; states and belongs barely moved.

Biggest rises: first run 5.75 to 7.42, memory 6.00 to 7.50, usage 5.92 to 7.17, slash menu 5.78 to 7.00, automations 5.81 to 6.97. Did not move: window opened on the Grid (5.75 to 5.83), far-out cards, Everything, projects, guest, help, palette.

**Against the reference apps** (9 pairs, the round 33 pictures): the reference was preferred in all 9, 7.89 against our 6.87. Widest: Linear settings 8.50 to our 6.67, Notion search against our Add menu 7.50 to 5.67.

**Agreement.** 14 pairs went to three markers: same verdict on 13, a split on 1, never opposite; scores differed by 0.43 on average, 1.17 at most. The 4K Grid pairs had one marker.

**Older judged better (faults to fix)**
- A card opened on the Grid, 4K dark: the composer and "Jump to latest" cover the message and table. A real fault; the card is too small for both.
- Add menu, phone: a description line ("Its steps and progress, in detail") sits under the "Notes, maths and paper" heading and reads as a stray item. A real fault.
- Add menu, laptop light: the old list explained each item. The one-line list is as designed; this is a matter of taste (7.2 to 7.3 on score).
- A chat, 4K light: the Files pane says "Open a chat to see its files" with a chat open. Seen once; the other three sizes list the files. Not reproduced or explained yet.

**Twelve weakest screens now**
1. Window opened from the Grid, phone 4.8, laptop 6.0: the window hangs off the edge, so lines start mid-word.
2. Widgets, phone 5.3: four small tiles of unequal height in an empty screen, one title cut short.
3. Card opened, 4K 5.7: composer and "Jump to latest" sit on the text.
4. Tabs, phone 5.8: a stray clipped letter from the scrolled tab sits beside the menu button.
5. Settings, Data, phone 5.8: a wall of long grey paragraphs.
6. A card far out, phone 5.9, 4K 6.2: one tiny card lost in an empty canvas.
7. Review cards, phone 6.0: three tiny cards, names wrapped onto two lines.
8. A board, phone 6.0: the diagram is a small strip in a large empty screen.
9. Goal steps, 4K 6.0: in the review card the "10" button wraps alone and text shows below the comment box.
10. Automation frame, phone 6.2: one thin card in an empty grid.
11. Settings, Zones, phone 6.2: the tab strip is cut at both ends and two tabs look selected.
12. Add menu, phone 6.3: the stray line above.

**How the pictures were made, and limits**
- The first phone pictures of this round were shot without touch sizing (the harness's first browser tab loses it), and some 4K Grid pictures had the Add panel left docked by an earlier step. All were retaken and marked again; the faulty ones are in no number above.
- Mock provider, hand-written answers, test text edited in throwaway profiles to read as a person wrote it. Some goal cards show the mock's number filler, as in round 33.
- Not pictured: the automation's Change form, the docked Add panel outside laptop dark (not marked), the arrow chip on laptop, right-click on phone.
- Stills cannot show motion, hover, focus order, touch and pen feel or speed.

## Round 35 against 0.23.11, marked blind (23 Dec)

The branch after T191 to T245, against the released 0.23.11 with the same made-up data, sides random, the same six criteria. **Scores compare only inside this round.** 289 pairs, four markers; new this time are home with cards due and a failed automation, error cards, the meeting board and notebook, goals that ended or stopped, the study panel, review and quiz, a study project, and Usage.

| Group | Pairs | 0.23.11 | Round 35 | Newer / older / same better |
|---|---|---|---|---|
| All | 289 | 6.85 | 7.19 | 164 / 9 / 116 |
| Laptop | 117 | 6.95 | 7.27 | 65 / 4 / 48 |
| 4K | 61 | 6.70 | 6.96 | 28 / 3 / 30 |
| Phone | 111 | 6.82 | 7.23 | 71 / 2 / 38 |
| Dark | 203 | 6.81 | 7.15 | 115 / 7 / 81 |
| Light | 86 | 6.92 | 7.26 | 49 / 2 / 35 |
| Settings and zone editor | 58 | 6.76 | 7.24 | 44 / 0 / 14 |
| Home, sidebar, menus, palette | 26 | 6.88 | 7.31 | 16 / 2 / 8 |
| Chats and notices | 26 | 7.33 | 7.47 | 10 / 0 / 16 |
| Panes, first run, help, guest | 21 | 6.63 | 7.31 | 10 / 0 / 11 |
| Goals, automations, search, projects | 20 | 6.97 | 7.26 | 13 / 0 / 7 |
| Boards 17-20 | 21 | 7.01 | 7.12 | 6 / 3 / 12 |
| Built since round 34 | 57 | 6.84 | 7.08 | 39 / 0 / 18 |
| Grid | 60 | 6.68 | 7.02 | 26 / 4 / 30 |

By criterion (old, new, reference apps): consistency 7.21, 7.46, 8.6; hierarchy 6.51, 6.96, 8.0; states 6.99, 7.15, 7.6; wording 6.96, 7.59, 7.9; fit 5.67, 6.06, 7.6; belongs 7.74, 7.90, 8.7. Fit is still the weakest by far.

Biggest rises: first run 5.44 to 7.47, memory 5.92 to 7.50, slash menu 5.83 to 7.23, usage 5.93 to 7.27. Against the reference apps (10 pairs) the reference was preferred in all 10, 8.07 to our 6.93; closest is a board on a phone against Excalidraw, 7.0 to 7.5. Eight pairs went to all four markers: 7 of 8 the same verdict, scores 0.39 apart on average.

**Older judged better, 9 pairs.** Board notebook, 3 (the note field's words were cut off); home, 2 ("Something went wrong" for a failed automation); a Goals window far out on a phone, 1 (a bare "!"); all fixed below. Not fixed: a raw provider reply in a worker's own chat, on a self-filling frame, 4K (the Rust side writes it, and the worker needs it); The Grid on a phone, a "Needs you" card with empty room; the right-click menu, 4K, with fewer tools, as designed.

**Fixed, and marked again** by one fresh marker against its own before, 72 pairs: 6.45 to 6.88, newer better 58, older 4, same 10 (phone 6.40 to 7.18, laptop 6.59 to 6.90, 4K 6.35 to 6.56).

| Screen (6 pictures each) | Before | After | What changed |
|---|---|---|---|
| Phone & remote | 5.44 | 6.56 | plain lines were boxed like text fields; each thing is said once |
| Goal stopped at its limit | 6.00 | 7.06 | one main button, two beside it, the rest behind ⋯; one row on a phone, not three |
| Goal done | 6.36 | 6.97 | the same row |
| Goal cancelled | 6.39 | 6.94 | the same row |
| Study panel | 6.69 | 7.19 | one main button while cards are due; three makers, "6 more" for the rest |
| Goals window far out | 6.61 | 6.89 | "7 waiting" in place of a bare "!" on a phone |
| Home | 7.11 | 7.33 | a failed automation says why, in the provider's own words |
| Board notebook | 6.67 | 6.89 | the note field's words fit |
| Meeting notebook | 6.00 | 6.22 | the same, and Delete audio no longer takes a row |
| Dictation | 6.75 | 6.97 | no web address in the help |
| API | 6.19 | 6.39 | no boxed line |
| Secrets | 7.17 | 7.17 | the shorter words were judged worse on wide screens, so they went back and the field gets its own row on a phone; that last form was not marked |

**Weakest now:** a window opened on the Grid 6.22, a meeting notebook (its panel covers the board on a laptop), a card far out 6.61, a card close up 6.61 (the message above the answer is cut by the card's top), a board 6.83 (cut at the right on a phone).

**Questions of taste, not built** (pictures in `~/.local/share/multizone/polish/round35/new/pics`)
- On a 4K screen at 100% almost every held-back note is "tiny text". Should MultiZone start larger on a screen like that? (`03-chat--4k-light.png`) Suggested: yes, only at first start, and Interface size still decides.
- A board on a phone can open with notes cut at the right (the size it had elsewhere is not checked as the cause). Open it fitted to the width instead? (`17-board--phone-light.png`) Suggested: yes, the first time on that phone.
- The Files pane is an empty column when no chat is open. Fold it away until there is one? (`01-home--4k-light.png`) Suggested: leave it; panes moving by themselves is worse.

**How the pictures were made, and limits**
- "A window opened" on a phone (5.17) is a fault of the picture, not the app: the script zooms the board. A real tap opens the window as a full tab with "Board" to go back; checked by tapping.
- Before and after were shot on the same data an hour apart. The board behind the phone's notebook sat at another zoom, and the meeting's player had loaded in one of the two, so those two rows carry a little of that.
- "What's new" and a leftover pen panel covered some first pictures; those were retaken on both versions before marking.
- The new start-up part of Appearance has no older version and was only marked against Linear. The Schedules and Automations settings pages were marked, not fixed: they are being replaced.
- Mock provider and made-up data. Stills cannot show motion, hover, focus order, touch and pen feel or speed. Chromium only, not the Windows or Mac window.

## Fit, after round 35 (T255, 23 Dec)

Fit was the weakest criterion, so every marker's note about it was read (323 marks) and grouped by cause. The causes were fixed in shared code, largest group first, and one fresh marker marked the changed screens blind against their own before.

| Cause | Fix |
|---|---|
| Rows of tabs on a phone ending in half a tab | At rest the tab the edge would cut is hidden and an arrow shows there is more; while you swipe everything shows. The workspace's tabs put the icon over the name, so all fit |
| Lists and dialogs cut through a line at the foot | One fade (`.mz-fade-end`), shared by Settings, Help, the palette, the slash menu and the library |
| Dialogs and study cards half empty | Projects is as tall as its content; a study card takes over half its page's height, with larger words |
| Choices and labels wrapping unevenly, words cut with room beside them | Export's choices in one row; slash commands, the palette on a phone, a goal's status and the phone bar's name wrap or get the room |
| Usage tables cut at the right on a phone | Each name on its own line over its six numbers |
| A card's top edge cutting the message above the answer | A message with under 40 px showing is hidden until the card is opened |
| "Needs you" with empty room | It lists the question's choices, or the changed files, as far as the room goes |
| A narrow column at 4K | Goals and a card review use the page width the rest of the app has on a large screen |

**Marked blind, 86 pairs** (70 other pictures of the same screens had not changed and were left out): 6.85 to 7.01, newer better 66, older 8, same 12. By criterion: fit 5.64 to 6.47; the others within 0.1. Laptop 6.85 to 7.06, phone 6.89 to 7.07, 4K 6.77 to 6.88. Scores compare only inside this round.

| Fit alone | Before | After |
|---|---|---|
| Browser in the workspace, phone | 5.0 | 8.0 |
| Projects | 5.0 | 7.0 |
| Providers, phone | 5.0 | 7.0 |
| Help | 5.7 | 7.3 |
| Study review | 5.0 | 6.7 |
| Palette | 6.0 | 7.2 |
| Export | 6.3 | 7.0 |
| Usage tables, phone (second look) | 4.0 | 7.0 |

**The 8 judged worse.** The zone library's buttons wrapped on a phone (2): one row again, then marked better. A quiz at 4K lost its side margins (2): put back, not marked again. Usage on a phone (2): the picture stopped between a name and its numbers; with the whole table in the picture the new one was better in both. The meeting notebook at 4K (2): the picture had kept the zoom of the laptop run before it; opened by hand at 4K nothing moves.

**Left alone:** small words at 4K, the empty Files pane and how a board opens on a phone (questions for the user, above); a code block still scrolls sideways on a phone, since wrapping breaks drawings made of letters. A view the notebook moved is remembered as it is if the app is closed with the notebook open. Stills only, Chromium only, made-up data.

**A full board moves as quickly as before** (24 cards, 8 writing, laptop size, production builds, old and new in turn, 2 to 3 runs each): 95 of 100 frames take 0.3 to 1.1 ms in both while panning, zooming and pinching. Processor share was measured again on its own (T277, below).

**Processor share, settled (T277, 24 Dec):** no rise in processor time could be shown, busy or quiet. Same made-up board and mock, each version's own app and production page, in turn; runs with other heavy work on the Mac left out by a limit set beforehand. Page and drawing together, % of one core, median (range):

| State | 0.23.11 | This version | Runs | Could be chance |
|---|---|---|---|---|
| 24 cards, 8 writing, panes as they open | 10.4 (7.5 to 12.0) | 11.5 (7.9 to 15.5) | 13 / 14 | 24% |
| The same, board over the whole window | 10.7 (8.5 to 12.7) | 10.8 (9.1 to 12.2) | 14 / 14 | 85% |
| That board, nothing writing, 60 s | 0.5 (0.4 to 0.7) | 0.4 (0.3 to 0.5) | 6 / 6 | 29% |
| Home, untouched, 60 s | 2.4 (2.1 to 2.5) | 2.3 (2.0 to 2.5) | 5 / 4 | 98% |

The spread is this Mac's: the same work takes about twice as long on its slow cores, and each run gets another mix of cores. The kernel's count of instructions doesn't depend on that, and shows a small real rise in the page while cards write: 3% with equal board widths, 5% as the panes open (the board is also 3% wider there), so 0.2 to 0.4 points; the drawing process and both quiet states are level. It is spread thin. The watcher that hides a cut question runs once for each new piece of text, but a page without it did as much work (6 runs each), so the page was left alone. The app itself woke the computer 27 times a second more with 8 chats writing (87 to 114). About half of that was the new check that lets a stopped chat go, ten looks a second for each chat; all chats now look at the same moment (98). Processor time didn't change. Not measured: Windows, battery, one chat writing alone. The app part ran as a debug build.

## Round 36 against 0.23.11, marked blind (24 Dec)

The joined 0.23.13 candidate against the released 0.23.11, by round 35's method: the same made-up data, sides random, the same six criteria. New this time: a window about 1000 px wide, the sidebar's three lists, keyboard focus, start-up, and the archived and usage screens. **Scores compare only inside this round.** 343 pairs, five markers and one stronger one as a check.

| Group | Pairs | 0.23.11 | Round 36 | Newer / older / same better |
|---|---|---|---|---|
| All | 343 | 6.53 | 7.13 | 270 / 14 / 59 |
| Laptop | 130 | 6.63 | 7.26 | 107 / 2 / 21 |
| About 1000 px wide | 30 | 6.17 | 6.83 | 21 / 6 / 3 |
| 4K | 66 | 6.20 | 6.90 | 58 / 1 / 7 |
| Phone | 117 | 6.70 | 7.18 | 84 / 5 / 28 |
| Dark | 235 | 6.51 | 7.08 | 182 / 9 / 44 |
| Light | 108 | 6.58 | 7.24 | 88 / 5 / 15 |
| Sidebar, three lists | 24 | 6.12 | 7.27 | 24 / 0 / 0 |
| Start-up | 3 | 6.33 | 7.39 | 3 / 0 / 0 |
| Notebook on a board | 20 | 5.96 | 6.72 | 15 / 4 / 1 |
| Home, menus, palette | 29 | 6.62 | 7.26 | 23 / 0 / 6 |
| Grid | 60 | 6.40 | 7.01 | 49 / 1 / 10 |
| Goals, search, projects | 34 | 6.59 | 7.18 | 28 / 0 / 6 |
| Panes, first run, help, guest | 23 | 6.33 | 6.86 | 10 / 5 / 8 |
| Settings and zone editor | 58 | 6.69 | 7.20 | 40 / 0 / 18 |
| Boards 17, 18, 20 | 18 | 6.76 | 7.26 | 16 / 2 / 0 |
| Keyboard focus | 13 | 6.74 | 7.23 | 9 / 1 / 3 |
| Chats and notices | 38 | 6.81 | 7.28 | 35 / 0 / 3 |
| Study | 23 | 6.67 | 7.03 | 18 / 1 / 4 |

By criterion (old, new, reference apps): consistency 6.76, 7.41, 8.0; hierarchy 5.89, 6.87, 7.2; states 6.80, 7.07, 7.1; wording 6.78, 7.41, 7.6; fit 5.63, 6.28, 7.2; belongs 7.33, 7.72, 7.9. Against the reference apps (9 pairs): 6.96 to their 7.50; ours was preferred in 1, theirs in 6, same 2. The check marked 60 sheets with the sides swapped: the same verdict in 52 of 55 pairs, never the opposite, scores 0.36 apart on average.

Biggest rises: meeting notebook 5.29 to 7.15, first run 5.33 to 7.22, memory 5.83 to 7.42, Boards in the sidebar 5.96 to 7.46. With nothing older to compare: an archived project 7.39, an archived chat 7.22, the archived list 7.11, its notice 7.06, usage by project 6.72.

**Older judged better, 14 pairs.** Boards about 1000 px wide with a note cut at the right, 6; Help lying over Settings, 3; a new notebook on a phone, 2; a meeting's board on a phone, 1; a study project on a phone, 1; small "Needs you" cards on a phone that gave only a time, 1.

**Fixed, and marked again by fresh markers.** Against its own before, 41 pairs: 6.64 to 6.89, newer better 24, older 2, same 15. The table is against 0.23.11, marked apart from that (one marker, 12 pairs; the notebook a second time after a second fix).

| Screen | 0.23.11 | Now | What changed |
|---|---|---|---|
| Help from Settings (3) | 5.94 | 6.61 | Settings steps aside while Help is open, and comes back with the focus where it was |
| A new notebook, phone (2) | 6.00 | 7.33 | it opens filling the screen with Record in the middle; it was a selected card under nine icons. The first try, with Record at the top of a blank page, lost both pairs (6.83 to 6.33) |
| Study panel (2) | 6.08 | 7.08 | "Your files can't be searched yet" comes after the cards due today |
| "Needs you" cards far out, phone (2) | 6.00 | 7.00 | a card too small for its question says "Needs you" |
| Study project, phone (2) | 7.33 | 7.33 | the folder and the tokens share one line |
| Projects, laptop (1) | 7.00 | 7.50 | the same |

An archived project, against its own before: 6.44 to 7.00 (Archived and Bring back sit in the page's head). In a crowded pane, tabs with under 24 px showing are hidden (they are in the » list, and come into view when the keyboard reaches them). The Settings list fades at its foot; that fade first covered Help on a laptop, so its headings are tighter and every row fits there.

**Of the 14:** Help, the notebook, the study project and "Needs you" (7) are settled: the newer now wins or ties. The meeting's board on a phone (1) is not. The 6 at about 1000 px were partly the picture's fault: they kept the zoom of the laptop run before them. Taken again on a fresh start, 8 pairs: 6.04 to 6.42, newer 6, older 0, same 2; but the check marker preferred the older in 2 of them, since a third note is still cut.

The 2 judged worse than before are the four-pane screen at laptop size, where the board behind happened to be at another zoom; nothing there changed but the hidden tabs.

**Weakest now:** a window opened on the Grid 6.11, a meeting's board 6.26, four panes at once 6.31, windows far out 6.61, a card close up 6.67, skills 6.75, usage by project 6.72.

**Needs a decision, not built**
- How a board opens in a narrow pane is the same question as on a phone (round 35): at a readable size with its right side cut, or fitted. A board with a meeting on it opens on the meeting's card.
- Recent lists a goal's chat, its three workers and its board as five rows with nearly the same name. Fold the workers under the goal?
- A notebook opened on a board covers the words of the page under it.
- On a phone the "Archived … Undo" notice covers New chat in the drawer.
- In a 1000 px window the sidebar keeps its 320 px, as okayed, so a chat and a board beside it get little.
- A reading or a photo could be added before recording in 0.23.11; the notebook card offers them once there is a recording.

**Limits.** Stills only: no motion, hover, pen or speed. Chromium, a mock model and made-up data. The guest page comes from an app built on 23 December. The Automations and Schedules pages were left out. The last small changes to the notebook were marked by one marker.

**Follow-ups, marked again (T276, 24 Dec).** Only the changed screens, against this branch before the change, two fresh markers, 16 pairs each marked twice: 6.12 to 6.29, newer better 18, older 4, same 10. The older ones were all the notebook card on a laptop, which had two bare icons beside its buttons; they became named buttons, and one more marker preferred the new card in 4 of 4 pairs, at the same score (6.92). Scores compare only inside each marking.

| Screen | Before | After | Newer / older / same | What changed |
|---|---|---|---|---|
| Archived notice, phone sidebar | 6.17 | 6.67 | 2 / 0 / 0 | it stands at the foot of the sidebar, not on New chat |
| Archived notices, phone | 5.33 | 5.92 | 2 / 0 / 0 | under the tabs, not on them |
| Archived notices, laptop | 5.75 | 6.00 | 2 / 0 / 0 | higher up, off Send; the markers judged the board behind, not the notice |
| Goals window opened on the Grid | 6.00 | 6.44 | 6 / 0 / 0 | "Goals" and its introduction are not said twice |
| A meeting's board | 6.15 | 6.38 | 6 / 0 / 2 | the card stands above its write-up, its left edge in line |
| Four panes at once | 5.71 | 5.71 | 0 / 0 / 4 | only the edge of cut code in dark |

Two of the three low marks were partly the pictures' fault. The script had zoomed the Grid by itself, where a real click brings the whole window into view, and the browser had kept a board's view from another screen size, so a meeting's board looked half empty. These pictures use a real click and a first opening. Four panes at once need a decision: on a laptop four columns are too narrow for a chat and a board, whatever is polished inside them.

## Round 37 against 0.23.13, marked blind (25 Dec)

About twenty jobs of faults were joined after 0.23.13 (be10103d). This round asks only whether they made any screen worse. The same made-up data and mock model on both sides, laptop and phone, dark and light, real clicks and a first opening. Of the 81 screens shot on a phone, 46 came out the same to the pixel, in dark and in light alike; on a laptop, Settings and the controls differed only in the times shown. The screens that did change, and a few controls, were marked: 82 pairs, two fresh markers, six criteria. **Scores compare only inside each marking.**

| Group | Pairs | 0.23.13 | Joined | Newer / older / same better |
|---|---|---|---|---|
| All | 82 | 6.30 | 6.60 | 56 / 12 / 14 |
| Laptop | 42 | 6.28 | 6.69 | 30 / 4 / 8 |
| Phone | 40 | 6.32 | 6.50 | 26 / 8 / 6 |
| Dark | 42 | 6.29 | 6.61 | 28 / 6 / 8 |
| Light | 40 | 6.31 | 6.59 | 28 / 6 / 6 |
| Approvals | 24 | 5.85 | 6.47 | 20 / 4 / 0 |
| Forms, Settings, import | 12 | 6.31 | 6.93 | 12 / 0 / 0 |
| Search and Help | 6 | 5.92 | 6.31 | 4 / 0 / 2 |
| Chats and notices | 13 | 6.81 | 7.10 | 12 / 0 / 1 |
| Pages that couldn't be read | 16 | 6.22 | 5.98 | 8 / 8 / 0 |
| Controls (home, sidebar, chat, goals, board, notebook, a question) | 11 | 7.00 | 7.00 | 0 / 0 / 11 |

By criterion (old, new): consistency 6.70, 6.79; hierarchy 6.17, 6.39; states 6.01, 6.49; wording 6.02, 6.95; fit 5.87, 5.78; belongs 7.04, 7.20. Ten sheets were marked again with the sides swapped, by one of the same markers: the same verdict in 10 of 10, scores 0.23 apart.

**Older judged better, 12 pairs, three causes.** An approval on a phone (4): the bar at the top repeated the card in the chat, and the two together didn't fit. A goal (4) and a study set (4) that couldn't be read: a bare red line in a corner. The old page looked better there but said they had been deleted, which was wrong.

**Fixed, and marked again** by two other fresh markers, against 0.23.13: 40 pairs, 5.90 to 6.68, newer better 32, older 0, same 8. The check marked 12 of them with the sides swapped: the same verdict in 9, never the opposite.

| Screen (4 pairs each) | 0.23.13 | Now | Newer / older / same | What changed |
|---|---|---|---|---|
| Approval in plain words | 5.17 | 7.12 | 4 / 0 / 0 | the bar goes once the card is in sight; its buttons stand under its words on a phone |
| The same, opened to all it sends | 5.17 | 5.83 | 4 / 0 / 0 | the same, and what is opened comes into sight; "Not said in full above" replaces a line that contradicted the words over it |
| Usage that couldn't be read | 5.25 | 6.83 | 4 / 0 / 0 | its own settings stay on the page |
| A goal that couldn't be read | 6.17 | 6.75 | 4 / 0 / 0 | in the middle, with Try again and All goals |
| A study set that couldn't be read | 6.58 | 6.83 | 4 / 0 / 0 | the same, with Close the tab |
| The goals list that couldn't be read | 6.75 | 6.92 | 0 / 0 / 4 | Try again |
| No match in People and topics | 5.38 | 7.04 | 4 / 0 / 0 | looks like every other empty search |
| Two notices | 5.92 | 6.33 | 4 / 0 / 0 | a blocked clipboard is called that, not a folder; "MultiZone" keeps its capital after a colon |
| Help, searched | 5.25 | 5.96 | 4 / 0 / 0 | bold words are bold; stars were showing (in 0.23.13 too) |
| What an import brought in | 7.33 | 7.17 | 0 / 0 / 4 | notes are amber, "One thing needs a look"; every note is listed since the joins, in red until now |

Also fixed: a layout set over the API while a phone page was open could save the phone's width as the computer's column widths (0.23.13 too), and the wording of "Find decisions in this mail".

**Left, with the reason.** Opened to all it sends, an approval is still a wall of raw text (5.5 on a phone): it has to be whole, since it is what gets approved. Two notices at once cover the top of a phone chat, as before. A step still reads "App control · /api/zones" beside an approval in plain words. The import's own sentence about a missing key ("put it where the address says [removed]") is clumsy.

**Needs a decision, not built**
- With an approval waiting elsewhere, the bar at the top and the amber strip over the message box say the same thing. Drop the strip while the bar is up?
- With approvals set to ask for everything, a question from the agent first needs an approval, shown as raw data. Let questions through?

**Limits.** Stills only: no motion, hover, pen, 4K or 1000 px window. Chromium on a Mac, a mock model, made-up data; failures were made by refusing the page's request. The Automations and Schedules pages, start-up and the Grid's card looks were left out as decided. The "same to the pixel" count leaves out the top bar.

## Round 38: did the phone and touch fixes make a screen worse? (26 Dec)

0.23.13 (d99d414d) against the joined page after T323, T326 and T328, the same made-up data and mock model, 390 px with touch and 1600×1067 at 1.5×, dark and light. At laptop size 25 of 57 screens were the same to the pixel in dark, and most of the rest differed in a few words. 79 pairs that did change were marked by two fresh markers, six criteria. **Scores compare only inside each marking.**

| First marking | Pairs | 0.23.13 | Joined | Newer / older / same better |
|---|---|---|---|---|
| All | 79 | 6.64 | 6.98 | 39 / 10 / 30 |
| Phone | 62 | 6.72 | 6.90 | 26 / 10 / 26 |
| Laptop | 17 | 6.36 | 7.29 | 13 / 0 / 4 |

A check marker had 14 of them with the sides swapped: the same verdict in 13, the opposite in 1.

**Older judged better, 10 pairs, one cause:** buttons drawn 44 px high where only the press had to be. A table's header was nearly two rows high (chat table 2, message actions 1, study sheet 2); the picked button in a study set ran over the edges of its 36 px bar (deck 2, quiz 1, and the sheet); the zone library's chips and page numbers filled the screen (2). Each now keeps its old size, or near it, and takes the press around it (`.mz-hit`). Measured with a finger's reach: header 45 px, study buttons 44, page numbers 44, chips 38 (they were 44).

**The five weakest phone screens, and the chat menu.** Marked by fresh markers against the page before this round; the approval cards and tables a second time, after a second fix.

| Phone screen (2 pairs each) | Before | Now | Newer / older / same | What changed |
|---|---|---|---|---|
| Sidebar at 150% text | 5.50 | 7.00 | 2 / 0 / 0 | the drawer is a little wider with large text (at the normal size nothing changes on a 390 px phone; a 360 px one gets 14 px more), and the three tab names fit |
| Two approvals, opened | 5.83 | 6.50 | 2 / 0 / 0 | shorter cards, the time left in one place |
| The agent wants to ask something | 5.00 | 7.33 | 2 / 0 / 0 | the question and its answers in words, not JSON |
| Automations | 6.17 | 6.67 | 2 / 0 / 0 | actions in line, the address quieter |
| An approval opened to all it sends | 6.33 | 6.50 | 2 / 0 / 0 | a field to a line |
| A chat's menu | 6.83 | 7.83 | 2 / 0 / 0 | whole on the screen, Archive and Delete too |

Every changed phone screen, last marking of each: against before, 26 pairs, 6.29 to 6.93, newer better 20, older 2, same 4; against 0.23.13, 25 pairs, 5.93 to 6.63, newer better 15, older 0, same 10. The 2 are the zone library, where one marker liked the taller chips for touch at the same score (6.67); against 0.23.13 another preferred the new in both. On a laptop, 4 pairs, 5.92 to 6.71, 3 / 1 / 0; the 1 (two approvals, opened) was the time left standing in two places, fixed since and not marked again. A check of 10 with the sides swapped agreed in 7, the opposite in 2.

A first try made the words of every approval smaller and lost four pairs, so only the bar's are. Tables with a 36 px header lost to 0.23.13 in 5 of 6, so the header is a row high.

**Weakest now, phone:** an approval opened to all it sends 6.50, an approval with no plain words 6.50, two approvals opened 6.50, Automations 6.67, the zone library 6.67.

**Left.** At 175% text on a 390 px phone the tab names are still 3 or 4 px short. The two decisions of round 37 stand; a question that needs an approval first now at least reads as one.

**Limits.** Stills only, Chromium, a mock model, made-up data. No real phone, no 4K, no motion.

## Round 39: the weakest approval screens, and the menu under the finger (26 Dec)

Seven approval screens (T334), 390 px with touch and 1600×1067 at 1.5×, dark and light, the same made-up data and mock model. The new page against the page before this round (230d2d74), and against 0.23.13 (d99d414d), each by a fresh marker, six criteria. **Scores compare only inside each marking.**

| Marking | Pairs | Older | New | Newer / older / same better |
|---|---|---|---|---|
| Against 230d2d74 | 28 | 5.95 | 6.77 | 28 / 0 / 0 |
| Phone | 14 | 5.85 | 6.76 | 14 / 0 / 0 |
| Laptop | 14 | 6.05 | 6.79 | 14 / 0 / 0 |
| Against 0.23.13 | 28 | 5.32 | 6.96 | 28 / 0 / 0 |

A check marker had 12 of the first 28 with the sides swapped: the same verdict in all 12.

| Screen (2 pairs each) | 230d2d74 | New | 0.23.13 | New | What changed |
|---|---|---|---|---|---|
| Phone: an approval opened to all it sends | 5.17 | 6.50 | 3.83 | 6.17 | a named field to a row instead of JSON, an id with its name, more of the page while it is open |
| Phone: an approval with no plain words | 5.50 | 6.83 | 5.00 | 7.00 | the same list |
| Phone: two approvals, opened | 5.00 | 7.00 | 4.67 | 7.33 | the whole page, each card with its own time and nothing above repeating it |
| Laptop: two approvals, opened | 5.83 | 6.83 | 4.83 | 7.00 | the time left stands once a card; the words in lines |

The list leaves nothing out: every value is whole, text that would read as something else (a number, nothing, a space at its end) keeps its quotes, and two names that would read alike stay as they were sent.

**The menu under the finger.** Round 38 slid a tall menu over the point it opened from. A second tap 120 ms after the first on a chat's "⋯" at 390 px then pressed a line of the menu in 9 of 13 rows (Delete in 3, Archive and Lock among the rest), and in 4 of 13 in 0.23.13, which had the fault too. Now 0 of 13, and the menu stays open. The shared menu (`Popover.tsx`) drops a press within half a second and 20 px of the one that opened it; a quick press on any other line still counts. Boards, and a mouse double click at laptop size, pressed nothing before or after. By keyboard a chat's menu began on "Include in Everything", so two Enters switched it; it begins on the first line now.

**Weakest now, phone, in this marking:** a calendar approval 6.33 (one of its two pictures had reminders over the chat, on both sides), an approval opened to all it sends 6.50.

**Left.** A second tap more than half a second later counts as meant, wherever the menu is. The board's own right-click menu is another part and was not changed. The order of Approve and Deny and the amber strip wait for the user.

**Limits.** Stills only, Chromium, a mock model, made-up data. No real phone, no 4K, no motion.

## Round 40: the board's menu under the finger, and the six weakest screens (26 Dec)

T338. 390 px with touch and 1600×1067 at 1.5×, dark and light, the same made-up data and mock model. The new page against the page before this round (0a3b053a), and against 0.23.13 (d99d414d), each by a fresh marker, six criteria. **Scores compare only inside each marking.**

| Marking | Pairs | Older | New | Newer / older / same better |
|---|---|---|---|---|
| Against 0a3b053a | 29 | 6.05 | 6.79 | 26 / 2 / 1 |
| Phone | 15 | 6.00 | 6.77 | 12 / 2 / 1 |
| Laptop | 14 | 6.11 | 6.81 | 14 / 0 / 0 |
| Against 0.23.13 | 29 | 5.78 | 6.97 | 25 / 2 / 2 |

A check marker had 12 of the first 29 with the sides swapped: the same verdict in all 12.

| Screen (2 pairs each) | 0a3b053a | New | 0.23.13 | New | What changed |
|---|---|---|---|---|---|
| Phone: Help, searched | 5.17 | 7.67 | 4.50 | 7.67 | two lines of each topic with the words marked, not every topic opened whole |
| Laptop: Help, searched | 5.33 | 7.67 | 4.67 | 7.50 | the same |
| Phone: two notices | 5.67 | 6.50 | 4.67 | 6.50 | a one-line notice is one line tall, and both stand below the chat's head |
| Laptop: a zone's More options, JSON refused | 6.17 | 6.67 | 5.83 | 7.08 | code in the code font, a red edge on refused text, a fade under the header |
| Laptop: the Goals window opened on the Grid | 6.17 | 6.50 | 6.33 | 6.67 | a fade at its foot, not a control cut in half |
| Laptop: study review, the question | 6.00 | 6.67 | 6.33 | 7.00 | the question in the middle, the keys said once |
| Laptop: study review, the answer | 6.00 | 6.67 | 6.17 | 7.00 | the same |
| Laptop: an approval opened to all it sends | 6.50 | 6.67 | 4.00 | 7.33 | a taller box on a tall window; nothing left out |
| Phone: reminders with an approval waiting | 5.33 | 6.50 | 4.67 | 6.00 | below the approval bar |

**The loss.** Adding an MCP server on a phone was marked worse than both (6.67 to 6.50, and 7.33 to 6.67): the code font made the example command too long for its field. Hints in code fields are in the app's font again, and only what is typed is in the code font. Marked again by two fresh markers, 3 pairs each: level with 0a3b053a in all 3; against 0.23.13, 2 better and 1 level.

**The board's menu under the finger.** A long press or right click near an edge moves the menu to stay inside the board, so it can come up under the finger. Real touch and pen events, a second tap 120 ms after the first, 10 places on a laptop and 11 on a phone, in ring and list form. Places where a line nobody chose was pressed:

| | Before | Now |
|---|---|---|
| Touch, laptop, on paper / over notes | 5 / 5 | 0 / 0 |
| Pen, laptop, on paper / over notes | 2 / 3 | 0 / 0 |
| Touch, phone, on paper / over notes | 6 / 7 | 0 / 0 |
| Pen's barrel button, over notes | 1 | 0 |
| Mouse, right click then click, over notes | 1 | 0 |

Letting go of the long press, the sub-menus and the way back pressed nothing wrong before or after. It uses the shared menu's rule (`useDropOpeningPress` in `Popover.tsx`). That rule had a fault of its own: by touch the browser reports a click nearer to what it hit than the finger was, so a quick press on the next line, 26 px away, could be dropped. It is measured from where the finger went down now, in chat menus too.

**Weakest now, in this marking:** reminders and notices on a phone, a zone's page on a phone, and the Goals window on the Grid, all 6.50.

**Left.** Three reminders at once still cover much of a phone's chat. The Goals window opens shorter than its form. Four panes, a meeting's board and a notebook over its board wait for the user.

**Limits.** Stills only, Chromium, a mock model, made-up data. No real phone or pen, no 4K, no motion.

## Round 42: the screens changed after round 41 (26 Dec)

T357. Goals (page, list, home, on a board), a lead's chat with helpers waiting for the plan limit, the lock dialogs, Undo after a delete, the sync page and old command results. 1600×1067 at 1.5× and 390 px with touch, dark, light for part of them, the same made-up data and mock model on 0.23.13 (its own page) and on the branch at 7a418b5d. Two fresh markers, six criteria. **Scores compare only inside each marking.**

| Marking | Pairs | Older | New | Newer / older / same better |
|---|---|---|---|---|
| All | 60 | 6.79 | 7.20 | 39 / 10 / 11 |
| Phone | 31 | 6.80 | 7.12 | 19 / 7 / 5 |
| Laptop | 29 | 6.78 | 7.28 | 20 / 3 / 6 |

**Older judged better, 10 pairs.** The lock dialog in a browser (4), a text block where 0.23.13 showed two choices that did not work; the Undo notice on a phone (2), over the home heading; the delete-a-project words (2), "Removes" for "Permanently removes", which is right since it can be undone; the sync page (2), a large notice.

**Mended, and marked again** by two other fresh markers.

| Screen | Pairs | Against this round's start | Newer / older / same | Against 0.23.13 | What changed |
|---|---|---|---|---|---|
| Lock chat in a browser | 4 | 6.75 to 7.25 | 4 / 0 / 0 | 6.92 to 7.17, 4 / 0 / 0 | a short line and a small one, where one long sentence stood |
| Sync page, what the computer lost | 2 | 6.17 to 6.83 | 2 / 0 / 0 | 7.00 to 7.17, 2 / 0 / 0 | the notice is in the settings' small type |
| Old command results | 4 | 7.00 to 7.17 | 4 / 0 / 0 | new | "a chat uses them, or a locked chat might" |

A try at the helpers' waiting lines (buttons beside or under the words) lost, 0 / 5 / 1, and was taken back; only the time now stays in one piece, not marked again.

**Weakest now:** a board far out 4.67 and close up 5.42 (titles cut to "…", the same in 0.23.13), the Undo notice on a phone 6.33.

**Needs a decision, not built**
- The Undo notice on a phone covers the top of the home screen. Put it at the foot, over the message box?
- A goal's plan says "Model the worker zone's" under every item. Show the model only where it differs?
- A goal waiting for its provider says "Running" on its page and card; only the list says it waits. Say "Waiting"?
- A question about a failed item carries Try again beside Send; the markers read it as two answers.
- In the sidebar a chat's sub-agents begin further left than the chat's own title.

**Limits.** Stills only, Chromium, a mock model, made-up data put into the database; the goals were frozen so both versions showed the same. The phone's sync states, old command results and the study-set question were answered by the test page. The app's own lock dialog is the new page told it is not remote. No real phone, no 4K, no motion.

## Round 43: what round 42 found (26 Dec)

T362. Waiting goals say so everywhere; a plan names a model only where it differs; the phone's Undo notice at the foot; Try again on its own line; sidebar sub-agents under their chat; card names get a second line. Same made-up data on one instance, the page at the round's start (f3085d35) and after, 1600×1067 at 1.5× and 390 px with touch, dark, light for some. One fresh Sonnet marker, pictures and rubric only, six criteria (the marker wrote its file with a script, not the Write tool).

| Marking | Pairs | Before | After | Newer / older / same |
|---|---|---|---|---|
| All | 42 | 6.53 | 7.03 | 31 / 0 / 11 |
| Phone | 21 | 6.48 | 7.06 | 16 / 0 / 5 |
| Laptop | 21 | 6.59 | 7.01 | 15 / 0 / 6 |

Board far out 4.75 to 5.92, close up 5.50 to 5.83, fitted 6.75 to 7.42, waiting goal 6.00 to 7.29. Nothing taken back. **Weakest still:** the board close up (the view lands among cut cards under the toolbar, and step rows in a goal's frame end in "…").

A 60-card board, pan and zoom (grid-trial.mjs, laptop, three runs each, in turn): p95 and p99 the same within the runs' spread.

**Limits.** Stills, Chromium, a mock model. No real phone or iOS keyboard, no 4K. Retry waits (provider down, plan limit) live in the engine's memory, so the pictures show the disk and question waits; the others are covered by tests of the shared helper.

## Round 45: screens seldom or never marked (27 Dec)

T387. 39 screens, most never marked: the plan in its tab, People and topics, goals failed and finished, the replay, import settings, the lock dialogs, the quick window, three approvals waiting, a failed automation, a write-up, study sheets, and Settings for MCP, limits, usage and data. Same made-up data on one instance, the page at the round's start (51533375) and after, 1600×1067 at 1.5×, 390×844 with touch, dark and light; three screens at 4K. One fresh Sonnet marker, one mark a pair, pictures and rubric only, six criteria. 50 pairs of changed screens and 9 of unchanged ones, as a check on the marker.

| Marking | Pairs | Before | After | Newer / older / same |
|---|---|---|---|---|
| All | 59 | 6.30 | 6.82 | 46 / 0 / 13 |
| Phone | 26 | 6.13 | 6.71 | 20 / 0 / 6 |
| Laptop | 30 | 6.47 | 6.93 | 23 / 0 / 7 |
| 4K | 3 | 6.17 | 6.61 | 3 / 0 / 0 |

All 9 unchanged pairs were called the same. Replay 5.08 to 6.25, MCP 5.53 to 6.13, the waiting plan 5.87 to 6.70, a person's page 6.00 to 7.04, import 6.29 to 7.17, an automation's history 6.17 to 7.00. Nothing taken back. MCP on a phone and the usage limits changed too little to be told apart; one limits sentence was shortened after the marking.

**Weakest still:** MCP (a server's error is still its raw output, and buttons wrap on a phone), the replay (faint small rows, an empty right half), an automation's form (long and flat).

**Needs a decision, not built**
- The sidebar says "8:34" where the rest of the app says "08:34". Use "08:34" there too?
- The goals list is in order of the latest change. Put goals with a question for you first?
- A waiting plan's card fills its tab to the foot, so on a tall window there is a large gap above Approve. End the card after the last step? Approve would then move with the plan's length.

**Limits.** Stills, Chromium, a mock model, made-up data. One marker, one mark a pair, so half a point on one screen means little. No real phone, no real window, no motion.

## Round 46: the newest build against 0.23.14, marked blind (29 Dec)

T466. 0.23.14 (cd6efe9e) and the joined build (60233ad0), the same made-up data and mock model. 1600×1067 at 1.5× and
390 px with touch, dark and light; boards, panes and home also at 4K. About 100 screens and states shot on each; a
about half came out the same to the pixel or nearly. Two fresh Sonnet markers, one mark a pair, pictures and
rubric only, six criteria, sides by lot.

| Marking | Pairs | 0.23.14 | Newest | Newer / older / same |
|---|---|---|---|---|
| All | 92 | 6.99 | 7.62 | 73 / 10 / 9 |
| Laptop | 46 | 7.11 | 7.67 | 35 / 5 / 6 |
| Phone | 43 | 6.86 | 7.60 | 36 / 4 / 3 |
| 4K | 3 | 7.11 | 7.06 | 2 / 1 / 0 |

**Older judged better, 10 pairs.** Dictation in a browser (3, a long new paragraph); the Add menu (3: two were a fault
of the test, taken and marked again, newer better in both; one the shorter "Find…", kept from T410); a phone's
automation lines cut with "…" (1); the quick window without "Esc to hide" (1, gone at the window's own 640 px since
round 45); a board zoomed in (1, the toolbar over a card, as before); goal names beside their cards far out at 4K (1,
shipped on purpose).

**Fixed, and marked again** by two other markers, before and after on the newest build: 34 pairs, 7.54 to 8.04, newer
better 22, older 0, same 12.

- Dictation in a browser says it in one line; the quick window shows "Esc to hide" again (hidden only on a phone).
- A phone's automation detail takes up to two lines; Everything's counts wrap instead of ending in "…".
- **Always allow** and **Never allow** wrap together. A chat says "1 from the board can't go with your message"
  where it said "1 can't go".
- A board's "Not saved yet" box stands below the "needs you" pill instead of over it.
- A question Everything couldn't answer says why in the app's words, not the provider's raw error.

**Six weakest of the newest build** (a third marker, its pictures alone): Everything's raw error and "1 can't go",
fixed above; a goal page and a phone board that were faults of the test (a goal that isn't there; a zoom onto empty
paper); and a board zoomed far in (toolbars over cards) or far out to 8% (tiny cards), left.

**For you to say**
- Far out at 4K, goals are named beside their cards. The marker liked the names inside better.
- The Add menu's search says "Find…". Both markers preferred "Find something to add", which didn't fit docked.

**Left, small.** On a phone: a chat card on the Grid cuts "A plan is waiting for you"; one icon under a quick answer
wraps alone; the API page's example leaves a "\" alone on a line.

**Limits.** Stills, Chromium, a mock model, made-up data; one mark a pair. No real phone or window, no motion, pen or
hover. Not shot: an automation's frame, review cards and a self-filling frame on a board, Export on a phone, searched
Help. The first run differed by under 0.2% and was not marked. The fixes were shot through the dev server.
