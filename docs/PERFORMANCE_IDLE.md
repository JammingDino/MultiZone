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

Rust: one task each for schedules, triggers, goals, limit resume and reminders (every 15 to 20 s, one indexed query each), the second brain (30 s, reads the change log), a browser reaper and speech-model reaper (60 s), the funnel check (20 s, only while a link is on) and the share presence tick (5 s, only while sharing). About 0.3 wakeups a second in all. Frontend: every poll already runs only while it has something to watch (a turn live, a panel open, an approval queued); the only always-on timer is the chat-lock idle check (15 s, one `Date.now()`). A hidden window is told it is invisible (`background.rs`). None of this shows in CPU time, so none was changed.

## Fixed

1. **Log queue 128,000 lines to 2,048** (`lib.rs`, release builds only): 4 MB of heap allocated at launch for a log that writes a few lines a minute. Full queue drops lines, as before.
2. **SQLite connections idle out after 60 s, not 10 minutes** (`db/mod.rs`): a burst of work opens several connections that each keep up to 2 MB of page cache for ten minutes. Reopening costs about a millisecond.

## What is left

- **The webview is 75% of the total.** WebContent is 82 to 91 MB and GPU 23 to 28 MB before any chat is open; no 12 MiB figure is reachable with WebKit or WebView2 in the process. The page loads `main` (2.1 MB), `katex` (0.3 MB) and `content` (0.3 MB) at start; making math and markdown highlighting load on the first message that needs them would trim the JS heap, but touches every message render, so it was left.
- **200 chats and 20 boards cost about 6 MB of webview** (91 vs 82 MB WebContent) and nothing measurable in Rust.
- **Rust at 31 MB**: the 8-connection SQLite pool (3.6 MB), a 14-thread tokio runtime on a 14-core machine (28 threads in all, about 1 MB), and library data. A smaller pool or runtime would trade away speed under load for 1 to 3 MB.
- Consolidating the six 15 to 30 s loops into one tick would save a few wakeups a minute, not measurable here.
- Not measured: Windows (Task Manager, WebView2), Android, a window hidden to the tray for a long time, after a long chat session (a 60-minute streaming run measured earlier on this machine ended at 626 MB total, mostly WebContent; see `instances/perf/mem.jsonl` in the harness).
