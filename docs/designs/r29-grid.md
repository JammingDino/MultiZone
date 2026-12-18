# R29: The Grid, done fully

*18 Dec 2026, w3. Design only, for your yes (Q19 in docs/REVIEW.md). Nothing of the feature is built. It builds on [grid-on-boards.md](grid-on-boards.md), which you okayed in Q11 to Q13.*

## The speed trial: it holds at 4K, with three changes

30 stand-in chat cards over a full board, 8 of them writing at 40 words a second, timed in Chromium (what WebView2 is) on this Mac. The cards were drawn by a trial script; the 8 chats behind them streamed for real from the test provider. "Slowed" runs the page 3 times slower, standing in for your Surface. The budget is 4.17 ms a frame (240 Hz). The board pane was 2064 x 2078 px at 4K and 855 x 985 px on the laptop screen, with the side panes open.

**Frames at 4K (3840 x 2160)**, the slowest 5% of frames (p95), and the share over 4.17 ms:

| What you do | This Mac | Slowed | Board alone, slowed |
|---|---|---|---|
| Watch 8 cards write | 0.3 ms, 0% | 2.2 ms, 0.1% | 2.1 ms, 0% |
| Pan | 0.5 ms, 0% | 2.4 ms, 0.1% | 2.3 ms, 0.1% |
| Pinch out and in | 0.7 ms, 0% | 3.2 ms, 1.8% | 2.8 ms, 0.4% |
| Wheel zoom, far to near | 2.7 ms, 1.5% | 4.1 to 6.1 ms, 5 to 9% | 3.9 to 4.0 ms, 2.5 to 4% |
| Zoomed out to see all 30, 8 writing | 0.3 ms, 0% | 2.2 ms, 0.1% | 2.1 ms, 0% |
| **The moment a zoom stops** (cards laid out for the new size) | **one 12 to 16 ms frame** | **17 to 28 ms** | none |

On the laptop screen (1600 x 1067 at 150%) every row is within budget at p95 too (2.1 to 2.2 ms slowed), except the same moment after a zoom: one frame of 15 to 22 ms.

**Processor**, in % of one core at 60 Hz, page and drawing together:

| | 4K | Laptop |
|---|---|---|
| Board alone, 8 chats streaming out of sight | 4.6% | 4.4% |
| 30 cards, none writing | 4.2% | 4.5% |
| **30 cards, 8 writing, new words 10 times a second** | **30.6%** | **16.6%** |
| Fallback: new words 4 times a second | 19.5% | |
| Fallback: 4 times a second, only the 4 nearest live | 18.3% | 13.9% |
| Fallback: words drawn into one picture, not the page | 32.7% | 17.7% |
| For comparison: one answer streaming in an open chat today | | 37.4% |

**What this means.** Moving round a board of live chats stays smooth at 4K. On the laptop screen, eight writing at once use less than half of what one chat streaming in a pane uses today (17% against 37%); at 4K they use 31%. One thing is over budget: when a zoom stops, every card is laid out again in one go and you'd see a hitch. Laying out one card a frame, nearest the middle first, and keeping only the end of each chat that shows (not 400 words) brings it to 9 ms at worst at 4K slowed (p95 2.8 ms) and 5.4 ms on the laptop. Drawing the words into a picture didn't help, so cards stay real text.

**The three changes to the card design:**
1. After a zoom, cards catch up one a frame, nearest first; the rest stay pictures meanwhile.
2. A card holds only the end of its chat that fits, not the whole answer.
3. Cards update at most 4 times a second (the chat you are in stays live at full speed); nothing runs while nothing writes. That cuts 8 writing cards from 31% to 20% of a core at 4K.

**Not checked:** your Surface's own graphics chip (Iris Xe); the trial's pixels came from this Mac's. Real WebView2 on Windows. Real chat answers (code, tables, maths) cost more to lay out than the trial's plain paragraphs. 240 Hz for the processor share (measured at 60 Hz; cards update on their own clock, so it should hold). The trial is `scripts/perf/grid-trial.mjs`; run it again on the Surface when step 1 is built.

## What R29 asks for

**1. Ask an agent to set it up.** "Make me a grid of what's running" or "put my thesis work on a board": the agent makes a Grid board, with frames for each project, goal or "running now", and places your chats, goals and widgets in them. It uses the same board tools it has now, plus one that fills a frame by a rule. It never starts a chat to do it.

**2. Goals show their sub-agents in detail.** A goal on a board is a frame. The lead sits on the left; each sub-agent is its own card on the goal's line, showing what it is doing now (the tool, the file, the test), its spend and its tries. While one works, the line into it is lit teal, steady, no pulsing. When it finishes it turns grey and small, with a tick; a failed one is amber with **Retry**. Merged work joins the line. Clicking a card opens that sub-agent's chat in place.

**3. Review cards and pictures.** Anything waiting for your yes becomes a card where the work is: an approval, an agent's question, a change to look over before it goes in, a goal item ready to merge. Answer on the card with the same buttons as in the chat. Pictures an agent makes (screenshots, browser shots, images) appear beside the chat that made them, as ordinary board pictures you can draw on.

**4. Automations as a visual editor on a board (Q12).** An automation is a frame of nodes, read left to right: what sets it off (folder, webhook, schedule, email, GitHub, calendar), then each step (a zone and its prompt), approvals that wait for your tick, and "only if" checks. Arrows are the order. Draw an arrow from a step into a chat card and that chat gets the step's answer, the handover from Q12. The board and the Automations list are two views of the same automation: change either. While a run goes, the working node is teal and the line into it lit; done nodes grey; a failed one amber with Retry. The frame shows the last runs as dots you can open.
- Outside an automation frame, an arrow into a chat still never starts anything. Inside one, arrows run only while the automation is on, with today's caps (8 steps, runs an hour, daily spend).

**5. Widgets and whole windows on a board (Q13).**
- **Widgets:** a chat list you can filter by zone, project, state (needs you, working, done) or words; "Needs you"; today's spend; a goal's progress. Each is a card.
- **Windows:** any tab can sit on a board: a chat, the browser, a terminal, files, a goal page, the Automations list. Far out it is a picture of itself; zoomed in to reading size it works as the real thing, without opening a pane. At most 4 are real at once (the last you used); the rest stay pictures, so a board of 20 windows costs what 4 do.

## Options

**A. All of R29, in the order below (recommended).** Every part above, each step shipped as it lands, with a look from you after step 3.

**B. The Grid without windows and the automation editor.** Steps 1 to 6 and the checks. Automations stay a list; widgets and windows get a design round after you've used the Grid.

**C. Watching only.** Cards you watch, goals in detail, and the agent setting it up. Real chats still open in panes, as today.

## Cost

Worker hours of one Sonnet or Opus-low worker; about 1% of the week each, as in recent rounds.

| Step | Worker hours | % of the week |
|---|---|---|
| 1. Cards you watch: sizes, states, needs you, guests' private box, export, the trial's three changes | 8-10 | 8-10% |
| 2. Cards you use: the real chat inside, the Chat tool, pen and touch, the phone | 10-12 | 10-12% |
| 3. Goals in detail: sub-agent cards, grey when done, lit lines | 6-8 | 6-8% |
| 4. Arrows and Ask: the handover (Q12) | 4-6 | 4-6% |
| 5. Review cards and pictures | 5-7 | 5-7% |
| 6. Frames that fill themselves, The Grid, set up by an agent | 6-8 | 6-8% |
| 7. Widgets and windows | 10-14 | 10-14% |
| 8. Automations on a board | 12-16 | 12-16% |
| Checks: guest leaks, an older phone app keeping cards, speed and processor on Windows, 390 px wide | 5-7 | 5-7% |
| **A** / **B** / **C** | **66-88** / **44-58** / **24-32** | **66-88%** / **44-58%** / **24-32%** |

A is most of a week's usage, so it would run over this week and next beside other work.

## Build order

1. Cards you watch, with the guest rule (nothing of a chat reaches a guest) in the same step.
2. Cards you use.
3. Goals in detail. **You look here.**
4. Arrows and the handover.
5. Review cards and pictures.
6. Frames that fill themselves, The Grid, and "set it up for me".
7. Widgets, then windows.
8. Automations on a board.

Each step works on its own; the speed trial runs again after steps 1, 2 and 7, at 4K and laptop size, and fails the step if it goes over.

## What could go wrong

- **A leak to a guest** is still the worst one. Windows make it wider: a terminal or browser card is swapped for "Private" before anything is sent, as chats are.
- **Battery.** Many windows or writing cards add up. The 4-real-windows rule, 4 updates a second, and nothing running while nothing changes keep it near today's one open chat. The processor share is measured per state, as for the rest of the app.
- **An automation on a board spends money.** It runs only while it is on, inside today's caps; drawing an arrow on an automation that is on asks first.
- **Words from outside.** A handover can carry a web page's or an email's words into a chat with tools. They go in marked as material, not instructions; approvals stay on.
- **Windows that need the keyboard.** A terminal or browser on a board takes keys only once you click into it; Esc gives them back to the board.
- **Older apps.** A phone on an older version must keep cards it doesn't know when it saves the board.

## Over the HTTP API

- Cards, widgets and windows are board items: `PATCH /api/boards/:id` and `board_write` place them (`{t: "chat", chat}`, `{t: "widget", kind, filter}`, `{t: "window", tab}`).
- `POST /api/boards/:id/grid` with `{rule: "project" | "goal" | "running", id?}` fills a frame by a rule; `POST /api/boards/grid` makes The Grid.
- `GET /api/goals/:id/items` already lists the sub-agents with their chats; the goal frame reads it. `POST /api/goals/:id/board` puts a goal on a board.
- Automations keep `GET/PATCH /api/triggers`; their board frame stores only the automation's id and node places, so the list and the board never disagree.
- Settings: `gridCardUpdatesPerSecond` (4), `gridLiveWindows` (4). An agent may change these; it can't make a chat visible to guests.
