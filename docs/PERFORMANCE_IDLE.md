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

- **The drift, spinners, pulsing dots and the grid followed the screen.** They now move in steps: drift 15 a second, 5 behind another window; spinners 60 and 12; dots 30 and 12. Same speed and easing.
- **Effects** are drawn 30 times a second, 60 while the pointer moves over them or something quick is alive (a meteor, boids, fish), 10 behind another window, at the speeds they had. Between frames they sleep.
- **Text was sent, stored and drawn as three clocks.** The app sent an event a token; now more of the same text goes out at most 30 times a second (`messages/hold.rs`). The page stores it on the tick that draws it (`streamDrain.ts`, `streamTick.ts`). The fade of new text takes 15 steps, not one a refresh. Behind another window it is drawn 10 times a second, and twice a second when nobody can see it; a chat nobody has open is stored twice a second. The first token, a tool call, a question or the end never waits.
- **Nobody told the page it was covered.** macOS does; WebView2 doesn't. On Windows, while the window is not the one in use, the app looks once a second whether other windows cover all of it (`background.rs`), and the page then stops as if it were hidden.
- **Panels asked the app again and again**: terminals, questions, approvals, the review queue, checkpoints, the browser, devices. They ask when something changed or is under way, 10 to 30 s apart otherwise, and never while the window is hidden (`usePoll.ts`).

**On your own computer:** Settings > Data > Speed report has "While open, by state": how long MultiZone was in front, behind, covered or hidden, answering or not, what moved and what was asked of the app; on Windows also processor share and memory of the app, the page and the process that draws.

## What is left

- **An answer in view still costs about the same at 60 Hz.** A colour fade runs on the page's main thread at every refresh, step or not. With the fade, the spinner and the dots all switched off the page drew 40 frames and used about a sixth less.
- Windows: the numbers, the covered check and the processor lines of the report were never run there, only compiled. Windows that were moved out of the main one aren't checked for cover, and the check looks at 64 points, so it can miss a strip that still shows until the window is used again.
- The app's own macOS window (WebKit) was not measured for this.
