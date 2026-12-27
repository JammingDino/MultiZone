# How fast MultiZone is, and what stops it being faster

Measured 15 and 16 December 2026 (w3), branch `work/w3-fast` against the commit it started from (`544ac268`, 0.23.8's line). Idle memory and CPU are in [PERFORMANCE_IDLE.md](PERFORMANCE_IDLE.md).

**The goal:** every frame inside 4.17 ms (a 4K monitor at 240 Hz), every click answered in a frame or two, a launch you don't notice.

**In short.** With 200 chats the app is 1.1 to 9 times faster at everything you click; with 10,000 it is 3 to 107 times faster, and the number of chats hardly matters any more. Dragging, scrolling and streaming now take about 4 ms or less for a typical frame on a slowed CPU, apart from dragging a pane's edge beside a long chat (11 ms). **Not reached:** changing chat takes 50 to 80 ms, and the worst frames of a long scroll still miss. What is left is the amount of page, not the framework: see the last two sections.

**Since then (16 December, 0.23.8): changing chat takes a third of the time.** See [Switching chats](#switching-chats-16-december); the tables below it are from before that.

**19 December (R17):** with a mouse a chat opens as the button goes down: when it comes up, a seen chat is on screen 4 ms later instead of 18 to 26, a new one 4 to 22 instead of 34 to 72, about 100 ms sooner from the press. Clicks without a press (keys, tabs, the API) are unchanged. See [Opening on the press](#opening-a-chat-on-the-press-r17-19-december).

**19 December (R28):** the start draws the tab in focus first and the rest after: its long tasks fell from about 250 to 80 ms slowed 4 times, and the chat shows 16% sooner. Frames over 50 ms remain. See [Frames over 50 ms](#frames-over-50-ms-r28-19-december).

**23 December (T241):** the window no longer stands empty for 0.15 s at the start: it appears with its first picture. The app is ready when it was before. See [No blank window at the start](#no-blank-window-at-the-start-t241-23-december).

**23 December (T196):** an ordinary start has no wait left to take out: window after 0.2 s, first pixels after 0.4. A start that first had to take down a left-over Tailscale address waited up to 5 s for it, and no longer does. See [From launch to the window](#from-launch-to-the-window-t196-23-december).

**17 December:** a second try took a new chat from 64 to 57 ms and fixed a search hit that jumped; a seen chat stayed at 14 to 18 ms. See [the second try](#switching-chats-second-try-17-december).

**18 December:** a long chat draws only the turns on screen and a screen around them. Scrolling the 2,000-message chat misses the 4.17 ms frame about half as often, the page holds 11,300 elements instead of 35,000, and a chat has its own find bar. See [Long chats draw only what is on screen](#long-chats-draw-only-what-is-on-screen-18-december).

## The next version against 0.23.14 (T388, 27 December)

**In short: it started a little later than 0.23.14, and now starts sooner; Ctrl+K opens in two thirds of the time. Everything else was level.**

Debug builds with the page inside, T359's library (10,000 chats) and a small one (200), Chromium at the laptop's size slowed 3x, `perf.mjs`, 3 rounds of 5 a side with the order turned each round, load 2 to 3. Medians (range), milliseconds.

| | 0.23.14 | Next version | After T388 |
|---|---|---|---|
| Start, chat shown, 200 chats | 153 (149-154) | 166 (164-172) | **131** (130-156) |
| Start, chat shown, 10,000 chats | 430 (430-431) | 449 (437-452) | **407** (404-414) |
| Start, main thread busy, 200 and 10,000 chats | 79, 140 | 75, 136 | **65, 117** |
| Ctrl+K, first time, 10,000 chats | 37 (37-40) | 37 (34-38) | **26** (25-26) |
| Ctrl+K again, 200 and 10,000 chats | 34, 34 | 34, 34 | **22, 23** |
| Settings, first time, 10,000 chats | 33 (31-37) | 32 (31-34) | **26** (25-31) |
| A new chat, from the press | 47 (44-50) | 46 (44-61) | **40** (40-41) |
| Back to the 3,000-message chat, from the press | 22 (22-22) | 22 (22-22) | 19 (19-22) |
| A small board again, from the press | 40 (39-40) | 53 (40-59) | 36 (34-36) |
| Scrolling up the long chat, p95 of a frame | 22.5 (22.4-22.6) | 22.7 (22.3-24.6) | **18.9** (18.7-21.5) |
| A key in the long chat; while it answers | 0.9, 3.1 | 1.0, 3.1 | 0.9, 2.9 |

Next version only, against 0.23.14, 10,000 chats, full speed: a goal's page, Everything, Settings, a full board (330 ms the first time) and Ctrl+K to its first result (28 and 30 ms) are level. So is **open and idle** (2 rounds of 2 minutes in Chromium, 2 of 90 s in the window: a long chat, a board of live cards, a goal page): no frames, page 0 to 0.3% of a core, app at most 0.9%, the page's memory within 5 MB. The app's 90 wakes a second are the web view's, as T367 found.

**The slower start.** The page wrote the height of the bars at the top (approvals, "no connection") on `<html>`, also when there are none, and that restyles everything below it, just before anything is seen. It always did; since T367 the lists are read once at the start, and from then on it met 2,547 elements instead of 533 (put the second read back and it is 533 again; why was not traced further). It is now written only when it isn't 0 already.

**A third of all styling was for Find.** `::highlight(mz-find)` with nothing before it makes Chromium work out a highlight style for each element of the page, all the time. The two rules now count only in a chat whose Find has words in it; a test (`css-cost.test.mjs`) keeps such rules out. On its own: 2.05 to 1.35 ms to style a long chat's 1,156 elements.

**Tried or looked at, and dropped.** Moving about 200 rules that Chromium can't file under a class (1.35 to 1.1 ms at best, half of them from Tailwind and Trellis). Reading only the changed chat after each answer rather than the whole list: at 10,000 chats that read is about 23 ms of script in small pieces, never one long task. Tracing 20 everyday actions for another restyle of the whole page: none.

**The harness.** `perf.mjs` waited for a stop button that had been renamed, so "send to first token" and "switch while another chat streams" had been failing; `resources.mjs` has a goal page now.

**Not measured:** Windows, a release build, a real phone, 4K; goal pages, Everything, full boards and idle after T388's own changes (nothing in them runs while idle).

## Movements, before and after (T395, 27 December)

**In short: panes that move no longer lay the chat out again at every width, and a new theme goes on in fewer slow frames. The rest was level.**

The page of each side built as for a release, one debug engine and one made-up library behind both, Chromium with its frame limit off (a frame then takes what it costs). In turns through the heavy lock, 5 rounds, load 2.9 to 5.1. Medians (range). "Slow" is over 8.3 ms on the laptop's size (CPU slowed 3x) and over 4.17 ms at 4K (full speed). Chromium without a screen says what a frame costs the page, not whether a 240 Hz screen shows it.

| | Laptop, before | after | 4K, before | after |
|---|---|---|---|---|
| Sidebar away: slow frames | 34 (32-38) | **2** (1-34) | 41 (35-44) | **11** (4-40) |
| Sidebar away: p95 of a frame, ms | 10.1 (9.9-10.6) | **3.8** (3.0-13.8) | 3.9 (3.9-4.0) | **2.3** (1.9-5.1) |
| Sidebar back: slow frames | 33 (30-33) | **3** (2-3) | 46 (40-48) | **5** (3-9) |
| Sidebar back: p95, ms | 14.5 (14.1-16.8) | **6.5** (5.3-6.5) | 5.5 (5.1-6.2) | **2.8** (2.3-3.0) |
| Side by side: slow frames | 17 (16-20) | **7** (6-17) | 43 (34-45) | **8** (7-46) |
| Light theme: longest frame, ms | 185 (171-259) | **72** (58-151) | 140 (100-160) | 109 (40-153) |
| Dark theme: longest frame, ms | 253 (154-404) | **139** (58-145) | 144 (123-158) | 120 (38-151) |
| Pointer over 8 chats: styling, ms | 128 (118-140) | **100** (92-114) | 111 (109-114) | **93** (91-96) |

The high ends of "after" for the sidebar and side by side come from one round on each size in which the machine was busy: that round was slow with nothing moving too. Level: Maximise and back, Ctrl+K, Settings, folding steps. The first frame of a split (about 50 ms, the new pane's chat) is as it was.

**Not measured:** a real screen, Windows, the app's own window (WebKit), a phone.

## The coming version against 0.23.13 (T359, 26-27 December)

**In short: nothing a person would feel got slower, and nothing grows while it is open.** One small thing was: listing goals (13.5 to 19.5 ms with 60 goals), half of which is won back.

**How.** A debug build of each with the page inside, on the same made-up library (10,000 chats, one of 3,000 messages, 60 goals, 40 automations with 6,000 runs, 3,000 attachments, 6 locked chats), made by 0.23.13 and migrated by the new one. In turns through the heavy lock; load average 2 to 24, noted per run. `scripts/perf/perf.mjs` (Chromium, laptop screen, CPU slowed 3x) and `resources.mjs`, plus one-off scripts for goals, automations, Everything, big boards, API routes and memory.

| Milliseconds unless said, median (range over rounds) | 0.23.13 | 0.23.14 |
|---|---|---|
| Start, page: first paint (4 rounds of 3) | 514 (510-572) | **468** (460-481) |
| Start, page: chat shown | 490 (480-556) | **434** (429-450) |
| Start, page: main thread busy | 133 (130-145) | 145 (141-151) |
| First start on the old library, API answering (5) | 300-590 | 404-710, one 3.3 s (the new program's very first launch) |
| Changing chats, scrolling, typing, streaming, Settings, palette, boards (4 rounds) | | level: every median within its range |
| Goals, a goal's page, Everything (full speed, 2 rounds of 5) | 7-11 | 11-23, under two frames |
| `GET /api/goals`, 60 goals (4 rounds of 30) | 13.4-14.1 | 19.4-22.1, **now 16.7-17.0** |
| `GET /api/chats`, 10,000 chats, not compressed | 190-202 | 206-209 |
| The same list as a phone gets it | 5.4 MB | **204 KB** |
| The page's files, not compressed (a browser on this computer), first and again | 4.62 MB, 4.62 MB | 4.73 MB, **1.5 KB** |
| App's memory, 30 to 180 s after start | 121-124 MB | 77-96 MB (it first took about 180 MB in the first seconds, against 121; on 27 December that went: 5 s after a start 147 MB became 96, 0.23.13 has 99) |
| After 60 rounds of 7 pages: app, page's own memory | 105 MB, 60 MB | 105 MB, 61 MB; neither still growing |

**Open and idle** (2 rounds of 30 s: home, a long chat, a Grid, Settings, hidden, a goal waiting, a helper waiting for a limit, Undo pending): 0 frames (home about 2 a second), page 0 to 1% of a core, app 0.1 to 0.9%, and 4 to 10 timers a minute, the same in both. Both versions sometimes wake about 90 times a second in any state; which state it lands in changes from run to run. Not traced. 0.23.13 has no waiting goal (its item just fails) and no Undo, so those two have nothing to compare with.

**Also looked at.** The new SQL (`EXPLAIN QUERY PLAN`): no new full read of messages or attachments; finding what is locked or being deleted reads `chats` once (12 ms at 10,000). Chat search for Japanese, Chinese, Thai, Arabic or emoji reads every message's text: 11 ms for 43,000 messages of 11 MB, about 170 ms at 127 MB. Its full-name-on-hover check took 0.1 ms on the long chat. Over a plain HTTP connection the new compression costs a debug build 50 ms on the 5.4 MB list; a release build compresses optimised, and this was not timed on one.

**Not measured:** a release build, Windows, a real phone, an hour on a fast clock (repeated actions instead), 4K, the real window's processor use (Chromium stands in).

## Idle wakes, lists read twice, memory at the start (T367, 27 December)

Three things T359 had seen and not traced. Same library (10,000 chats, a board of 13 MB), debug builds, before and after in turns, 4 rounds or more; median (range).

| | Before | After |
|---|---|---|
| Opening the page in a browser: requests, of them repeats | 60 (60-62), 28 | **37** (37-38), 5 |
| What it reads | 10.7 MB | **5.4 MB** |
| The app's work for it, million instructions | 7,908 (7,678-8,024) | **4,033** (3,993-4,193) |
| The page's main thread busy | 288 ms (268-1,136) | **216 ms** (205-695) |
| App's memory 3 s after launch, a page open | 169 MB (165-174) | **116 MB** (112-118) |
| App's memory 5 s after launch, no browser page (0.23.13: 99, 96-102) | 147 MB (141-148) | **96 MB** (95-98) |

**Lists read twice.** The page asked for its lists, then its event stream came up, which counted as coming back after a drop, and it read them all again. The computer now says with the stream's first line how long ago it last sent an event (`quietMs`). Only if that is since the page began, or an event came before the app listened, or a read failed, or the stream had dropped, or the computer is an older one, are they read again. A chat renamed at 13 moments from 0 to 600 ms after opening the page was shown each time, and one changed while the stream was away was shown when it came back. The app's own window never read twice.
The other repeats came from a second home screen: Trellis keeps `Workspace.Empty` in the page always, hidden, and ours was a whole home screen that read and redrew with the first. It is now there only while nothing is open. This one was in the app's window too. Left: the version (asked by two notices), MCP servers and questions (small), and goals (36 KB; home and the sidebar each keep their own).

**Memory at the start.** Not the page's files being compressed. `sync::kick` runs at each start **and at the end of every answer**, also on a computer that syncs with nothing, and worked out a status nobody read: which boards are too big for a phone, by reading each big one whole, several times its size. One weighing of this library's board is 430 ms of processor and 5,300 million instructions (debug build). The background sync no longer does it; the settings page still does.

**90 wakes a second: macOS's web view, not ours; left as it is.** `sample` shows, in the app's process, only WebKit's `DisplayLink` thread ticking with the screen and its memory scavenger, while the page's own process sleeps the whole time. It starts when the page of a window that can't be seen (browser mode's hidden window, or one that is covered) changes something, and stops, or not, at the next change: that is why it moved from state to state and run to run. A 10-line Mac program with a bare `WKWebView` and one changed word does it too (101 wakes a second in one of 13 tries, 12 to 21 in the rest). It costs 0.4 to 0.8% of one core. Windows uses another web view, so nothing here says anything about it.
In browser mode the hidden window still runs the whole app, about 100 MB. It can't simply go: it is what turns PDF pages into pictures for agents.

**No sooner on screen.** First paint 341 ms (334-366) before, 347 (334-354) after; chats and composer in the page 294 (290-320) and 289 (283-296); 10 loads each, with other work running on the Mac.

**Not measured:** Windows, a release build, the end of a real answer (it makes the same call as a start), a window in plain sight (this Mac's screen has system dialogs over it).

## Switching chats (16 December)

w3, branch `work/w3-switch` at `cdfff96c` against `efc2ff36`, the 0.23.8 line before this work. 4K, CPU slowed 3 times, two rounds each side in turns, no compiler running. Milliseconds from the click until **the first frame that shows the chat**, before → **after**.

| | small, median | p95 | heavy, median | p95 |
|---|---|---|---|---|
| Back to a chat seen before | 54.7 → **15.1** | 65 → 21 | 44.3 → **15.3** | 51 → 22 |
| Back to the 2,000-message chat | – | – | 46.8 → **17.0** | 68 → 24 |
| Ten quick switches, each | 64.9 → **18.1** | 82 → 27 | 41.5 → **11.6** | 50 → 20 |
| Ten quick switches, long chat and short | – | – | 53.9 → **15.1** | 74 → 25 |
| Switch while another chat streams | – | – | 48.8 → **14.8** | 74 → 21 |
| Back to a board | 45.8 → **29.5** | 60 → 35 | 48.9 → **26.8** | 56 → 49 |
| A chat never opened before | 124 → **51** | 184 → 63 | not taken | |

At full speed on this Mac (small profile, one round): back to a seen chat 41 → **17**, ten quick switches 28 → **8.3** each. A single click reads no faster there than slowed down; why was not found. The full-speed heavy table, the laptop screen and the Mac's own window were not taken for this version.

Launch, keys, scrolling, streaming, resizing, Settings and the palette are the same or a little faster. "Back to a board" includes w1's board work of the same day.

**What a switch was paying for**

- **Hiding a tab restyled everything in it.** Trellis hides a tab with `visibility` and `inert`, which every element inside inherits, so each switch restyled two whole chats. A tab behind another is now marked `data-behind`, and skipped by the browser until it is shown. Where the browser can't do that (Safari before 18), the old way is used.
- **A 240 ms pane animation ran even when no pane moved.** It now runs only when the panes change.
- **The whole window was drawn again.** Panes, side panels and sidebar each follow only their own chat now. Panels about the chat in front follow one frame later.
- **The buttons under each message** are drawn just after the first frame. A space of the same height holds their place.

Trellis is changed as it is built (`scripts/trellis-patch.ts`), never in `node_modules`. The build fails if a new Trellis no longer has the code being replaced.

**If you work on something in a tab:** picking another tab no longer draws a tab's content again. Read `useInFront()` (`src/lib/paneChat.ts`) to know whether it is in front. A hidden board kept its pictures until it did.

**Not reached.** The goal was 10 ms for a seen chat and 20 for a new one. A seen chat is at 15 to 18, and only quick switches at full speed fit two frames at 240 Hz: what is left is the browser bringing the tab back and laying it out. A new chat is at 51, most of it React building the messages. The 2,000-message chat now costs about the same as a short one, so a truly virtual list would help scrolling and resizing more than switching.

**Reading the raw output.** "X: first frame" is the number above. The plain "X" ends one frame later, as it always has, so it compares with the older tables. "Open small chat" mixes new chats with tabs restored from the round before, so it is not the time to open a new one; the last row of the table was taken separately (two rounds of 16 chats a side, 117 and 132 before, 52 and 51 after), with each chat checked to be new.

## Switching chats, second try (17 December)

w1, branch `work/w1-chatswitch` against `e0dc4d04`. Same method: `perf.mjs --screen 4k --cpu 3 --steps switch`, one release binary showing each side's page (`--dist`), before and after in turns, two rounds each. **Every round ran beside other workers' compilers (load 4 to 18)**, so read differences under about 10% as noise. Milliseconds from the click to the first frame that shows the chat, medians (p95).

| | small, before | after | heavy, before | after |
|---|---|---|---|---|
| A chat not opened yet (new step, 8 a round, each checked to be new) | 63.9 (106) | **56.6** (72) | 36.8 (46) | **35.5** (52) |
| Back to a chat seen before | 15.1 (22) | 17.6 (22) | 14.9 (18) | **13.8** (18) |
| Back to the 2,000-message chat | – | – | 19.2 (59) | **18.1** (102) |
| Ten quick switches, each | 25.6 (50) | **22.8** (29) | 15.3 (20) | **14.6** (22) |
| Ten quick switches, long chat and short | – | – | 24.8 (31) | **22.4** (28) |

Memory after the steps (the page's JavaScript heap, elements on the page): the same within the spread, 49 to 109 MB before and 49 to 88 after, 11,000 to 41,000 elements both sides. Nothing added runs while the app sits idle (no timer, no listener; the added work happens once, on a press or a jump), so idle use is unchanged by construction; `idle.mjs` was not run again.

**What changed**
- **A new chat draws only the turns that fill the window.** The first frame guesses from each turn's length how many reach the top, and tops up before the frame if the guess fell short. The rest of the page follows after the frame is out; before, the transition that adds it could run before the first frame and draw all 40 turns in it. This helps chats with long answers; the test chats have short ones, so at 4K they still need about 16 turns.
- **Answers are parsed while the mouse button goes down.** The sidebar already read a chat's messages on the press; it now also parses its latest 16 answers, one per task, so the click never waits behind it.
- **A search hit lands in one go.** It scrolls before the frame, with the turns that will share the screen laid out at their real height, and only once its tab is in front. Before, in a chat open behind another, the first frame showed the hit 1,936 px off and the view then jumped (checked twice each side).

**Not reached.** The goals were 10 ms for a seen chat and 20 for a new one. A seen chat is still 14 to 18 ms. In the trace about half of that is style, painting and layers for the tab being shown (4K repaints in about 3.5 ms; one style pass of 80 elements costs about 4 ms, for a reason not found), and the rest is the click's own script (the store's selectors, Trellis, the tab strip). A new chat is still 35 to 57 ms: the turns that fill the screen have to be built, styled and laid out. Getting under 20 would need the chat drawn during the press, before the click (a hidden copy moved into the tab on the click), a larger change that was not started.

**Not fixed.** The reading place moving 230 to 720 px in the 2,000-message chat as earlier turns load was not reproduced: wheeling up through two loads in Chromium showed no backward step and none beyond what three wheel notches in one frame give, before or after. Where it was seen (the Mac's window, a touchpad fling) was not tried.

## Long chats draw only what is on screen (18 December)

w1, branch `work/w1-virtual` against `3f38937a`. `perf.mjs --seed heavy --screen 4k --cpu 3 --runs 5 --use 1`, one release binary showing each side's page (`--dist`), before and after in turns, two rounds each, load 3 to 4.5, no compiler. Medians (p95), ms.

| | before | after |
|---|---|---|
| Scroll the 2,000-message chat up, a frame | 3.8 (25) | **3.0** (18) |
| frames over 4.17 ms | 46% | **25%** |
| Scroll it down, a frame | 4.0 (**7.5**) | **3.0** (16.5) |
| frames over 4.17 ms | 48% | **18%** |
| Elements on the page after the scrolls | 35,000 | **11,300** |
| Scroll the sidebar, a frame | 0.2 (3.8) | 0.2 (3.5) |
| Drag a pane's edge beside the long chat, a frame | 10.9 (13.5) | 10.9 (13.5) |
| Open a chat not seen yet, first frame | 29.6 | 30.2 |
| A key while an answer streams, work | 3.0 | 3.0 |
| An answer streaming in the long chat, a frame | 0.2 (**3.9**) | 0.2 (6.6) |
| frames over 4.17 ms | **5%** | 8% |
| Back to the 2,000-message chat, first frame | **15.2** | 18.8 |
| Start-up, main thread busy | **101** | 125 |

**What changed.** The thread keeps every turn's height (measured once drawn, guessed from its length before) and draws only the turns in view plus a screen above and below; the rest is padding of their height, so the scrollbar stays true. As the reader scrolls it draws a turn or two at a time, and the 40 turns just scrolled past stay drawn. A turn measured while out of view skips layout and paint until it comes back (`content-visibility`, standing in at its measured height, so nothing moves when it does). The reader's place is held by the turn at the top of the view: when turns above it are drawn for the first time or change height, the view moves by the same amount, so nothing on screen jumps (the browser's own scroll anchoring is off, so WebKit and Chromium act the same). Following an answer, opening at the latest turn, the jump button and a search hit far up work as before; a hit 1,900 turns up now lands centred and stays (it landed 390 px off before). A turn with keyboard focus stays drawn while it is near. The turns are articles in a feed with their place and the count, for screen readers.

**Kept as it was left.** A block opened or closed in a turn (steps, a tool's output and its tab, sources, a diagram made large, a table's sort and filter, a chart's data) is kept outside the turn, so it is the same when the turn is drawn again; it is let go with the chat's other memory (`src/lib/kept.tsx`).

**Find in this chat.** Ctrl+F (Cmd+F) in a chat, "Find in chat" in the pane menu, the palette, or `POST /api/layout/show` with `@find:<chat id>[:<words>]` opens a find bar over the chat. It searches every turn's text in the store, not only the turns drawn, shows "n of m", steps with Enter and Shift+Enter, draws and centres each hit with its words marked, and closes with Esc (`src/lib/chatFind.ts`).

**Worse, and why.** Scrolling back down over more than 40 turns draws them again (p95 7.5 to 16.5 ms), where before every turn stayed on the page; most frames are faster all the same. Following a streaming answer measures the turns in view on each piece of text (p95 3.9 to 6.6). Showing the long chat's tab again lays out the screen of turns above the view that has not been measured yet (+3.5 ms). Start-up opens on the long chat: the first commit's style and layout grew by about 20 ms (slowed 3 times); found and mostly won back the same day, below.

**Differs for the user.** The "Show earlier messages" button is gone: the whole chat is in the scrollbar. The browser's own find (where WebView2 offers it) finds only the turns drawn; the app's find bar finds all.

## Start-up on a long chat, won back (18 December)

w1, branch `work/w1-startup` against `23642815`. The same release binary showing each page (`--dist`), heavy seed, 4K, CPU slowed 3 times, taken in turns, load 4 to 5, no compiler. Medians, ms; "main thread busy" is the long tasks (over 50 ms) until the app is ready.

| | before the virtual list (`2e54fbac`) | virtual list (`23642815`) | now |
|---|---|---|---|
| Start-up, main thread busy (12 launches a round, two rounds) | **106**, 106 | 128, 132 | 110, 110 |
| Start-up, the chat seen | **260**, 262 | 270, 287 | 271, 269 |
| Start-up, main thread busy (`perf.mjs --runs 5 --use 1`, two rounds) | | 123, 125 | **109**, 109 |

Every in-use step of `perf.mjs --use 1` stayed within its spread (scrolling the long chat, opening and switching chats, a search hit, streaming, keys, boards).

**The cause, from the trace.** `MZ_TRACE_MORE=1` (new: what forced each style and layout, with its stack) showed the start-up's longest task, the first React commit, styling 2,185 elements and laying out 2,223 (23 and 15 ms) where it had styled 838: the first screen of turns was in it. Whatever reads the layout during the commit forces them in: the thread's own measuring pass, the composer sizing itself, the home tab behind the chat taking focus (`autoFocus`), the tiles reading their gap with `getComputedStyle`. Before the virtual list every turn had `content-visibility: auto`, so Chromium left them out of those reads and drew them in the frame's own rendering task, under 50 ms and so not a long task. That is why taking `content-visibility` off the new list changed nothing: it was the old list's that had hidden the work.

**What changed.** A thread with nothing measured yet draws its turns held (`data-wait`, `content-visibility: hidden`), so the commit's layout reads skip them. A resize observer, which reports after the frame's layout and before it is painted, lets them go and measures them; a search hit or the find bar landing in that commit lets them go first. No frame is painted with them held (`src/components/Chat/MessageThread.tsx`, `src/styles.css`).

**Not reached.** Start-up is still about 4 ms (4%) over the page before the virtual list; the rest is in the commit's script, not found. The chat is seen about 9 ms later than before the virtual list, unchanged by this. Seen while checking, also on the page before this change: showing a long chat that was opened behind another tab sometimes sits 87 px above the bottom for three or four frames before it settles.

## Frames over 50 ms (R28, 19 December)

w1, branch `work/w1-r28-long-frames` against `4c097840`. The 0.23.9 speed report counted 11 frames over 50 ms (worst 484) and every click over 16 ms (worst 112). To find them: `node scripts/perf/perf.mjs <binary> --seed heavy --screen laptop --cpu 4 --steps long --capped --runs 4 --use 1 --rep 3 --dist <built page>` (and `--screen 4k`). `--steps long` adds three busy boards (1,500 written words, highlighter, 40 notes, 40 tied boxes, type, 12 formulas, 12 pictures and 8 PDF pages), opens on three panes with a board and a chat behind the long chat and a busy board beside, then opens chats and boards from the sidebar, switches every tab in the strips, opens home, Settings and the palette. Each step says its frames over 50 ms the way the speed report counts them (long animation frames), with what ran in each. `--capped` runs frames at the screen's 60 Hz: flat out, frames that only wait for the compositor are counted long too (most "switch tab" frames before were that). The same debug binary served both pages; before and after taken in turns, load 2.7 to 4.8, no compiler. Laptop: two rounds a side; 4K: one.

| CPU slowed 4x, ms | laptop before | laptop after | 4K before | 4K after |
|---|---|---|---|---|
| Start-up, main thread busy (long tasks) | 271, 227 | **85, 79** (-67%) | 305 | **135** (-56%) |
| Start-up, longest frame | 122, 113 | **99, 98** (-17%) | 138 | **116** (-16%) |
| Start-up, the chat seen | 600, 596 | **505, 502** (-16%) | 659 | **520** (-21%) |
| Start-up, frames over 50 ms | 6, 6 | 6, 6 | 6 | 6 |
| Frames over 50 ms in all the steps (94 steps) | 2, 3 | 3, 3 | 14 | 10 |
| Longest frame in the steps | 91, 104 | 60, 95 | 93 | 108 |
| Open a chat not seen yet, first frame | 46, 51 | 43, 48 | 49 | 44 |
| Back to a chat seen, first frame | 15, 14 | 14, 15 | 15 | 16 |
| Switch tab by its tab, first frame | 23, 23 | 22, 22 | 25 | 24 |
| Open home / Settings / palette, first frame | 29 / 25 / 38 | 30 / 25 / 39 | 32 / 33 / 39 | 36 / 28 / 39 |

"First frame" is from the press until the frame with the result is out, at 60 Hz, so up to 16.7 ms of it is waiting for the screen.

**Where the frames went (traced).** The start's longest task was React's first commit, drawing every open tab at once: the three panes, the board and the chat behind the long chat, and both busy boards painting their 1,500 words in the same second. Opening a board laid the page out once for each formula on it (12 formulas, 12 layouts of 300 elements: 121 of a 167 ms frame). Switching tabs by their tab cost 1 to 15 ms of script and under 1 ms of style here; the long frames counted there before were the compositor, not the page.

**What changed.**
- **The first frame draws the shell, the sidebar and the tab in focus.** The other panes come in the frames just after, each in a transition of its own; tabs behind others come in spare moments after that, one at a time, and so does a tab opened behind later (`src/components/Chat/Tiles.tsx`). A tab once drawn stays drawn, as before.
- **A board measures its new formulas in one pass**, after they are all in, and typesets those out of view three a frame (`src/components/Board/BoardTab.tsx`).

**Not reached.** No frame over 50 ms was the goal; it is not met. What is left over 50 ms, slowed 4 times: React's first commit at start (about 85 to 115 ms: the DOM of the shell, the sidebar and the chat in focus, and an autofocus that styles all of it), the busy board's first paint (about 60 to 110 ms of drawing 1,500 words), the long chat's first measuring pass, and opening a board or a chat in place of another (50 to 60 ms: its whole DOM styled and laid out; Trellis focuses it in the next frame, which is where the style shows). Clicks are 12 to 15 ms only for a chat or board seen before; a new chat is 43 to 48 ms and the palette 39. Opening a board not seen yet still waits about 400 ms for its data from this debug build's backend (not a frame).

**Tried and dropped.** Letting a board opened behind sleep until shown took its paint out of the start, but its first showing then took 119 ms instead of 30 at 4K; it now paints in a spare moment after the start, as it did at the start before.

## Opening a chat on the press (R17, 19 December)

w1, branch `work/w1-r17-seen-switch` against `fff02c41`. `perf.mjs <release binary> --steps switch --use 2 --runs 1 --dist <built page>`, one binary showing each side's page, before and after in turns. **Load 3.8 to 8.3 from other workers' runs**, with a compiler beside a few rounds, so today's "before" reads slower than on 17 December (seen chat 18 to 26 here against 14 to 18 then). Medians (p95), ms.

"After the click" is from the button coming up to the first frame showing the chat, as in the sections above. "From the press" is new (`driver.js`): from the button going down to that frame. The driver holds the button 80 ms, but slowed down the hold reads 110 to 140 ms, so "before" from the press is the hold plus the click.

| | 4K 3x, small (two rounds) | 4K 3x, heavy | laptop 4x, small | laptop 3x, small |
|---|---|---|---|---|
| Back to a seen chat, after the click | 25.3, 19.6 → **4.2, 4.2** (p95 29, 36 → 10, 11) | 17.9 → **3.5** | 21.4 → **3.1** | 17.5 → **3.6** |
| the same, from the press | 137, 137 → **29, 33** | 130 → **25** | 124 → **29** | 114 → **26** |
| Back to the 2,000-message chat, after the click | – | 22.5 → **3.9** | – | – |
| the same, from the press | – | 118 → **23** | – | – |
| A chat not opened yet, after the click | 72.3, 72.8 → **21.7, 22.7** (p95 125 → 34, 40) | 33.8 → **3.8** (p95 42.5 → 20.6) | 57.7 → **16.5** | 44.3 → **7.2** |
| the same, from the press | 194, 190 → **97, 100** | 130 → **50** | 173 → **85** | 133 → **75** |
| Ten quick switches, a click with no press, each | 27.1, 25.4 → 23.4, 24.1 | 14.4 → 14.7 | 20.8 → 20.3 | 16.4 → 16.3 |

**What changed**
- **A mouse press on a chat in the sidebar opens it** (`src/components/Sidebar/ChatList.tsx`), the way it would have opened on the click; the click that ends the press then has nothing left to do. A chat not read yet opens once its messages are in, so it never shows empty first. A press that becomes a drag (a chat dragged onto a pane) puts the tiles and the chat in front back as they were, unless something else moved them meanwhile. Ctrl/Cmd, the buttons inside a row, a finger and a pen (which may be scrolling) still open on the click.
- **Clearing a chat's notices** (a call out to Windows or the phone) runs after the frame that shows it, and `phoneNow()` keeps one media query instead of asking for a new one on every click. Both were small; the quick switches above did not move beyond the noise.

**Where a click's time goes** (traced at full speed, 40 switches back and forth, 4K): about 2.5 ms of script (the store's listeners for every mounted component, Trellis drawing its tab strips, React drawing the two rows, the panes and the title bar), 1.6 ms of style and layout for the tab coming in, and 2 ms painting the window at 4K. Selector matching is under 1 ms of the style; what the rest is was not pinned down (the trace shows the turns held by `content-visibility` restyled as the tab comes in). The sidebar's own part is small: two rows redraw, and 200 one-line selectors run.

**Not reached.** The goals were 10 ms for a seen chat and 20 for a new one after the click. A seen chat is at 3 to 4 everywhere (p95 6 to 11). A new chat is at 4 to 22, p95 21 to 40: the click often lands while the chat opened on the press is still being drawn. A click with no press before it (the keyboard, the tab strip, the API, a tap) is as before, 14 to 24 ms slowed: cutting that would need the components in tabs behind others to stop listening to the store, which was not tried because effects in those tabs (a queued message, a stream ending) might depend on it.

**Tab strip and the other switches (20 December).** A mouse press on a tab in the strip now picks it (`Tiles.tsx`): laptop 4x, first frame after the click 17.9 to 2.9 ms (whole step 25.3 to 4.9). Keys (Ctrl+1..8), a click with no press, the tab strip without a press and the API stay at 18 to 22 ms: tabs behind did re-render on a switch (every pane's surfaces, and each settled text block and the thread through `useInFront`), and stopping that (`useInFront(needed)`, only a live text or a waiting jump or find follows its tab) took 1 to 2 ms on the laptop screen and nothing measurable at 4K; memoising Trellis's per-tab portals removed their redraws but not time. Twelve tabs open cost about 8 ms more than five (laptop 4x, 20.5 to 28.9), spent in the tab strip and the page's style work, not in React. Driver steps: "ten quick switches by key / by tab / by tab, many tabs open" and "switch tab, mouse press".

**Differs for the user.** With a mouse, a chat opens as the button goes down. Dragging a chat from the sidebar onto a pane shows it in the pane for that moment, then puts back what was there.

**Checked.** `--steps switch` rounds have no failed step on either side, including ten quick switches with every frame showing the chat picked; a full heavy round on the new page (streaming, typing, scrolling, resizing, Settings, the palette, boards, search) has no failed step either, and switching while another chat streams shows the chat 3.7 ms after the click (p95 9.3). In the page: a press then a click opens the chat once; a press that turns into a drag leaves the tabs and the chat in front exactly as before the press.

## From launch to the window (T196, 23 December)

Branch `work/w2-start-speed` against `2dbc0b72`. Release builds in the real window on this Mac, a test profile with 200 chats, opened as an app (the way Finder does), old and new in turns, 10 starts a side, load 3 to 9, no compiler of ours running. Medians, ms from opening:

| | window before | window after | first pixels before | first pixels after |
|---|---|---|---|---|
| **An ordinary start** | 208 | 208 | 405 | 405 |
| Start after an update on Windows or a crash, with the web app's Tailscale address on, Tailscale quick | 449 | **203** | 653 | **404** |
| The same, Tailscale not answering | 5,308 | **197** | 5,515 | **390** |

**An ordinary start has no wait to take out.** Of the 140 ms from the process starting to its window, about 120 are macOS and WebKit making the app, the window and the web view; everything MultiZone does before showing it (database, settings, tray) takes about 20. The page then takes about 200 ms to its first pixels, all of it work: its data is there before the bundle has finished running.

**The one real wait.** While its Tailscale address is on, the app leaves a marker, and a start that finds one takes the address down first: two calls of the Tailscale command, each checked every 100 ms and given up after 5 s, on the way to the window. It is meant for a crash, but an update on Windows ends the app without its quit steps too, so there it comes after every update. It now runs beside the start, holding the lock that turning the address on takes, so the old one still goes before a new one can come (checked with a stand-in for the command: the same calls in the same order).

**The 5 to 6 seconds a soak test saw were the test's own.** AppKit looks in `~/Library/Autosave Information` for windows to reopen. macOS guards that folder, and for a process started from a background shell it holds the read for 5 s before refusing it. An app opened normally answers for itself and is not held: the same debug binary showed its window after 5.8 s from the shell and 0.2 s opened as an app. `-ApplePersistenceIgnoreState YES` on the command line skips the look (5.7 s to 0.22), and the scripts in `scripts/perf` now pass it.

**Only reasoned about: Windows.** Not measured there: that an update skips the quit steps is read from the updater's code (`std::process::exit` after starting the installer), and how long WebView2 takes to start is not known; the speed report has it from the real machine.

## No blank window at the start (T241, 23 December)

Branch `work/w4-startup`. Debug builds in the real window on this Mac, a test profile with 200 chats, opened as an app, old and new in turns, 12 starts a side, load 3.5 to 7. Medians, ms from opening. "Before" is a build with the page of 22 December.

| | before | Still (the default) | None |
|---|---|---|---|
| Window told to show | 243 | 455 | 531 |
| First picture in it | 497 | with the window | with the window |
| **Empty window on screen, filmed** | **150** | **0** | **0** |
| Message box is there | 494 | 503 | 504 |
| App starts to show | 497 | 775 | with the window |
| App shows fully | 497 | 1,075 | with the window |

**The window waits for its page, not the page for the window.** The window opens when it always did, but can't be seen (alpha 0 on macOS, cloaked by the window manager on Windows) until the page says it has a picture up. A hidden window would not do: WebKit gives its page no frames and a ninth of its timers. If the page never says so, the window is shown after 3 s (tried with a page broken on purpose: shown 3.0 s after opening).

**What it costs.** With None the app is seen about 35 ms later than before: the page waits one more frame before it asks for the window, because at the end of the frame that draws the app the window doesn't have it yet, which films showed as one empty frame. Still covers an app that is ready for about 0.3 s, then fades for 0.3; a click or a key ends it.

**The animation doesn't wait for the app, or the app for it.** It is drawn in a worker, so it moves while the page's own thread is busy starting: with that thread blocked for 600 ms, a canvas in a worker kept moving and one on the page stood still for 616.

**Filmed:** all five and None, a see-through window, a light one, a maximised one, an extra window and the quick window, at 60 frames a second. The first frame that shows the window has something in it every time. In the old build it stayed empty for 9 frames in each of six films. That is less than the 254 ms between its two marks: macOS puts a window up about a tenth of a second after it is told to, while one that is open already and only made visible shows at once.

**Only reasoned about: Windows.** Cloaking is a documented use of `DwmSetWindowAttribute` and the call compiles for Windows, but it was not run there: whether WebView2 draws at full speed while its window is cloaked, that the taskbar button and the focus come as usual, and that a maximised window no longer flashes. If the page got no frames there, its clock would show the window after a tenth of a second, or 1.5 s with an animation.

## Moving around: chats, boards, Settings, projects, home (T203, 23 December)

Branch `work/w1-switch-speed` against `efdfb5bc`. `perf.mjs <release binary> --steps move --runs 4 --use 1 --dist <built page>`: one binary showing each side's page, before and after in turns, small seed plus chats made for it (three each of 2 turns, 200 turns, and 6 to 8 turns of code, tables, pictures and maths). Three moves of each new chat a side, one for Settings, the project page and home when new, three to twelve for the rest. Load 5 to 17 from other workers, so single worst cases are noise. ms.

**Timed from the button going down** (the driver holds it 80 ms, 100 to 120 when slowed) to the first frame with the right thing in place **at full strength**: a chat that is on the page but still fading in can't be read yet. Median (worst).

| | 4K, full speed, before | after | laptop, 4x slower, before | after |
|---|---|---|---|---|
| New short chat | 223 (314) | **28** (30) | 273 (281) | **57** (66) |
| New long chat (200 turns) | 252 (387) | **61** (62) | 305 (329) | **182** (228) |
| New chat with code | 297 (311) | **92** (98) | 389 (452) | **208** (297) |
| with tables | 274 (292) | **68** (74) | 367 (463) | **218** (646) |
| with pictures | 308 (336) | **89** (97) | 381 (424) | **182** (182) |
| with maths | 468 (542) | **205** (239) | 730 (780) | **448** (1,357) |
| Back to a seen chat: short, long | 12, 18 | 17, 27 | 30, 46 | 26, 50 |
| code, tables, pictures, maths | 40, 34, 20, 59 | 27, 28, 29, 56 | 110, 50, 50, 136 | 72, 59, 59, 103 |
| New board | 229 (675) | **147** (560) | 385 (1,475) | 266 (1,247) |
| Board seen before | 169 (197) | **35** (49) | 149 (199) | **70** (457) |
| Settings | 107 (114) | **50** (100) | 138 (150) | **56** (129) |
| Project folded or unfolded | 99, 110 | **16, 15** | 117, 113 | **26, 27** |
| New chat (home), first time, again | 350, 177 | **57, 43** | 422, 178 | **105, 119** |
| Project page | 135, 235 | 191, 140 | 292, 201 | 160, 173 |

To settled (the last change on screen): a new chat 310 to 494 before, **50 to 365** after at 4K. What jumps while it settles is 0.001 or less for chats and 0.014 at most, as before. Start-up is unchanged.

**What was slow, and what changed**
- **Everything new rose from invisible over 240 to 300 ms** (`mz-view-in`, `mz-fade-in`): the chat was drawn and could not be read. The entrances are gone from chats, home, the lock screen, plan, study and goal tabs; the start-up screen keeps its fade.
- **Boards, folders, New chat and Settings waited for the button to come up.** They open as it goes down (`lib/onPress.ts`), as chats and tabs did since R17. With a mouse only: a finger, a pen and the keyboard open them on the click.
- **The message box was often not ready.** The tiles gave the focus to the first control in a pane, a code block's Copy or home's Chat, so typing after New chat or a chat with code went nowhere; they now pick the message box, and leave a pane that has the focus alone (`scripts/trellis-patch.ts`; not where a finger is the pointer, or the keyboard would cover the chat). A chat picked again left the focus on its row or tab: a letter typed there now goes to its box, and the arrows still walk the list.

**Tried and taken out**
- *Guessing the first frame's turns from their lines, not their characters.* One turn less in a table chat, none in code and maths, more with pictures.
- *Drawing the screen above a chat in quarters.* Halved one stretch in maths chats (105 to 50 ms at 4x) that comes after the chat is up; the longest is the first frame.

**What stops the rest.** The longest stretch of work did not move: a new maths chat holds the page for about 170 ms at full speed at 4K (about 370 at 4x), nearly all of it the browser styling and laying out KaTeX's elements. A code or picture chat takes about 60 ms. A big board seen for the first time is its first drawing. (All three, and the project page that said "Saving…": next section.)

**The start-up rows** came out empty in the real window whenever it was behind another: the app marks `<html data-behind>` then, which the driver took for a tab behind another. Repaired, with the "page created" row, which read a time that was never kept. This Mac, 3 starts: page made 176, shell, message box and chat 438 ms.

**Not measured:** Windows, and moving around in the real window (Chromium stands in for WebView2). Checked in the page with real mouse and touch input: drafts and the scroll place are kept, a press and its click open once, a locked chat shows none of its text, and at 390 px a tap opens on the way up without bringing the keyboard up.

## The last slow openings: maths, the first board, a project's page (T222, 23 December)

Branch `work/w7-last-slow` against `d8d5065c`, the same steps as above, built pages before and after in turns on one release binary: 7 rounds a side and screen, behind the build lock, load 3 to 10. Three maths chats and four short ones a round, one project page and one first board. ms from the button going down, median (worst); *block* is the median of each opening's longest single stretch of work.

| | 4K, before | after | block | laptop, 4x slower, before | after | block |
|---|---|---|---|---|---|---|
| First board since the start (a big one) | 441 (469) | **128** (149) | 245 → 57 | 825 (851) | **284** (322) | 461 → 120 |
| Next big board, new | 113 (116) | **101** (119) | 34 → 33 | 242 (265) | **194** (226) | 107 → 83 |
| Small board, new | 54 (79) | 48 (53) | 33 → 32 | 104 (145) | 93 (137) | 63 → 54 |
| Chat full of maths, new | 176 (250) | **124** (242) | 148 → 98 | 351 (426) | **246** (301) | 297 → 202 |
| Project page | 135 (216) | **36** (40) | 32 → 33 | 156 (195) | **63** (71) | 40 → 59 |
| Short chat: new, seen | 48, 29 | 44, 32 | 37 → 34, 32 → 32 | 88, 46 | 84, 40 | 70 → 66, 40 → 30 |
| Seen: maths chat, board | 46, 30 | 41, 23 | 43 → 33, 32 → 32 | 58, 44 | 57, 39 | 54 → 54, 40 → 35 |
| A key: in a short chat, in a maths chat | 4.5, 5.4 | 3.2, 4.1 | | 9.6, 10.3 | 5.1, 7.5 | |

The slowest of a run's 24 keys went both ways (4K: 9.8 → 13.3 and 9.4 → 14.6; laptop: 14.0 → 11.6 and 14.9 → 17.5): one key a run, so mostly noise, but not shown to be better.

**The causes**
- **The first board restyled every open chat.** It put the cards' colours on the page (`wearTheme`, a `<style>` with `:root` colours), which marks every element there. Hidden tabs put that off, until the browser's autofill looked for form fields 100 ms later and had them all done at once: 17,400 elements with three maths chats behind, just before the board could be drawn. The colours go on with the theme at the start now. So the cost of a first board grew with what else was open; a trace of a board alone does not show it.
- **A board was asked for only once its tab was drawn.** It is asked for as the mouse goes down (`lib/boardAhead.ts`), and again if it changes before the tab takes it. `syncMath` also laid the page out once for each formula; it measures the canvas once.
- **A formula was 300 React elements.** KaTeX's HTML was parsed and built again as elements, 9,000 in a first screen of maths. It is set as the HTML it is (`rehypeKatexHtml`); the guest page keeps the old way, as its rules forbid styles in HTML.
- **85 selectors were tried on every element.** One ending in a list, `:is(.a, .b)`, can't be filed by the browser under a class. The build writes them out as separate selectors of the same weight (`scripts/css-buckets.ts`). These were about a third of the styling time of a maths chat.
- **The project page waited for the button to come up** (80 ms here), as its menu row opened on the click. The page itself takes 16 to 40 ms; the 135 → 191 in the table above was one sample a side. It never saved itself: the form was filled after it was drawn, which looked like an edit, so it said "Saving…" and read the lists again. A tag's form did write itself.

**What is left.** A new maths chat is one stretch of about 100 ms at 4K: KaTeX, then styling and laying out some 9,000 elements that are all in view. Drawing them in parts would show an answer with holes in it, or make it jump. The MathML half, a tenth to a fifth of it, is what a screen reader reads.

**The same once open:** every element's computed style and box, before and after, in the dark, see-through and light looks, on short, maths, table and code chats, two boards, Settings and home (glass was compared before the last two board changes). At 390 px the maths chat looks the same.

**Not measured:** Windows, and the Mac's own window (WebKit).

## How it is measured

`node scripts/perf/perf.mjs <release binary> --seed heavy --screen 4k --cpu 3` plays the same steps every time (`scripts/perf/driver.js`) on a release build, on a test profile of its own:

- **small:** 200 chats of 20 messages, 20 boards. **heavy:** 10,000 chats, one of them with 2,000 messages, half of those answers with code, tables, diagrams and maths.
- **Screens:** *4k* is the monitor (3840x2160 at 100%, 4.17 ms a frame). *laptop* is the Surface Laptop Studio's own (1600x1067 at 150%, 8.3 ms).
- **Chromium 131 stands in for WebView2** (the same engine). Frames aren't capped, so the time between two frames is what one costs. **The page's CPU is slowed 3 times** to stand for the Surface's i7-11370H, 6 times for a bad day.
- A step is timed from the click (button up, after being down for 80 ms, as a hand does it) until the frame that shows the result has been handed over.
- `scripts/perf/compare.mjs` takes **before and after in turns** (A B A B), notes how busy the Mac was before and after each round, and repeats a round that shared the Mac with a compiler.

**What it can't show.** Only the page is slowed: SQLite, the disk, raster threads and the GPU run at this M4 Pro's speed, so starting the process and drawing pixels will be slower on the Surface than here. There was no Windows machine. And slowing works by stopping the thread about 2 ms at a time, so many short frames read 2 to 2.5 ms longer than they are: for **work per frame**, the table at full speed ("1x") times 3 is the better guess.

To see it on the real machine: **Settings > Data > Speed report** (or `GET /api/speed-report`) gives launch times, how long actions took, frame times on this screen, the GPU that draws, what MultiZone used while open, state by state ([PERFORMANCE_IDLE.md](PERFORMANCE_IDLE.md#while-it-is-open-state-by-state)), disk and battery, as text to copy. It holds no chat text, names or file paths, and is sent nowhere.

## Before and after

Milliseconds unless marked, before → **after**. Each side is two rounds, taken in turns. No round shared the Mac with a compiler; its load average was 2.5 to 6.7, as others were working on it. Spread: half of the rounds' medians are within 1% of the figure given, nine in ten within 4%.

**The monitor, one chat open, CPU slowed 3 times.** Small is 200 chats, heavy is 10,000 and a 2,000-message chat.

| | small, median | p95 |  | heavy, median | p95 |  |
|---|---|---|---|---|---|---|
| Page opened to last chat on screen, ready to type | 243 → **169** | 295 → 183 | 1.4x | 3.2 s → **275** | 4.5 s → 290 | 12x |
| Open a chat not seen yet | 78 → **71** | 183 → 96 | 1.1x | 871 → **64** | 1.1 s → 69 | 14x |
| Switch to a chat seen before | 69 → **60** | 76 → 67 | 1.2x | 481 → **51** | 485 → 52 | 9.5x |
| Switch to the 2,000-message chat | – | – | – | 484 → **72** | 498 → 76 | 6.7x |
| Open Settings | 84 → **17** | 123 → 21 | 4.9x | 2.5 s → **29** | 2.6 s → 30 | 87x |
| Close Settings | 84 → **12** | 94 → 27 | 6.9x | 2.5 s → **26** | 2.5 s → 30 | 96x |
| Open the palette | 93 → **19** | 101 → 24 | 4.9x | 2.4 s → **30** | 2.4 s → 32 | 78x |
| Close the palette | 76 → **8.1** | 83 → 11 | 9.5x | 2.4 s → **22** | 2.4 s → 26 | 107x |
| Open a board | 34 → **31** | 46 → 35 | 1.1x | 453 → **43** | 455 → 55 | 11x |
| Search in the sidebar | 163 → **31** | 166 → 53 | 5.2x | 282 → **62** | 324 → 119 | 4.6x |
| Send, until the answer starts | – | – | – | 1.0 s → **303** | 1.0 s → 303 | 3.3x |
| A key in the composer | 2.6 → **3.0** | 21 → 20 | 0.9x | 4.7 → **1.4** | 8.5 → 20 | 3.4x |
| A key while an answer streams | – | – | – | 13 → **6.8** | 29 → 11 | 1.9x |
| Window moved to the other screen (longest frame) | 130 → **126** | 148 → 137 | 1.0x | 311 → **112** | 384 → 145 | 2.8x |

**Frames, heavy profile** (goal 4.17). 3x stands for the Surface; 1x is this Mac, free of the slowing's own spikes.

| | heavy 3x, median | p95 |  | heavy 1x, median | p95 |  |
|---|---|---|---|---|---|---|
| An answer streams in the 2,000-message chat | 7.2 → **2.2** | 16 → 6.7 | 3.3x | 1.6 → **0.5** | 8.6 → 1.8 | 3.3x |
| Scroll down it | 6.8 → **3.9** | 12 → 7.5 | 1.7x | 2.5 → **1.8** | 4.8 → 3.2 | 1.4x |
| Scroll up it (older turns come in) | 7.0 → **3.8** | 2.3 s → 23 | 1.8x | 2.6 → **1.7** | 1.0 s → 9.8 | 1.5x |
| Drag a pane's edge, small chat | 15 → **4.3** | 18 → 6.9 | 3.4x | 7.8 → **2.0** | 8.8 → 2.7 | 3.8x |
| Drag a pane's edge, 2,000-message chat | 15 → **11** | 17 → 13 | 1.4x | 7.7 → **5.0** | 8.5 → 5.6 | 1.6x |
| Scroll the sidebar | 0.3 → **0.2** | 13 → 3.7 | 1.3x | 0.2 → **0.2** | 4.8 → 1.6 | 1.0x |

**Other set-ups, small profile:** four panes open (three chats and a board), the Surface's own screen, and the page slowed 6 times.

| | 4 panes, median | p95 |  | laptop, median | p95 |  | 6x, median | p95 |  |
|---|---|---|---|---|---|---|---|---|---|
| Page opened to last chat on screen, ready to type | 475 → **317** | 514 → 351 | 1.5x | 237 → **147** | 257 → 160 | 1.6x | 513 → **310** | 555 → 329 | 1.7x |
| Open a chat not seen yet | 93 → **93** | 223 → 112 | 1.0x | 69 → **51** | 168 → 64 | 1.4x | 363 → **189** | 370 → 195 | 1.9x |
| Switch to a chat seen before | 91 → **82** | 95 → 89 | 1.1x | 57 → **47** | 63 → 51 | 1.2x | 137 → **106** | 154 → 118 | 1.3x |
| Open Settings | 114 → **22** | 131 → 32 | 5.2x | 74 → **17** | 93 → 22 | 4.5x | 174 → **33** | 178 → 36 | 5.3x |
| Close Settings | 113 → **16** | 118 → 21 | 7.2x | 75 → **12** | 85 → 23 | 6.1x | 166 → **21** | 174 → 30 | 7.9x |
| Open the palette | 115 → **23** | 127 → 31 | 5.1x | 78 → **18** | 96 → 26 | 4.2x | 176 → **43** | 180 → 45 | 4.1x |
| Close the palette | 100 → **12** | 105 → 14 | 8.2x | 64 → **8.9** | 71 → 11 | 7.2x | 148 → **13** | 153 → 18 | 11x |
| Open a board | 46 → **47** | 71 → 49 | 1.0x | 35 → **33** | 44 → 38 | 1.1x | 80 → **66** | 85 → 79 | 1.2x |
| Search in the sidebar | 165 → **36** | 169 → 57 | 4.6x | 161 → **29** | 169 → 52 | 5.5x | 178 → **59** | 186 → 66 | 3.0x |
| A key in the composer | 4.0 → **3.8** | 13 → 16 | 1.1x | 1.4 → **1.4** | 19 → 19 | 1.0x | 3.7 → **3.5** | 24 → 23 | 1.1x |
| Window moved to the other screen (longest frame) | 120 → **115** | 154 → 145 | 1.1x | 131 → **118** | 154 → 155 | 1.1x | 108 → **114** | 137 → 150 | 0.9x |
| Drag a pane's edge, small chat | 7.5 → **6.5** | 11 → 9.3 | 1.2x | 11 → **5.6** | 18 → 8.6 | 1.9x | 18 → **9.6** | 26 → 16 | 1.9x |
| Scroll the sidebar | 3.4 → **3.3** | 94 → 86 | 1.0x | 0.7 → **0.7** | 91 → 104 | 1.0x | 2.9 → **2.4** | 115 → 94 | 1.2x |

Three rows are not what they seem. *Scroll the sidebar* at p95 on the small profile is the time after the list has reached its end and nothing moves. *A key in the composer* at p95 (about 20 ms, before and after) is mostly waiting for the browser's next frame, not work: see `keys: work` in the raw output. Why that frame is late now and then was not found. *Window moved to the other screen* is one hitch of 0.11 to 0.15 s while everything is laid out at the new size: the heavy profile gained, the small one did not. Nothing stays blurred: the page is drawn again at the new scale.

**The real window on this Mac** (WebKit, full speed, capped at 60 frames a second, so 17 is the best a frame can read). Launch is from starting the process:

| | small, median | p95 |  | heavy, median | p95 |  |
|---|---|---|---|---|---|---|
| Window shown | 134 → **135** | 140 → 140 | 1.0x | 132 → **131** | 137 → 139 | 1.0x |
| First pixels | 384 → **432** | 432 → 447 | 0.9x | 4.2 s → **486** | 4.3 s → 503 | 8.7x |
| Last chat on screen, ready to type | 935 → **489** | 943 → 501 | 1.9x | 6.4 s → **665** | 6.5 s → 682 | 9.6x |
| Open a chat not seen yet | 117 → **90** | 139 → 94 | 1.3x | 2.4 s → **137** | 2.4 s → 143 | 17x |
| Switch to a chat seen before | 114 → **90** | 121 → 95 | 1.3x | 2.3 s → **137** | 2.3 s → 148 | 17x |
| Switch to the 2,000-message chat | – | – | – | 2.3 s → **158** | 2.3 s → 159 | 15x |
| Open Settings | 101 → **35** | 106 → 40 | 2.9x | 1.9 s → **55** | 1.9 s → 56 | 35x |
| Close Settings | 112 → **30** | 118 → 37 | 3.7x | 2.0 s → **50** | 2.0 s → 52 | 40x |
| Open the palette | 104 → **36** | 108 → 40 | 2.9x | 1.9 s → **51** | 1.9 s → 52 | 38x |
| Close the palette | 97 → **25** | 100 → 30 | 3.9x | 1.9 s → **41** | 1.9 s → 42 | 46x |
| Open a board | 109 → **47** | 111 → 62 | 2.3x | 455 → **75** | 465 → 76 | 6.1x |
| Search in the sidebar | 184 → **50** | 185 → 69 | 3.7x | 1.7 s → **82** | 1.7 s → 150 | 21x |
| Send, until the answer starts | – | – | – | 1.9 s → **162** | 1.9 s → 162 | 12x |
| A key in the composer | 7.0 → **7.0** | 14 → 14 | 1.0x | 10 → **8.5** | 17 → 15 | 1.2x |
| A key while an answer streams | – | – | – | 14 → **10** | 24 → 17 | 1.4x |
| An answer streams in the 2,000-message chat | – | – | – | 17 → **17** | 21 → 19 | 1.0x |
| Scroll down it | – | – | – | 16 → **17** | 20 → 21 | 0.9x |
| Scroll up it (older turns come in) | – | – | – | 17 → **17** | 22 → 23 | 1.0x |
| Drag a pane's edge, small chat | 59 → **17** | 63 → 18 | 3.4x | 154 → **17** | 159 → 18 | 9.1x |
| Drag a pane's edge, 2,000-message chat | – | – | – | 155 → **17** | 163 → 18 | 9.1x |
| Scroll the sidebar | 17 → **17** | 18 → 19 | 1.0x | 17 → **17** | 18 → 19 | 1.0x |
| memory after use, MB | 722 → **707** | 731 → 729 | 1.0x | 760 → **632** | 760 → 632 | 1.2x |


## What made the difference

| Change | What it did |
|---|---|
| **One CSS rule for the launch screen** (`.mz-splash ~ *`) | It marked every element in the app as "depends on what comes before it", so putting a message in a chat made the browser work out the style of the whole chat again: 2,975 elements, now 1. A second rule of the same kind did it for every dialog, menu and palette. `scripts/css-cost.test.mjs` stops either coming back. |
| **The sidebar holds only the rows near the view** | 10,000 chats were 97,000 elements; now about 2,000. Scroll height, arrow keys, Home and End are unchanged. |
| **Tabs behind another are not laid out** | Eight open tabs cost one tab's work on a resize or a streamed word. |
| **A chat draws what is on screen first** | The turns above follow in the background, and give way to a key or a click. |
| **Only what changed is redrawn** | Opening a chat redraws two sidebar rows, not the list. A streamed word regroups the last round, not the chat. Answers drawn once are not parsed again. |
| **The app asks for its data first** | A 55 KB script asks for the lists and the last chat while the main script (1.6 MB) is still loading; the app is then drawn once, complete, rather than empty and again for each of some twenty answers. |
| **Less to load, less to wait for** | Boards, goals, study and files load after the app is up (main script 2.19 to 1.64 MB). The window no longer waits for MCP servers, file watchers and sweeps. |
| **The launch cover leaves when the app is ready** | It used to stay 620 ms whatever happened. A launch that is ready in 200 ms shows no cover at all. **This is the one visible change:** on a fast start the animated "M" is not seen. Since 23 December what is shown is a setting: [No blank window at the start](#no-blank-window-at-the-start-t241-23-december). |
| **The Mac window no longer restyles the app for a dialog or a drag** | Three habits of WebKit: it restyled everything when a dialog was added after the app's root, when Settings took its own style sheet away with it, and at each new width of a chat (a CSS container). Settings and the palette went from about 100 to 30 ms, dragging an edge from 155 to 17 ms a frame. Chromium was not affected. |
| **Search answers as you type** | It waited 140 ms after each key; it now waits about twice what the last search took. |

## Tried and dropped

- **Unmounting turns far from the view** in a long chat: the median frame while scrolling up went from 3.4 to 7.6 ms, and a resize gained nothing. The browser already skips what is off screen.
- **Adding earlier turns five at a time** rather than forty: p95 work a frame while scrolling up 8.5 to 9.3 ms, and a wheel step was lost now and then as they came in.
- **Asking Windows for the faster GPU** by default: see below.

## Which GPU draws, on a laptop with two

WebView2 draws on the integrated GPU (the Iris Xe) unless told otherwise, and a page can't ask: `powerPreference` is ignored. An app can pass `--force_high_performance_gpu` to WebView2 when it starts. One developer reports it works, another that it made things jerky, and it costs battery. Where the 4K monitor is wired to the integrated GPU, each frame drawn on the RTX would be copied across at 4K 240 times a second. So the default is unchanged; the speed report says which GPU draws, and a trial on the Surface would settle it. Two things to try there first, no build needed: plug the monitor into the port wired to the RTX if there is one, and Windows Settings > Display > Graphics > High performance (it may need to name `msedgewebview2.exe`; not verified).

## What stops the rest

What is still over the goal, and why. "3x" numbers stand for the Surface.

| Over the goal | Now | What stops it |
|---|---|---|
| Switching to a chat, tab or board (one or two frames, 4 to 8 ms). *Since improved: see [Switching chats](#switching-chats-16-december)* | 47 to 82 ms | Bringing back a tab means style, layout and paint for everything in it: the 2,000-message chat is about 30,000 elements. The docking library (Trellis) also asks for a layout in the middle of the flip. A chat kept to what is on screen does the same in 4 to 8 ms (next section). |
| Settings and the palette | 12 to 30 ms | Building the dialog's own contents, once each time it opens. |
| Dragging a pane's edge beside a long chat | 11 ms, p95 13 | Every line on screen is wrapped again at each width. A short chat is at 4.3. |
| Scrolling up a long chat | 3.8 ms, p95 23 | Forty older turns come in at once, with their code, tables and diagrams. Each diagram carries its own style sheet, which makes the browser look at the whole page again (about 2.5 ms at full speed, twice). |
| Scrolling down, and an answer streaming | 3.9 and 2.2 ms, p95 7.5 and 6.7 | Partly the slowing itself: at full speed the p95s are 3.2 and 1.8. |
| Launch | page ready in 169 ms (small), 275 ms (heavy), after the process and the web view have started | Starting WebView2 can't be shortened from inside the app, and its time on the Surface isn't known. The speed report has it. |
| Sending in a profile of 10,000 chats | 303 ms | The server's round trip, then the whole chat list is read again. Not noticeable at 200. |


## Boards

Measured 16 December 2026 (w1), branch `work/w1-boardspeed` against the commit it started from (`efc2ff36`, 0.23.8's line).

**In short.** On a board of 10,000 strokes the saves no longer stop the pen, and dragging everything, undoing many steps and rubbing out are smooth. A board of 1,500 strokes was already inside 4.17 ms at full speed for nearly everything; the gain there is dragging everything. **Still slow:** the moment after an agent changes a very full board. Resizing and turning everything at once was slow too, until 17 December: see the next part.

### How it is measured

`node scripts/perf/perf.mjs <release binary> --board full,huge --screen 4k --cpu 3` (`scripts/perf/board.mjs`) opens the real app's page in Chromium and sends real pointer, wheel, touch and key events; a pen's come about 240 a second, with pressure. Nothing inside the app is called.

- **Boards:** *empty*; *page* (about 150 strokes, shapes, text); *full* (1,500 strokes); *huge* (10,000, spread out); *mixed* (maths, notes, tied shapes); *pictures*; *book* (40 pages); *busy* and *crowded* (1,500 and 10,000 strokes with a bit of everything). `--only`, `--prof` and `--soak` pick steps, say where one's time goes, and go on for some minutes.
- **A frame** is the time from its start to the next one's, with no cap, counted when the board drew or the frame ran over 4.17 ms. **Ink** is the time from the pen's own report to its ink being handed over.
- Before and after are taken in turns through a lock, so nothing else heavy ran on the Mac; its load average was 3.5 to 5.2.

**What Chromium on this Mac can't tell:** what the Iris Xe needs to put 4K on the screen (drawing off the main thread is not in these numbers), a real pen and its driver, and real 240 Hz. Settings > Data > **Speed report** now times the same things on the real machine: frames while drawing, panning and zooming, and pen to ink, by kind only.

### Before and after

Milliseconds, before → **after**, p95 and then the single worst frame. 3840x2160 at 100%: two rounds at full speed, one slowed 3 times. The Surface's own screen (1600x1067 at 150%), slowed 3 times: one round.

| 10,000 strokes | 4K, full speed | | 4K, slowed 3x | | Surface, slowed 3x | |
|---|---|---|---|---|---|---|
| | p95 | worst | p95 | worst | p95 | worst |
| Draw a long stroke | 0.4 → **0.4** | 95 → **17** | 2.4 → **2.4** | 205 → **14** | 2.5 → **2.4** | 206 → **14** |
| A save while drawing | 0.5 → **0.5** | 88 → **17** | 2.5 → **2.4** | 199 → **17** | 2.5 → **2.4** | 201 → **17** |
| Rub out | 2.2 → **0.9** | 93 → **10** | 9.0 → **3.0** | 208 → **6.7** | 7.3 → **3.1** | 206 → **12** |
| Ten undos | 58 → **2.7** | 61 → **4.6** | 129 → **6.0** | 129 → **6.0** | 127 → **7.0** | 127 → **7.0** |
| Drag a few | 0.7 → **0.8** | 92 → **4.2** | 3.1 → **4.1** | 196 → **13** | 3.1 → **4.1** | 7.8 → **18** |
| Drag everything | 47 → **0.4** | 86 → **13** | 1,226 → **3.2** | 1,226 → **25** | 1,205 → **2.3** | 1,205 → **28** |
| Drag everything, zoomed out | 114 → **2.7** | 166 → **27** | 856 → **6.9** | 856 → **101** | 826 → **7.2** | 826 → **57** |
| Pan with the wheel | 0.4 → **0.4** | 86 → **4.3** | 2.3 → **2.3** | 194 → **58** | 2.3 → **6.0** | 39 → **54** |
| Wheel zoom, far to near | 3.0 → **2.4** | 25 → **28** | 6.9 → **3.9** | 23 → **6.4** | 6.9 → **7.0** | 12 → **11** |
| Pinch | 0.6 → **0.7** | 11 → **13** | 2.8 → **3.3** | 14 → **6.5** | 2.3 → **2.3** | 17 → **5.8** |

Ink behind the pen while dragging everything: median 30 → **0.5**, p95 62 → **0.7** (4K, full speed). First ink of the eraser: 25 → **5.5**.

| 1,500 strokes | 4K, full speed, p95 | 4K, slowed 3x, p95 | Surface, slowed 3x, p95 |
|---|---|---|---|
| Draw a long stroke | 0.4 → **0.4** | 2.4 → **2.4** | 2.4 → **2.5** |
| Rub out | 0.6 → **0.5** | 2.4 → **2.9** | 2.2 → **2.2** (taken again; one earlier round read 9.7) |
| Drag everything | 2.7 → **0.4** | 15 → **2.4** | 8.7 → **2.3** |
| Drag everything, zoomed out | 5.2 → **0.5** | 15 → **2.9** | 14 → **2.7** |
| Wheel zoom, far to near | 2.2 → **2.3** | 4.0 → **3.9** | 5.7 → **5.7** |
| Pan, pinch, highlighter, drag a few | 0.6 or less, as before | 2.6 or less, as before | 2.4 or less, as before |

**An agent changes the board while you draw** (10,000 strokes, 4K, full speed, two rounds): the longest stop 725 and 753 → **281 and 302**. After five such changes the page held 118 and 131 MB with the fix, 250 and 105 without: two samples each and wide apart, so count on up to about 25 MB more, not on a saving.

**A board behind another tab** gives its painted pictures back: ten boards at 4K held 981 MB, now **178 MB**. Ten more minutes of every step on the 10,000-stroke board took the page from 49 to 59 MB and its pictures from 141 to 156 MB (4K, one run, after only).

**The other boards** (empty, page, mixed, pictures, book; 4K, full speed, one round): drawing, highlighter, eraser, lasso, pan and pinch were at 3 ms or less at p95 before and are the same now. On *mixed*, whose maths and tied shapes are worked out again at each step, dragging everything is level too (4.4 → 4.2, zoomed out 6.1 → 6.8), and resizing everything is 41 ms a frame in both.

### What made the difference

| Change | What it did |
|---|---|
| **A save sends what changed** | It sent the whole board, 10 MB for one line. The app checks the number of items it counts from, and asks for the whole board when anything doesn't add up. |
| **Dragging everything moves one picture** | The painted tiles go along with the pen; what was dragged is painted into place bit by bit after the drop, not all in one frame. |
| **The eraser looks only at lines near it** | It went through every point of every line at each report. |
| **Big jobs are cut up** | Writing out many changed items, and painting tiles after a zoom, stop after about 2 ms and go on in the next frame. |
| **A merge writes each item out once** | It did so three or four times for each of 10,000 items, at every change of an agent's. |

Nothing is drawn in another way: `board-fuzz.mjs` compares every pixel with a fresh painting (1,200 steps, none different). Saves were compared with the app's stored list after each of 1,326 saves, on boards whose items were frozen, with agents, restored versions and lost answers mixed in: none differed. (Both are in the test harness, not in the repository.)

### Resizing, turning and moving everything (17 December)

Measured 17 December 2026 (w3), branch `work/w3-boardspeed` against the commit it started from (`b19dea8f`). Same script and Mac, steps "resize everything", "turn everything" and "move everything in view" (`--only`), the page built twice and shown by one debug binary (`--dist`), two rounds a side, before and after in turn through the lock; load average 3.6 to 5.2. Two new boards hold a bit of everything, as a real page does: *busy* (1,500 strokes, highlighter, notes with ink on them, boxes tied by arrows, type, maths, pictures) and *crowded* (the same round 10,000 strokes). The action bar is off in these runs: an older build's bar covered the turn handle for a pen.

**Grab** is the longest frame in the first 100 ms of a drag, **drop** the longest in the 300 ms after letting go, **sharp** the time from letting go until the last tile is painted again.

| p95 of a frame, then the worst, ms | 4K, full speed | | Surface, slowed 3x | | 4K, slowed 3x | |
|---|---|---|---|---|---|---|
| | p95 | worst | p95 | worst | p95 | worst |
| Resize, 1,500 strokes (*full*) | 11 → **4.6** | 59 → **39** | | | | |
| Turn, 1,500 (*full*) | 14 → **3.0** | 28 → **17** | | | | |
| Resize, 1,500 and the rest (*busy*) | 28 → **3.9** | 35 → **17** | 56 → **11** | 64 → **29** | 64 → **11** | 75 → **32** |
| Turn, *busy* | 18 → **3.7** | 53 → **17** | 117 → **7.5** | 177 → **18** | 123 → **8.7** | 195 → **18** |
| Move, *busy* | 9.0 → **2.5** | 29 → **12** | 25 → **7.3** | 94 → **36** | 24 → **6.5** | 74 → **15** |
| Resize, 10,000 and the rest (*crowded*) | 748 → **4.0** | 762 → **29** | 189 → **10.5** | 419 → **43** | | |
| Turn, *crowded* | 709 → **3.7** | 854 → **26** | 209 → **9.7** | 357 → **29** | | |
| Move, *crowded* | 89 → **2.0** | 122 → **17** | 727 → **8.3** | 727 → **37** | | |
| Resize, 10,000 strokes alone (*huge*) | 839 → **5.0** | 891 → **36** | | | | |
| Turn, *huge* | 76 → **3.1** | 797 → **20** | | | | |

Grab and drop, worst of both rounds: on *crowded* at 4K, full speed, resizing 94 and 762 → **7.9 and 29**, turning 128 and 854 → **4.9 and 26**, moving 54 and 89 → **4.4 and 17**; on the Surface, slowed 3x, resizing 189 and 419 → **24 and 43**, turning 209 and 357 → **11 and 29**, moving 126 and 727 → **13 and 37**. On *busy*, Surface, slowed 3x: turning 41 and 67 → **11 and 17**. Ink behind the pen while dragging (p95): *crowded*, 4K, resizing 748 → **6.2**.

Frames over 8.33 ms (a 120 Hz screen's frame), Surface slowed 3x: resizing *busy* 65% → **18%**, turning 43% → **3%**, moving 95% → **3%**; *crowded* 45, 42 and 47% → **21, 7 and 5%**. Over 4.17 ms at 4K and full speed, resizing and turning *full* and *busy*: 79 to 92% of frames → **2 to 6%**.

**Later:** the last tiles are sharp again 0.1 s after letting go on *crowded* at 4K (81 before), and 0.3 to 0.5 s on the Surface slowed 3x (0.1 to 0.2 before): the work that held one long frame is now cut into small parts, and what was dragged stays on screen as its pictures meanwhile, so nothing flashes or jumps.

**Memory** (*crowded*, 4K, full speed, one round a side): 20 drags each taken back left the page at 40 MB before and **41** after (26 at the start). 20 more kept took it to 330 and **335** MB: undo holds the whole list for each step, as before. While 40 or more lines are chosen their pictures are kept ready for the next drag: 26 to 49 MB at 4K, given back when nothing is chosen.

**Everything else is as fast as it was** (*full* and *huge*, every other step, 4K, full speed, one round a side): drawing, highlighter, rubbing out, lasso, dragging a few or everything, panning, pinching, zooming, undo and redo stay at a p95 of 0.3 to 2.8 ms on both sides; single worst frames move both ways between runs. Dragging or moving all of *huge*, which is ink only and still goes as the painted tiles, is the exception: p95 0.5 to 1.1 → **1.2 to 1.6** (still a third of a 240 Hz frame), letting go 11 → **17** ms, measured twice each. Part of it is the pictures kept ready for a turn, which hold graphics memory meanwhile: without them it read 1.3 and 10, but the first frame of a resize was 32 ms instead of 7.

**The same result:** what is saved after resizing (from a corner, a side, with Shift, from the middle with Alt, bigger and smaller), turning (by mouse, pen and finger, with Shift), moving (with Shift, past the edge of the view, a copy with Alt), part of a page resized and turned, a turn and then a resize, a zoom or a theme change in the middle of a drag, was compared item by item with the old build's (`pw/board-lift.mjs --same`): 19 of 21 identical, and each puts back with one undo. The other two are Esc in the middle of a drag, which the old build ignored for a turn and a move: it now puts everything back. `scripts/board-held.test.mjs` checks the late list against the old sums for every kind of item.

| Change | What it did |
|---|---|
| **Ink goes as pictures** | When more than 40 of the chosen are lines, a turn, a resize or a move with ties paints the ink once into a picture of the view and one of the whole (`lift.ts`), and each frame lays those down where the hand has them. What is not ink (notes, boxes, type, maths, arrows tied to them) is drawn fresh each frame, in layers, so what covers what stays as it was. |
| **The pictures are kept up to date** | In the time each frame has left (about 1.5 ms) the picture is painted again as it should look now, a little at a time, and swapped when whole: lines keep their right width and are sharp a moment later. Prepared in idle time as soon as much is chosen, so the first frame of a drag is light. |
| **Nothing is worked out until it is asked for** | The new points of 10,000 lines are worked out when the save or the next tool asks for them (`lineBy`), and boxes and tiles after the drop in 2 ms parts, with the pictures shown until it is done. |
| **The box from a few points** | The box round turned ink comes from the outermost points (a few dozen for 10,000 lines), not from every point at every step. |

### An agent's change, a picture, saves and letting go (17 December, evening)

Measured 17 December 2026 (w3), branch `work/w3-boardagent` against the commit it started from (`2826f717`): a release build of each, each with its own page, on *huge* (10,000 strokes) and *crowded*, through the lock. The Mac was shared with other work: load 3.4 to 8.4. 4K at full speed two rounds a side, the Surface slowed 3x one.

| ms, before → after | 4K, full speed | Surface, slowed 3x |
|---|---|---|
| An agent adds things while you draw: the longest stop | 732 → **17 to 282** (three runs) | 1,023 → **29 to 545** (two runs) |
| A picture for an agent: until it is back | 689 → **400** | 750 to 882 → **380** |
| A picture: the longest stop of the page meanwhile | 510 → **141** | 786 → **220** |
| A save while drawing: the worst frame | 41 → **11** | 18 → **18** |
| Letting go of everything dragged (*huge*) | 46 → **17** | 29 → **21** |
| Letting go of a resize, a turn, a move (*crowded*, one round) | 41, 24, 16 → **28, 19, 18** | |

**After a kill of the app** while writing on the 10,000-stroke board (`pw/board-kill-big.mjs`, `kill -9` after 2 to 6.5 s of writing, eight rounds a side): before, the last **0 to 2.4 s** of writing was lost (median 1.3 s); after, **0.06 to 0.93 s** (median 0.6 s).

| Change | What it did |
|---|---|
| **An agent's change comes as what changed** | The app keeps what each recent write changed (`steps` in `commands/boards.rs`; an agent's whole list is matched item by item, whatever order its fields are in). A tab asks `GET /api/boards/:id?since=<its revision>&of=<its count>` and gets `itemsSince`, applies it to the list it has, and merges by identity (`mergeKnown`, the same result as before): nothing that stayed is read, compared or painted again. Anything that does not add up (another count, a revision not kept, a list written another way) is read whole, as before. A write without `baseRev` that meets another is worked out again on top of it, so each step is exact. |
| **A picture starts from what is open** | From the open tab's list (or the one drawn last), and only what changed since; only what is near the part asked for is painted, and ink thinner than a pixel there is a plain line, many of one pen as one path, as the board paints it that far out. |
| **Saves are bounded** | A save waits 20 times the median of the last five saves, and at most 0.5 s, also while the pen is down (was the last one's, at most 2 s). |
| **A big save is written out as it goes** | 100 or more changed items are written as JSON text a little at a time and sent as it is (`update_board_json`, or the PATCH route's body), not written out again in one go. |

The same lists are saved: the board checks below pass, and `scripts/board-held.test.mjs` and `board-live.test.mjs` check the steps and the merge (2,000 random rounds against the merge by contents).

### Two fingers on a board (T217, 23 December)

The long frames of a pinch, 62 to 335 ms, were the app's, not the script's: the first touch after the page loads makes the bars grow to finger size 350 ms after the finger lifts, and their size (`--cell`) was passed on to every word in every chat card, whose style was all worked out again. It happens once a page load, and hardly shows on a board without cards, which is why the older numbers above are small. The size now stops at the cards, and the bars wait while a finger is down.

A production build of each side in one app, Chromium on an M4 Pro, in turn, 3 rounds each, through the lock. 24 chat cards, 6 of them writing; *both* adds 40 notes and a window card. The longest frame of the first pinch and the 0.9 s after it, ms, median (worst):

| First pinch | 4K, full speed | Surface, full speed | 4K, slowed 4x | Surface, slowed 4x |
|---|---|---|---|---|
| Chat cards | 72 (84) → **7** (48) | 53 (64) → **9** (10) | 131 (359) → **23** (24) | 185 (185) → **59** (97) |
| Both | 59 (65) → **9** (16) | 98 (98) → **7** (105) | 130 (166) → **32** (75) | 93 (106) → **15** (17) |
| 40 notes | 10 (13) → 12 (36) | 4 (10) → 4 (6) | 15 (18) → 15 (17) | 18 (19) → 14 (18) |

The Mac was busy (load 9 to 22), so single frames of 10 to 50 ms come and go on both sides. Not different beyond that: later pinches, the first 250 ms of a pinch, one finger panning and drawing, wheel zoom, wheel pan and a trackpad's pinch (a p95 of 2 ms or less after, at 4K and full speed).

**The slide on letting go.** Two fingers report one after the other, and the middle between them was kept between the two reports. When the page ran behind, a quick pinch then left at that false speed: with the page slowed 6 and 12x, 24 of 32 quick pinches slid more than 30 px (median 132, worst 1,965). Now 32 of 32 stay within 2 px.

**Left:** letting go of a pinch over writing cards still has a frame of 25 to 60 ms when slowed 4x, as before.

### What is left

| Over the goal | Now | What stops it |
|---|---|---|
| Moving all of 10,000 strokes of ink only | letting go 17 ms at full speed; p95 1.2 to 1.6 | The pictures kept ready for a turn are in graphics memory while the board is painted again. |
| After an agent changes a board of 10,000 strokes | most runs 17 to 77 ms, one 4K run 282 and one Surface run 545 | Not found: the merge and the read are a few ms now. Perhaps a full read when the steps are not all kept (after a save of more than 2 MB), or a garbage collection. |
| A picture of the board, for an agent | 0.4 s for all of 10,000 strokes | Painted in one go on the main thread, and the PNG made from it (0.1 s). |
| What a kill takes on a board of 10,000 strokes | up to 0.9 s of writing | The app still writes the whole list (10 MB) to the database at each save; a kill takes that write and the 0.5 s wait before it. |
| To a chat and back | frames of 20 to 35 ms | The tab flip: see "What stops the rest". |
| A single frame of about 17 ms now and then | in most steps | Chromium's own drop to 60 frames a second for a moment; it is in both columns. |


## Would another framework be faster?

Settled with prototypes rather than opinion. Each has a sidebar of 10,000 chats, tabs and panes, a composer that streams, and the same 2,000-message chat with markdown, code and tables, driven by the same steps against the same data. **None draws maths or diagrams**, so they have less to do than the app.

- **React, stripped:** the app's own framework with nothing else. Every long list is virtual: only the rows near the view exist.
- **Solid, stripped:** the same page in a lighter library.
- **GPUI 0.3:** Zed's native Rust UI. No web view at all.

4K at 100%, heavy profile, milliseconds, median / p95. Three rounds at full speed, two slowed, on the app as it was just before the Mac window fixes, which change nothing in Chromium.

| | The app now | React, stripped | Solid, stripped | GPUI (native) |
|---|---|---|---|---|
| Elements on the page, long chat open | 30,761 | 368 | 377 | none |
| Page (or window) ready | 174 / 190 | 108 / 135 | 123 / 136 | 55 |
| Switch to a small chat | 23 / 38 | 1.7 / 8.1 | 4.2 / 6.6 | 0.5 / 0.5 |
| Switch to the 2,000-message chat | 29 / 48 | 4.4 / 12 | 5.9 / 11 | 1.0 / 1.0 |
| A frame while an answer streams | 0.5 / 1.7 | 0.5 / 1.7 | 0.2 / 1.1 | 1.7 / 2.4 |
| A frame scrolling up | 1.3 / 9.1 | 0.1 / 0.9 | 0.1 / 0.9 | 0.8 / 1.1 |
| A frame scrolling down | 1.6 / 3.0 | 0.1 / 0.6 | 0.1 / 0.6 | 0.7 / 0.9 |
| A frame dragging a pane's edge | 4.4 / 5.0 | 1.3 / 2.9 | 1.3 / 2.7 | 0.8 / 0.9 |
| A key in the composer | 2.5 | 2.1 | 0.7 | 3.0 |
| **Slowed 3x:** switch, small chat | 46 / 55 | 3.6 / 4.3 | 1.5 / 3.7 | about 1.5 * |
| **Slowed 3x:** switch, long chat | 65 / 73 | 7.9 / 12 | 7.4 / 11 | about 3 * |
| **Slowed 3x:** scrolling up | 3.5 / 21 | 0.1 / 2.9 | 0.1 / 2.7 | about 2.4 / 3.3 * |
| **Slowed 3x:** dragging an edge | 10 / 13 | 1.4 / 6.0 | 1.2 / 4.5 | about 2.4 / 2.7 * |

\* GPUI can't be slowed the same way; these are its full-speed times multiplied by 3. Its numbers are CPU work per frame in the program; the web rows are work on the page's main thread. Neither includes the graphics card (GPUI's share was 0.1 to 2 ms a frame on this Mac; the web view's can't be read here).

**What it shows.** React is not what is slow: stripped, it is level with Solid, both 4 to 13 times faster than the app at switching chats. The cost is **how much page there is**. The app keeps 30,000 elements for a long chat where 370 are in view.

### On Windows

- **Any web version** runs in WebView2, as now: pen pressure, touch, dictation, input methods and screen readers keep working. What it costs to put 4K on the Iris Xe 240 times a second is not known for either kind.
- **GPUI** draws with Direct3D 11 straight to the window, taking the first graphics card Windows lists (as a rule the integrated one). From its source: input methods and screen readers are covered, **pen pressure and touch are not** (a pen arrives as a mouse), and it has no web view part.

### What a conversion costs

The interface is about 90,800 lines of TypeScript and 2,100 of CSS; the 126,000 lines of Rust behind it stay either way.

| | Slimmer, same framework | Solid | Native (GPUI) |
|---|---|---|---|
| To write again | the chat's message list and the tab flip | every component (about 60,000 lines); the docking library, markdown and the rest of the React parts replaced | everything on screen |
| Boards | unchanged | their frame around the canvas | drawn again from nothing, without pen pressure until GPUI has it |
| Maths, diagrams, PDFs, charts | unchanged | unchanged | no ready replacement for KaTeX, Mermaid, pdf.js |
| Phone app, browser app, guest pages | gain too | gain too | stay web: **two interfaces to keep in step from then on** |
| Screen readers, input methods | unchanged | checked again | built again, per platform |
| Risk | find in page, jump to a message, select across messages and scroll position must be made to work with rows that don't exist | everything | everything |

**Mixed: a native window with web parts inside.** Sidebar and chat native, boards and Settings in a web view. It sounds like the best of both, but text, themes, shortcuts and focus exist twice, native menus can't easily be drawn over a web view, each web view costs memory and a slow first show, and GPUI has no such part. Not worth it.

### Recommendation

**Stay with the web view and React, and make the chat a truly virtual list, then take the forced layout out of the tab flip.** The prototype says that is where the remaining time is: switching at about 8 ms instead of 65 on a slow machine, scrolling up at p95 3 ms instead of 21. The real app will land somewhere between, as its messages also carry maths, diagrams and tools. Every platform gains, and nothing is lost while it is built.

**The strongest case against it.** Native had every step inside 4.17 ms with room to spare at full speed, opened in a third of the time, and stays fast as features are added, where a web app has to be kept thin for ever. And nothing here measures the web view's own drawing at 4K 240 Hz on the Iris Xe: if the speed report shows frames missed there while the page is idle, a thinner page will not help and native is the answer. **So run the speed report on the Surface with the monitor attached before deciding.**

