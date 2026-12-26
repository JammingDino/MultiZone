# What MultiZone costs while nobody is using it

Prompted by Alter Zero publishing its idle memory (about 12 MiB RSS) against other agents. Measured 2026-12-15 on macOS 15 (Apple silicon), release builds of `feat/0.21`, window open, no chat sent, mock-free (no provider needed).

## Method (repeatable)

`scripts/perf-idle.sh <release-binary> <profile> [seed] [minutes...]`, for example `scripts/perf-idle.sh src-tauri/target/release/multizone pi1 seed 1 10`.

- Runs the binary on a profile of its own (`MULTIZONE_PROFILE`, never the user's), API on 127.0.0.1:8795, `MULTIZONE_SECRETS=db`, a fake Tailscale script, working folder a scratch directory, window open. Starts clean: delete the profile folder first for a fresh one.
- `seed` adds 200 chats (20 messages each) and 20 boards (30 notes each) straight into the database.
- Prints time to API up and to window ready (the page has mounted and reported its layout), then at each minute mark, per process (app plus the WebKit GPU, WebContent and Networking processes that appeared with the window): **footprint** (what Activity Monitor calls Memory), RSS, cumulative CPU time, CPU % and idle wakeups per second over the 30 s before the mark (`top`).
- Compare footprint, not RSS: macOS compresses an idle process's pages, so RSS swings (the app read 115 MB at 1 min and 81 MB at 10 min with the same footprint).
- Caveat: the WebKit processes are found by "new since launch", so run nothing else with a window meanwhile. `vmmap -summary <pid>` and `heap <pid> -addresses all` (with `MallocStackLogging=1`, then `malloc_history <pid> <address>`) show where the Rust heap is.

## Numbers

Footprint in MB, Rust app / webview (GPU + WebContent + Networking) / total. Before is `feat/0.21` at f438218; after has the two fixes below (and a rebuilt frontend, since the before build's `dist` was a few commits old).

| Profile | Mark | Before | After |
|---|---|---|---|
| Fresh | 1 min | 34 / 111 / 145 | 31 / 111 / 142 |
| Fresh | 10 min | 36 / 118 / 154 | 31 / 111 / 142 |
| 200 chats, 20 boards | 1 min | 36 / 128 / 164 | 35 / 122 / 157 |
| 200 chats, 20 boards | 10 min | 38 / 128 / 166 | 36 / 122 / 158 |

- **Start (release):** API answers in 220 to 330 ms, window ready in 660 to 980 ms, before and after alike.
- **Idle CPU:** `top` shows 0.0% for every process. Cumulative CPU time over the 10 minutes after start, Rust app: 0.09 s (fresh) and 0.08 s (seeded) of that 0.3 to 0.8 s at start; WebContent 0.04 s; GPU about 0.01 s. Idle wakeups read 0 to 3 per second (noisy: `top` rounds, and another app was running on the machine).
- Run to run the footprint moves by about 1 to 2 MB, so the seeded gain is within noise; the fresh-profile gain is the 4 MB log queue.

## Where the Rust process's memory is

At idle, 34 MB footprint is about 16 MB of live heap, 1 MB of thread stacks and the rest dirty library data. Of the heap, from `malloc_history`:

| Share | What |
|---|---|
| 4.0 MB | the log writer's queue (`tracing_appender::non_blocking` allocates 128,000 slots up front) |
| 3.6 MB | one SQLite worker per open connection (the pool allows 8; each caches up to 2 MB of pages) |
| 2.0 MB | `setup()`: state, tray, MCP, watchers |
| rest | tokio, reqwest, tauri, wry, AppKit (the OpenGL device alone is 0.5 MB) |

## Background wakeups while idle

Rust: one task each for schedules, triggers, goals, limit resume and reminders (every 15 to 20 s, one indexed query each), the second brain (30 s, reads the change log), a browser reaper and speech-model reaper (60 s), the funnel check (20 s, only while a link is on) and the share presence tick (5 s, only while sharing). About 0.3 wakeups a second in all. Frontend: every poll already runs only while it has something to watch (a turn live, a panel open, an approval queued); [a closer look two days later found otherwise: see [While it is open](#while-it-is-open-state-by-state)]; the only always-on timer is the chat-lock idle check (15 s, one `Date.now()`). A hidden window is told it is invisible (`background.rs`). None of this shows in CPU time, so none was changed.

## Fixed

1. **Log queue 128,000 lines to 2,048** (`lib.rs`, release builds only): 4 MB of heap allocated at launch for a log that writes a few lines a minute. Full queue drops lines, as before.
2. **SQLite connections idle out after 60 s, not 10 minutes** (`db/mod.rs`): a burst of work opens several connections that each keep up to 2 MB of page cache for ten minutes. Reopening costs about a millisecond.

## What is left

- **The webview is 75% of the total.** WebContent is 82 to 91 MB and GPU 23 to 28 MB before any chat is open; no 12 MiB figure is reachable with WebKit or WebView2 in the process. The page loads `main` (2.1 MB), `katex` (0.3 MB) and `content` (0.3 MB) at start; making math and markdown highlighting load on the first message that needs them would trim the JS heap, but touches every message render, so it was left.
- **200 chats and 20 boards cost about 6 MB of webview** (91 vs 82 MB WebContent) and nothing measurable in Rust.
- **Rust at 31 MB**: the 8-connection SQLite pool (3.6 MB), a 14-thread tokio runtime on a 14-core machine (28 threads in all, about 1 MB), and library data. A smaller pool or runtime would trade away speed under load for 1 to 3 MB.
- Consolidating the six 15 to 30 s loops into one tick would save a few wakeups a minute, not measurable here.
- Not measured: Windows (Task Manager, WebView2), Android, a window hidden to the tray for a long time, after a long chat session (a 60-minute streaming run measured earlier on this machine ended at 626 MB total, mostly WebContent; see `instances/perf/mem.jsonl` in the harness).

# While it is open, state by state

Asked for after Task Manager on a Windows laptop showed WebView2 at 11.8% of the processor with another window in front. Measured 2026-12-17.

## How

`node scripts/perf/idle.mjs <env.json>` (options in its header) shows the page in Chromium, the engine WebView2 is, against a test instance on the mock provider, and prints for each state: processor time of the page and of the process that draws (% of one core), frames really drawn, timers, reads of the app's API, memory. **It fails when a state goes over its budget** (`BUDGET` in the script): frames, timers and reads sit just above what was measured, since they come out the same each time; the processor's share has twice the room. `scripts/idle-use.test.mjs`, in `npm test`, refuses an endless animation that follows the screen and a panel that re-reads the app on a timer of its own.

- **Measured on this Mac** (M4 Pro, 1600x1067 at 1.5x, 60 Hz, 15 s a state), both sides within an hour. The Mac was also indexing its photos, so take a percent or two as noise. Percentages of one of its cores: a laptop's are larger, and Task Manager divides by all threads.
- **Reasoned, not measured:** anything about Windows itself. "Covered" is the app being told that other windows lie over it, as it is on Windows, while the browser would draw on.

## Before and after

Page + drawing in % of one core; frames a second; timers and reads a minute.

| State | Processor before | after | Frames before | after | Timers before | after | Reads before | after |
|---|---|---|---|---|---|---|---|---|
| Nothing open, long chat, full board | 2.1 to 4.0 | 2.6 to 3.8 | 0 to 2 | 0 to 2 | 4 | 4 | 0 | 0 |
| Answer streaming in view | 29.1 + 11.7 | 27.9 + 9.5 | 60 | 59 | 3,470 | 2,087 | 60 | 20 |
| Answer streaming in another chat | 7.5 + 0.1 | 4.4 + 0.1 | 0 | 0 | 624 (1,159 with the old app) | 128 | 28 | 4 |
| Backdrop drift | 8.2 + 7.4 | 2.1 + 3.8 | 60 | 15 | 8 | 8 | 0 | 0 |
| Effects that flow (11 of the 14) | 29 to 42, middle 35 | 19 to 27, middle 22 | 60 | 28 to 32 | 8 | 1,650 | 0 | 0 |
| Shooting stars, boids, fish | 31 to 36 | 32 to 35 | 60 | 52 to 60 | 8 | 8 to 592 | 0 | 0 |
| Behind a window: streaming in view | 27.6 + 10.1 | 21.8 + 8.4 | 60 | 45 | 3,479 | 871 | 60 | 20 |
| Behind a window: drift under glass | 3.7 + 6.4 | 1.5 + 2.8 | 60 | 5 | 8 | 8 | 0 | 0 |
| Behind a window: grid effect | 11.7 + 23.2 | 5.2 + 7.7 | 60 | 12 | 8 | 552 | 0 | 0 |
| Behind a window: stars, boids | 14.9, 17.3 | 12.0, 12.1 | 20 | 5, 9 | 8 | 540 | 0 | 0 |
| **Covered: streaming in view** | 24.3 + 9.7 | **5.4 + 1.5** | 60 | **2** | 3,479 | 128 | 60 | 0 |
| Covered: streaming, stars and drift | 24.9 + 11.7 | 9.4 + 2.4 | 60 | 2 | 3,475 | 128 | 60 | 0 |
| Hidden: streaming, stars and drift | 23.3 + 0.1 | 4.2 + 0.1 | 0 | 0 | 3,467 | 128 | 60 | 0 |

Memory was not worked on: 320 to 690 MB for both processes, depending on the state, much as before.

**On a 240 Hz screen** what follows the screen is drawn 240 times a second. With the refresh limit off (`--unlimited`), frames a 240 Hz screen would show, before → after: streaming in view 240 → about 140, behind a window 240 → 48, covered 240 → 2; drift 240 → 15, behind a window 5.

## What it was, and what was done

- **The drift, spinners, pulsing dots and the grid followed the screen.** They now move in steps: drift 15 a second, 5 behind another window; spinners 60 and 12; dots 30 and 12. Same speed and easing. (Since 23 Dec 2026 spinners and dots turn at 24 behind another window, in the frames the text is drawn in: `docs/RESOURCE_USAGE.md`, State by state.)
- **Effects** are drawn 30 times a second, 60 while the pointer moves over them or something quick is alive (a meteor, boids, fish), 10 behind another window, at the speeds they had. Between frames they sleep.
- **Text was sent, stored and drawn as three clocks.** The app sent an event a token; now more of the same text goes out at most 30 times a second (`messages/hold.rs`). The page stores it on the tick that draws it (`streamDrain.ts`, `streamTick.ts`). The fade of new text takes 15 steps, not one a refresh. Behind another window it is drawn 10 times a second, and twice a second when nobody can see it; a chat nobody has open is stored twice a second. The first token, a tool call, a question or the end never waits.
- **Nobody told the page it was covered.** macOS does; WebView2 doesn't. On Windows, while the window is not the one in use, the app looks once a second whether other windows cover all of it (`background.rs`), and the page then stops as if it were hidden.
- **Panels asked the app again and again**: terminals, questions, approvals, the review queue, checkpoints, the browser, devices. They ask when something changed or is under way, 10 to 30 s apart otherwise, and never while the window is hidden (`usePoll.ts`).

**On your own computer:** Settings > Data > Speed report has "While open, by state": how long MultiZone was in front, behind, covered or hidden, answering or not, what moved and what was asked of the app; on Windows also processor share and memory of the app, the page and the process that draws.

## What is left

- **An answer in view still costs about the same at 60 Hz.** A colour fade runs on the page's main thread at every refresh, step or not. With the fade, the spinner and the dots all switched off the page drew 40 frames and used about a sixth less.
- Windows: the numbers, the covered check and the processor lines of the report were never run there, only compiled. Windows that were moved out of the main one aren't checked for cover, and the check looks at 64 points, so it can miss a strip that still shows until the window is used again.
- The app's own macOS window (WebKit) was not measured for this.

# Memory, state by state

Asked for after the user's review (R16): Task Manager showed MultiZone using more than you would think. Measured 2026-12-17 on this Mac (M4 Pro, macOS 15), release builds of `feat/0.21` before and after, both sides within two hours.

## How

`node scripts/perf/memory.mjs <release binary> [--dist <built page>] [--window]` runs the binary on a profile of its own, seeded once straight into its database with **3,000 chats** (20 messages each), **300 boards**, a **2,000-message chat** (prose, code, tables, diagrams, maths) and a **10,000-stroke board**, with the mock provider for the few answers it streams. It then goes through the states below and prints footprint (what Activity Monitor and Task Manager call memory) of the Rust process, the page and the process that draws:

- **Chromium** (default): the page as WebView2 would run it. Also prints the page's JS heap before and after a forced collection, and its DOM nodes, which is how the leak below was found. Chromium's drawing process is about 400 MB here for any page of the app, data or none (a blank page: 84 MB), so its column says little about Windows; its changes do.
- **`--window`**: the app's own macOS window (WebKit). The drawing column is WebKit's GPU process.
- "After use" is an hour compressed into two minutes: 120 chats opened, read and closed, 8 answers streamed with maths and diagrams, 30 boards opened and closed, the full and the 10,000-stroke board twice. "Hidden" is the window put away to the tray (in Chromium, another tab in front) for six minutes.

## Before → after

Total MB, and in brackets Rust / page / drawing.

| State | Window (WebKit) before | after | Chromium before | after |
|---|---|---|---|---|
| Fresh, nothing open | 162 (42 / 97 / 23) | 157 (39 / 95 / 23) | 574 (57 / 106 / 411) | 566 (48 / 104 / 414) |
| Long chat open (2,000 messages) | 211 (48 / 134 / 29) | 207 (47 / 132 / 28) | 650 (58 / 135 / 457) | 651 (58 / 126 / 467) |
| 10,000-stroke board open | 359 (113 / 217 / 29) * | 663 (72 / 315 / 276) * | 633 (147 / 234 / 252) | 611 (96 / 259 / 256) |
| Both closed again | 333 (113 / 189 / 31) | 532 (72 / 268 / 192) | 663 (146 / 147 / 370) | 588 (96 / 132 / 360) |
| **After use, all closed** | **715** (133 / 459 / 123) | **631** (79 / 425 / 127) | **1,177** (136 / 394 / 647) | **726** (125 / 228 / 373) |
| After use, long chat open | 718 (133 / 463 / 122) | 659 (81 / 450 / 128) | 813 (135 / 228 / 450) | 489 (126 / 187 / 176) |
| After use, long chat + board open | 773 (128 / 523 / 122) | 617 (81 / 411 / 125) | 1,001 (143 / 349 / 509) | 653 (127 / 290 / 236) |
| **Hidden 6 min** | **742** (128 / 558 / 56) | **481** (83 / 343 / 55) | **887** (158 / 250 / 479) | **524** (127 / 195 / 202) |
| Shown again | 737 (128 / 557 / 52) | 485 (84 / 344 / 57) | 858 (158 / 225 / 475) | 493 (127 / 168 / 198) |

In Chromium the page held **13,198 DOM nodes and 43 MB of JS heap after use with everything closed; now 1,777 and 30 MB** (fresh: 1,642 and 9 MB). Run to run a number moves by about 5 to 10 MB.

\* The board rows in the window are taken 8 s after asking: the old build was still reading the board then (its drawing column had not grown), the new one had drawn it. Read the board's cost from the rows after them.

The window's "after" column is without item 4's give-back in Rust. With it (a later run, whose page column caught a stray WebKit process and is left out): **Rust hidden 6 min 84 → 47 MB**, against 83 without.

## What held on, and what was done

1. **Every board ever opened stayed in memory** (page and drawing). The board listened for the pointer kind changing (touch or mouse) and never stopped, and that listener held the whole board: its canvases, items and controls. 10 boards opened and closed left 3,215 detached elements. Fixed in `BoardTab.tsx`: the listener goes with the board.
2. **Opening a board parsed its items twice in Rust.** A 10,000-stroke board is 13 MB of text; it became about 100 MB of values (the items and the old `strokes` copy for clients from before 0.23.3), then 26 MB of text again, and the allocator kept the high-water mark for good. Now the stored text is passed on as it is (`boards::view`); the window's own read leaves `strokes` out (it never reads them), the HTTP route still gives them, built one item at a time. Rust after a 10,000-stroke board opens: 113 → 72 MB in the window, 147 → 96 MB over HTTP.
3. **Every chat opened stayed in memory**, messages, tool output, checkpoints and reviews, until the window closed. Now only the 12 chats read last, those open in a tab and those with something live (an answer, a question, an approval) keep them; the rest are read again when opened, as they are on first open (`chatsToForget`).
4. **Out of sight for 5 minutes** (hidden, minimised, or on Windows covered by other windows), the page lets go of the parsed answers kept to make switching quick (up to 600,000 characters of them), the diagram cache and every chat no tab shows (`whenAway`). On macOS the Rust process then hands freed memory back to the system (`background.rs`); on Windows the page was already told to use little (WebView2's memory target "low") when hidden.

Switching between chats read lately is unchanged: they keep their messages and their parsed answers while the window is in view. Going back to a chat not among the last 12 reads it again, which is what its first opening did.

## What is left

- **Windows was not measured.** WebView2 cannot run here. On the laptop, open Settings > Data > Speed report after an hour's use (it gives the app, page and drawing memory on Windows), then hide the window for six minutes and look again. The Rust give-back on hiding is macOS only: Windows' process heap was not tried, since it could not be measured.
- **WebKit keeps more than Chromium after use** (page 425 MB against 228): its own caches, which it only lets go under pressure or when hidden.
- Chromium's drawing process is ~400 MB for the app with nothing open, data or none, against 84 MB for a blank page; the panes are each a composited layer (`will-change: transform` in Trellis) at full size. Not changed: it is how panes move smoothly, and WebView2's own number for it is unknown.
- Pictures on boards: bounded since T235 (docs/RESOURCE_USAGE.md, A long day).

# The next version against 0.23.11, open and hidden

Measured 2026-12-23 on this Mac (M4 Pro), release builds: 0.23.11, the joined 0.23.13 before this work, and after it. The machine was busy with other work (load 6 to 18), so what is compared is **counts and instructions**, not times. Mi/s is million processor instructions a second.

## How

- `node scripts/perf/resources.mjs <binary> --only "<states>" [--queries]`: the app's own window (WebKit), 25 s or more a state. New states: "a goal at work, its page closed", "home, an automation every 10 s" and "hidden, an automation every 10 s". `--queries` counts the questions to the database and needs a release build.
- `node scripts/perf/idle.mjs` for the budgets and `memory.mjs` for the long session, both in Chromium. `memory.mjs` had been measuring the sign-in page; it signs in now, also opens Settings 40 times, and counts listeners.

## Nothing going on: no change, and nothing found running

| State | 0.23.11 | Now |
|---|---|---|
| Home, a long chat, a full board, all left alone | 0 frames, 4 to 6 timers and 0 to 1 calls a minute | the same |
| The Rust process with the window idle, a minute | 35 to 45 Mi, 14 to 16 ms of processor, 0 KB written | 39 to 43 Mi, 17 to 21 ms, 0 KB written |
| A chat streaming in front, page / Rust (two runs) | 1,146 to 1,155 / 80 to 82 Mi/s, 19 calls and 2,059 timers a minute | 1,111 to 1,162 / 81 to 90 Mi/s, 19 calls, 1,965 timers and 1,898 frames |
| A goal at work, its page closed, page / Rust | 25.1 / 19.2 Mi/s, 130 timers, 6 calls | 25.3 / 21.2 Mi/s, 129 timers, 5 calls |
| The start-up animation, once it has ended | not there yet | 0 frames, no canvas, no worker (Still, Swarm, None; played or skipped) |

Every state of `idle.mjs` is inside its budget, among them an answer in another tab (0.7% of a core, 6 reads a minute) and behind other windows (2 frames a second, 0 reads).

## An automation that runs every 10 seconds

This is where the new version had got dearer: each run made a hidden window read its lists again, and the list of runs asked the database several questions for every run it showed, so it grew with the history.

| | 0.23.11 | Next, before | Now |
|---|---|---|---|
| **Hidden**: calls a minute | 89 to 91 | 77 to 93 | **45 to 57** |
| Hidden: database questions a minute | 1,806 | 2,063 to 2,970 | **1,447** |
| Hidden: page, Mi/s | 21.7 to 24.4 | 27.1 to 28.9 | **16.9 to 19.2** |
| Hidden: Rust, Mi/s | 35.0 to 37.7 | 36.1 to 42.1 | **29.5 to 33.5** |
| Home in view: calls a minute | 97 | 79 | 73 |
| Home in view: database questions a minute | 2,129 | 2,185 | 1,796 |
| Home in view: page / Rust, Mi/s | 45.2 / 42.6 | 47.9 / 47.9 | 48.2 / 44.5 |

- **A hidden window reads its lists once, when it is seen again** (`whenSeen` in `appActivity.ts`): home, goals, automations, the board's cards and Add panel, tags, plan usage.
- **The list of runs asks three questions, not up to five a run** (`triggers/mod.rs`), and says "changed" only when something did.
- The approvals list is read when a chat asks for something, not whenever a chat starts.
- Old usage samples are cleared once an hour, not at every sample.
- With no automation that watches a folder, nothing wakes the app every 5 s to ask about folders: the idle Rust process wakes 46 to 52 times a minute, where it was 62 to 78.
- On WebKit without a worker for canvases (old Safari), a skipped start-up animation asked for 60 frames a second for good; now 0.

## After a long session (Chromium, 3,000 chats)

120 chats, 8 answers, 33 boards and Settings 40 times, then everything closed. The two runs of the next version are from before the fixes above, which don't touch what is kept.

| | 0.23.11 | Next |
|---|---|---|
| Rust / page, MB, fresh | 68 / 110 | 67 to 69 / 106 to 107 |
| Rust / page, MB, after use | 152 / 198 | 154 to 162 / 189 to 195 |
| JS heap after a forced collection, fresh → after | 10 → 34 MB | 10 → 27 MB |
| Listeners, fresh → after | 3,767 → 3,877 | 3,759 → 3,834 |
| DOM nodes, fresh → after | 2,446 → 3,512 | 1,977 → 2,779 |

## What is left

- **Windows was not measured.** The hidden-window reads, the database questions, the approvals read, the hourly clearing and the folder wake-ups are shared code and carry over. The start-up animation fault is old WebKit's only. The Mi/s figures are WebKit's.
- The idle Rust process still wakes a few times a minute more than in 0.23.11 (46 to 52 against 41 to 44; probably the note of when the app was last up, every 20 s).
- While hidden, a run still reads the chat list: a notice needs the chat's name.
- While an answer streams, `/session_context_usage` is read every few seconds: it is the meter in view.

# Idle again, against 0.23.13 (26 December 2026)

Two minutes of settling, then one minute measured, both versions side by side: the page in Chromium as above, plus the engine's own processor time and that of the programs it started (`ps`). Test builds on both sides, so the engine's column is higher than a release's. % of one core, 0.23.13 → next.

| State | Engine | Its programs | Page + drawing | Reads a minute |
|---|---|---|---|---|
| Home | 0.7 to 0.8 → 0.1 to 0.7 | 0 | 1.6 → 1.6 | 0 → 0 |
| Finished chat, 300 messages | 0.1 → 0.1 | 0 | 0.03 → 0.03 | 3 → 3 |
| Board, 8 chat cards | 0.6 to 0.8 → 0.6 to 0.8 | 0 | 0.03 → 0.03 | 0 → 0 |
| Four panes | 0.1 → 0.1 | 0 | 1.3 → 1.3 | 2 → 2 |
| Browser pane on a still page | 0.6 → 0.2 | 1.3 → 0.6 | 0.2 → 0.1 | 62 → 22 |
| Window hidden | 0.1 → 0.1 | 0 | 0.03 → 0.05 | 3 → 3 |

- **The browser pane** took a picture of the page every second for as long as it was open. After ten that are the same it now looks every 3 s, and every second again from the first change, a step of the agent's or a click of yours.
- Home and four panes: the drawing is the text cursor blinking in the message box (0.1% with nothing focused).
- The engine's 0.6 to 0.8% comes and goes in both versions: on this Mac, WebKit's screen clock (`CVDisplayLink`) sometimes keeps ticking for the app's own hidden window. It is WebKit's and not on Windows; left.
- Not measured: Windows, release builds, the app's own window in front.

# A long day again, with everything in it (26 December 2026)

What the day of 23 December (docs/RESOURCE_USAGE.md, A long day) left out: windows on boards, PDFs and photos, the editor, 3,000 steps, long command results, plots, the built-in browser. One round: 20 chats of 4 to 300 messages and one of 3,000 steps opened and closed; three long answers with tables, code, maths and a diagram, and a plot; three boards with ink, photos, PDF pages, chat cards, widgets and windows; four panes; files read, one edited and saved; three searches in Everything; a goal with two workers; 240 commands with 100 KB of output each; the browser and three terminals opened and closed. Then the empty home screen, a forced collection, and a count. 12 rounds after a first look, nothing reloaded, a fresh profile for each side, about 1.8 minutes a round. Chromium 131 on the Mac mini, test build, mock model. Scripts: `t340-run.sh` and `t340-day.mjs` in the test harness's `pw` folder.

| | Before: round 2 → 7 → 12 | A round, 7 → 12 | After: round 2 → 7 → 12 | A round, 7 → 12 |
|---|---|---|---|---|
| Page's process, MB | 286 → 342 → 398 | **+11** | 287 → 310 → 328 | **+4** |
| Page's own memory (JS heap), MB | 50 → 57 → 60 | +0.5 | 49 → 56 → 57 | +0.3 |
| Elements | 19,700 → 60,300 → 105,400 | **+9,000** | 13,400 → 17,200 → 17,000 | **0** |
| Of those, no longer on screen | 17,800 → 58,200 → 103,400 | +9,000 | 11,500 → 15,200 → 14,900 | 0 |
| Listeners | 4,460 → 5,080 → 5,650 | +114 | 4,250 → 4,320 → 4,310 | 0 |
| Canvases, observers, picture addresses | 5 (0.2 MB), 24 to 26, 0 | 0 | the same | 0 |
| Engine: footprint, MB | 114 → 100 → 97 | 0 | 98 → 101 → 104 | 0 |
| Engine: threads / open files | 40 / 96 → 38 / 92 | 0 | 36 / 95 → 41 / 90 | 0 |
| Database / its log, MB | 98 → 157 → 217 / 5 to 7 | +12 / 0 | the same | +12 / 0 |

The engine's figures go up and down by 40 MB with no direction. The database grows by what is written into it, mostly the 240 results a round; the whole of each long one is also kept in a file beside it, until its chat is deleted. The drawing process jumps between about 180 and 440 MB on both sides.

**What grew, and now doesn't**

1. **Every window ever shown on a board left a copy of itself** (a Files window on a folder of 240 files: 2,100 elements), for showing it at once when you go back. Now an open board keeps its own; of the others the latest 12,000 elements stay, about 25 ordinary windows. A locked or deleted chat's go at once. Closed and opened again, a board showed all its windows' pictures within 0.7 s, before and after.
2. **Every plot ever drawn stayed**, page elements, listeners and all: the plotting library keeps them for a redraw by name, which MultiZone never asks for.

**The suspect that wasn't: the messages of chats opened today.** Since 17 December only the 12 read last keep them (and those open or busy). Chats opened, in ms, first time / again: 4 to 80 messages 73 / 37, 300 messages 74 / 39, 3,000 steps 450 / 35, 500 commands of 79 KB 1,875 / 191. Left alone. The limit counts chats, not size: 3,000 short steps are 6 MB, but 500 long results are 46 MB, so twelve such chats would be about 550 MB.

**What is left:** 3 to 4 MB a round in Chromium's own store, with no element, listener or canvas to go with it. Each kind of use repeated alone levels off within a few rounds, so no single one was found behind it. One edited file's page (14,000 elements for 600 lines) stays in Chromium after it is closed; the app holds nothing of it and more files edited don't add to it.

**One ordinary state, each in a fresh page** (MB; the engine is a test build)

| State | Page | Drawing | Engine | JS heap | Biggest part of the page |
|---|---|---|---|---|---|
| Home | 103 | 302 | 78 | 10 | drawn tiles 32, the app's code 11 |
| A chat of 300 messages | 131 | 142 | 101 | 17 | drawn tiles 57 |
| Four panes of chats | 147 | 357 | 106 | 21 | drawn tiles 62, elements and styles 29 |
| A board with 8 chat cards | 108 | 150 | 98 | 11 | canvases 42, drawn tiles 32 |
| The chat of 3,000 steps | 124 | 117 | 104 | 19 | drawn tiles 44 |

Pictures of the page, not its data, are the largest part everywhere. "Drawing" moves by 200 MB from run to run.

Not measured: WebView2 and Windows, the app's own Mac window, release builds, real hours (12 rounds took 22 minutes).
