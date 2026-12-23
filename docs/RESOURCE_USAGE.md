# Resource usage — what the WebView costs, and what is ours

2026-12-03 · measured on the Mac mini (Apple M4 Pro, 64 GB, macOS 15.3.1, a 1920×1080 display) · build 0.23.2 (`feat/0.21` at 8ec8a33), `cargo build --release`

The question was how much a native GPU UI (GPUI, iced, Slint) would save in passive resource use. This page answers it with numbers rather than guesses. It covers each of the four processes a Tauri window runs on macOS, five scenarios, and a bare `WKWebView` with nothing of ours in it, to show where WebKit's fixed cost ends and our code begins.

## How it was measured

- **Build.** Release, with the frontend embedded (`npm run build`, then `cargo build --release`). It ran on its own profile (`MULTIZONE_PROFILE=w2`) in a real window of 1280×800, the frontmost app unless a row says otherwise.
- **Processes.** The app process (`multizone`: Rust, tao/wry, and the AppKit side of the `WKWebView`) and the three WebKit XPC services that start with it: **WebContent** (JavaScript, DOM, layout and painting), **GPU** (compositing and canvas) and **Networking**.
- **Numbers.** These come from `proc_pid_rusage` (`RUSAGE_INFO_V6`), which needs no root for our own processes: CPU time, wakeups (package-idle plus interrupt), `ri_energy_nj` (the kernel's per-process energy estimate, so mW is energy over time) and footprint (what Activity Monitor calls Memory). There are no Activity Monitor or `powermetrics` figures, because `powermetrics` needs sudo, and `top`'s POWER column only repeats %CPU on this machine. The sampler is `rusage.py` in the session scratchpad. It samples every 5 s, and its "peak" is the worst 5 s window.
- **Timing.** Each scenario starts the app fresh, waits 20 s, then samples for **150 s**. The bare WebView rows sample for 120 s.
- **Noise.** Other workers' builds and four unrelated Python jobs were using the machine throughout. Per-process CPU time and energy are the process's own, so they hold up. Wall-clock effects such as scheduling latency do not.
- **Data.** The long chat is `scripts/seed-chat.mjs --messages 600`, the seeder's usual mix of prose, code, tables and Mermaid. The rich chat has two flowcharts, a sequence diagram and four KaTeX blocks, followed by an HTML cheat sheet in its sandboxed frame. The bottom of the chat is on screen: one diagram and the cheat sheet, with the maths just above. Streaming is `mix=3 tokens=4000 delay=35` from the mock: realistic markdown, about 28 tokens/s, for the whole window. The effects scenario is `particles` with frosted glass.

Columns: footprint now / peak (MB) · CPU % of one core, average / peak 5 s · wakeups per second · energy, average / peak (mW).

## Results (before the fixes)

### 1. Idle on the home screen (composer focused)

| Process | Footprint | CPU avg / peak | Wakeups/s | Energy avg / peak |
|---|---|---|---|---|
| app | 34 / 35 | 0.40 / 0.6 | 74 | 3.6 / 4.5 |
| GPU | 241 / 255 | 0.44 / 0.6 | 16 | 4.7 / 5.5 |
| WebContent | 75 / 121 | 0.47 / 0.6 | 24 | 5.2 / 6.1 |
| Networking | 5 / 7 | 0.00 | 0 | 0.0 |
| **total** | **355** | **1.3** | **114** | **13.5 mW** |

### 2. Idle with the 600-message chat open

| Process | Footprint | CPU avg / peak | Wakeups/s | Energy avg / peak |
|---|---|---|---|---|
| app | 45 / 46 | 1.09 / 1.7 | 93 | 12.2 / 13.4 |
| GPU | 243 / 259 | 0.44 / 0.6 | 15 | 4.8 / 5.3 |
| WebContent | 119 / 207 | 1.43 / 2.3 | 22 | 18.5 / 21.0 |
| Networking | 6 / 7 | 0.01 | 3 | 0.1 |
| **total** | **413** | **3.0** | **133** | **35.6 mW** |

### 3. Idle with Mermaid, KaTeX and a cheat-sheet frame on screen (composer not focused)

| Process | Footprint | CPU avg / peak | Wakeups/s | Energy avg / peak |
|---|---|---|---|---|
| app | 39 / 43 | 0.34 / 0.5 | 40 | 2.5 / 3.9 |
| GPU | 26 / 269 | 0.04 / 0.0 | 10 | 0.3 / 0.4 |
| WebContent | 110 / 232 | 0.40 / 0.6 | 11 | 4.6 / 10.8 |
| Networking | 5 / 7 | 0.01 | 3 | 0.1 |
| **total** | **180** | **0.79** | **63** | **7.5 mW** |

### 4. Streaming a long answer from the mock (about 28 tokens/s of markdown)

| Process | Footprint | CPU avg / peak | Wakeups/s | Energy avg / peak |
|---|---|---|---|---|
| app | 42 / 58 | 3.79 / 5.8 | 94 | 68.9 / 82.8 |
| GPU | 153 / 259 | 4.62 / 6.3 | 32 | 101 / 152 |
| WebContent | 189 / 241 | 19.7 / 27.0 | 76 | 449 / 715 |
| Networking | 6 / 8 | 0.46 / 0.5 | 9 | 7.5 / 8.7 |
| **total** | **390** | **28.6** | **211** | **626 mW** |

### 5. Background effect and glass on (particles, frosted; home screen)

| Process | Footprint | CPU avg / peak | Wakeups/s | Energy avg / peak |
|---|---|---|---|---|
| app | 35 / 41 | 1.10 / 1.6 | 90 | 16.6 / 19.5 |
| GPU | 152 / 272 | 19.1 / 21.2 | 62 | 325 / 350 |
| WebContent | 116 / 140 | 2.36 / 3.4 | 24 | 37.6 / 41.4 |
| Networking | 6 / 7 | 0.00 | 0 | 0.0 |
| **total** | **309** | **22.6** | **176** | **379 mW** |

The effect and the glass were also measured separately, after the fixes, which do not touch either:

| Variant | GPU CPU | GPU energy | Total CPU | Total energy |
|---|---|---|---|---|
| particles only, 60 fps (frontmost) | 18.9 % | 325 mW | 22.3 % | 379 mW |
| glass only, nothing moving behind it | 0.46 % | 4.7 mW | 1.4 % | 13.4 mW |
| particles + glass, window behind another app (20 fps) | 5.9 % | 108 mW | 8.2 % | 138 mW |

**The glass costs nothing while nothing moves behind it. The cost is the effect's own canvas**, roughly 5.4 mW per frame per second. The blur over it adds nothing measurable: 379 mW with glass and 379 mW without.

### Extra: the window not frontmost, and a bare WKWebView

| Scenario | app / host | GPU | WebContent | Networking | Total CPU | Wakeups/s | Energy |
|---|---|---|---|---|---|---|---|
| MultiZone home, another app in front (after fixes) | 35 MB · 0.01 % | 23 MB · 0.00 % | 72 MB · 0.00 % | 5 MB | **0.01 %** | 1.6 | **0.1 mW** |
| Bare `WKWebView`, static page | 18 MB · 0.00 % | 18 MB · 0.00 % | 12 MB · 0.00 % | 5 MB | 0.00 % | 0.7 | 0.0 mW |
| Bare `WKWebView`, focused `<textarea>` | 19 MB · 0.25 % | 236 MB · 0.39 % | 18 MB · 0.27 % | 5 MB | 0.91 % | 114 | 11.5 mW |

The bare WebView is a 30-line Swift app (`scratchpad/blank/main.swift`): one 1280×800 `NSWindow` with a `WKWebView` and no Tauri. Its focused-`<textarea>` row matches our home screen almost exactly. Compare 0.25 / 0.39 / 0.27 % CPU and 74 / 16 / 24 wakeups/s with our 0.40 / 0.44 / 0.47 % and 74 / 16 / 24.

## Where WebKit's fixed cost ends and ours begins

**CPU while idle.**
- **The caret is WebKit's, not ours.** A focused text field makes WebKit animate the caret: about 0.9 % of a core and about 11 mW, with 114 wakeups/s across the three processes. While the caret blinks, the GPU process also keeps about 215 MB of layer backing stores resident. Without it, the GPU process drops to 18–26 MB; with it, 236–243 MB. A bare `WKWebView` with a focused `<textarea>` costs the same. The caret only blinks while our window is key, so it goes as soon as the user is in another app.
- **With no caret, idle is close to zero.** With nothing animating, idle is now about 0.01–0.03 % CPU, 1–2 wakeups/s and 0.1–0.3 mW for the whole app. The bare WebView idles at the same level. Nothing of ours runs while idle now (see the fixes below).
- **What idle CPU was ours.** It came from timers in the frontend. Two workspace tabs hidden behind another tab polled every 4–5 s, and the Context tab's poll was a backend call that walks the whole chat. Off-screen Mermaid placeholders also kept their spinners turning. Each of these is fixed below.

**Memory** (footprint, after the fixes, window not frontmost):

| Process | MultiZone | Bare WKWebView | Ours |
|---|---|---|---|
| app (Rust + AppKit host) | 35 | 18 | **17 MB**: tokio, SQLite, the axum API, tauri/wry, our state |
| WebContent | 72 (home) · 111–126 (long or rich chat) | 12 | **60–115 MB**: the JS bundle and its JIT code, the React tree, about 30 MB of JS heap on the long chat and 72 MB with Mermaid and KaTeX loaded (Chromium's figures for the same pages), DOM, style and font caches |
| GPU | 23–26 (242 with the caret) | 18 (236 with the caret) | **about 5 MB**. The rest is WebKit's layer stores |
| Networking | 5 | 5 | **0** |
| **total** | **135–200 MB** | **53 MB** | **about 80–145 MB** |

So of the 135–200 MB, about 53 MB is the price of having a WebView at all. About 18 MB of that is AppKit and the WebKit client in our own process, and 35 MB is the three XPC services. The rest is ours, and most of that is WebContent holding our UI: JavaScript, DOM and diagram libraries. The 600-message chat holds 119 MB with a 207 MB peak, and the rich chat peaks at 232–250 MB while Mermaid lays out.

**CPU under load.**
- **Streaming** costs 28.6 % of a core and about 630 mW. 19.7 % of that is WebContent parsing markdown, laying out and painting at about 28 tokens/s. That is React and WebKit layout doing work we ask for, not a fixed cost.
- **The particles effect** costs 19 % of a core in the GPU process, about 325 mW. Each frame issues hundreds of small Canvas 2D calls: a stroke per close pair of particles, and a new radial gradient for every particle's glow. WebKit records them in WebContent and replays them in the GPU process. This is our drawing code, made expensive by WebKit's out-of-process canvas. It now costs about a tenth of that; see Particles below.

## What a native GPU UI (GPUI, iced, Slint) would plausibly save

The reasoning, from the numbers above:

1. **Idle with the window in the background: nothing.** The app already idles at about 0.01 % CPU and 0.1 mW. No toolkit goes below zero.
2. **Idle in front with a focused composer: about 1 % of a core and about 10 mW.** A native toolkit draws its own caret. GPUI and iced repaint on blink, which costs a frame every 500 ms rather than WebKit's continuous fade, plausibly 0.1–0.2 % and 1–2 mW. The roughly 215 MB the GPU process keeps resident while the caret animates would also go. A native window still needs its drawable surfaces, about 3 × 4 MB at 1280×800 on this 1× display and 3 × 16 MB on a Retina one, held by the app and WindowServer rather than a separate process.
3. **Memory: about 60–110 MB of 135–200 MB, in the best case.** The 35 MB of XPC services and part of the 18 MB AppKit/WebKit client go entirely. WebContent's 60–115 MB of ours would become native data structures and a glyph atlas, plausibly 20–40 MB for the same UI. A Rust/GPUI app of this size typically sits at 60–100 MB in total. The catch: **Mermaid, KaTeX, the HTML cheat sheet, the HTML viewer and the PDF and file previews have no native equivalent.** The sandboxed frames are web content by definition. A native UI either keeps a WebView for those, and pays most of the 53 MB again the first time one opens, or reimplements a diagram renderer and a TeX layout engine. Realistically the saving is **about 50–80 MB**, less in any session that shows a diagram.
4. **Streaming: the largest real saving, but it is not passive.** Incremental native text layout could plausibly bring 28 % of a core and 630 mW down to 5–10 % and 100–200 mW. The same could be pursued inside the WebView by doing less per token (see Left for later).
5. **Effects: about 300 mW, and no rewrite is needed for it.** Drawing the particles in a GPU shader, natively or with WebGL in the current WebView, would cost a few mW. The saving comes from changing how the effect draws, not from the toolkit.

**In short: a native rewrite saves about 50–80 MB of memory and about 10 mW while the window is in front and idle, and nothing when it is in the background.** On a 64 GB machine those are small passive savings. The bigger levers are active (streaming, and the background effect), and both can be pulled inside the WebView.

## What was fixed

Two commits, each passing the full gate set. Measured on the release build, same scenario, before and after:

| Fix | Scenario | Before | After |
|---|---|---|---|
| `perf(workspace)`: the Terminals and Context tabs no longer mount while hidden behind another tab of their panel. They had polled `listTerminals` every 4 s and `sessionContextUsage` every 5 s, and the latter walks the whole chat. | long chat idle (composer focused) | app 1.09 % / 12.2 mW, WebContent 1.43 % / 18.5 mW, **total 3.0 % CPU, 35.6 mW, 133 wakeups/s** | app 0.37 % / 3.6 mW, WebContent 0.49 % / 5.4 mW, **total 1.25 % CPU, 12.9 mW, 112 wakeups/s**, which is the caret floor |
| *(same)* | rich chat idle (no caret) | **total 0.79 % CPU, 7.5 mW, 63 wakeups/s** | **total 0.03 % CPU, 0.3 mW, 2 wakeups/s** |
| `perf(mermaid)`: a diagram waiting off screen no longer spins its "Rendering diagram…" loader. It spins only once the diagram is near and rendering. | long chat (two placeholders were spinning) | 2 running CSS animations (`document.getAnimations()`) | 0. The energy saved is inside the long-chat row above. A spinning SVG off screen costs little in WebKit, but it is a style recalc per frame. |

Before the fixes, an idle long chat in Chromium (the same page, `pw/w2-idleprobe.mjs`) ran 0.96 s of tasks per 30 s. After them it ran 0.03 s.

## Streaming (3 Dec, later): where the time goes, and what was fixed

Same machine, same release-build method and the same streaming scenario as row 4 (`mix=3 tokens=4000 delay=35`, about 28 tokens/s, 150 s, real window), with the app's default reveal (fade, 250 ms smoothing, adaptive unit). The frontend was profiled in Chromium as a stand-in for WebKit, because WebKit can't be profiled from a script here.

**The machine drifts, so only interleaved runs are compared.** The same "before" binary measured WebContent at 20.3 % CPU and 491 mW at 02:58, and at 29.5 % and 250 mW an hour later, while `mediaanalysisd` and Spotlight were busy. Each comparison below alternates the two builds back to back.

### Where the time went

Found with `pw/w2-streamprobe.mjs` (harness): a stub React devtools hook that counts which components rendered in each commit, a CPU profile of the production bundle built unminified, Chromium's script, layout and style totals, and rAF frame times. It streams 600 tokens of the same markdown mix at about 24 tokens/s.

1. **Store fan-out: the sidebar and the composer re-rendered on every token.** The stream reducer copied every `*ByChat` map on every event and returned all ten, so each token gave `messagesByChat`, `pendingApprovalByChat` and the rest new identities. `ChatPane` (and with it `InputBar` and its dozen icons) and `ChatList` select whole maps, so they re-rendered about 2,600 and 2,000 times in a 600-token answer. In a dev build `InputBar` alone was 0.8 s of render time.
2. **The streaming tail was re-parsed with unchanged text.** Finished markdown groups were already parsed once and kept (`splitMarkdownBlocks`). The trailing group was a plain `<Markdown>`, though, so every render of the turn re-parsed it, KaTeX and reveal spans included, including the per-token renders where the paced text on screen had not moved. That doubled the parses: about 1,250 instead of one per reveal tick.
3. **The reveal fade was most of the energy.** On the build with fixes 1 and 2, turning the reveal animation off took the four processes from 353 mW to 79 mW. Turning smoothing off too made little further difference: 75 mW. CPU time hardly changed (37–39 % of a core in all three), so the animation costs energy, not CPU time. The fade was an opacity animation on each arriving word's span. WebKit gives an element with a running opacity animation its own compositing layer, so a few words a second each got a layer for 250 ms. The app process, where WebKit's layer tree is committed on the UI side, fell from 42 mW to 9 mW without it.
4. **What is left is cheap per token.** It is one `MessageThread` render per token (grouping the messages, comparing the turns, the status line's token count) and one parse of the trailing group per reveal tick, at 30 per second. Layout (0.3 s) and style (0.4–0.5 s) per 27 s stream were unchanged by every fix, and neither is large. Chromium dropped no frames worth naming before or after: 1–5 missed vsyncs in about 1,630 frames, and no long tasks.

Batching deltas per animation frame wasn't done. At 28 tokens/s the tokens arrive about 35 ms apart, so a frame rarely holds two, and React already batches updates that land in one task. It would matter for a model streaming well over 60 tokens/s.

### What was fixed

| Commit | What it does |
|---|---|
| `perf(store)` | The stream reducer hands back the old map wherever its copy has the same entries (`keepUnchangedMaps` in `lib/chatMaps.ts`, with a test). `ChatPane`, `InputBar` and `ChatList` went from about 2,600 renders to none during a stream, and `MessageThread` to one per token. |
| `perf(markdown)` | The trailing group is the same memoised group as the finished ones, compared by text, citations and reveal settings. Markdown renders went from about 1,250 to about 610, one per reveal tick. |
| `perf(stream)` | The fade is a colour animation (`from { color: transparent }`), not opacity. Frozen at five points through the fade, the two look the same to within 2/255 per channel in Chromium (`pw/w2-fadecheck.mjs`). A link's underline and a strikethrough's line are drawn by the `a`/`del`, not the word, so words inside those keep the opacity fade. |

### Before and after: the real window (release build)

Runs 4 and 5, interleaved, averaged. The before binary is `feat/0.21` at a65c6ca; the after binary has all three fixes:

| Process | CPU % before → after | Wakeups/s | Energy before → after (mW) |
|---|---|---|---|
| app | 5.0 → 3.9 | 96 → 97 | 34 → 13 |
| GPU | 6.8 → 7.6 | 29 → 30 | 49 → 33 |
| WebContent | 29.7 → 28.4 | 65 → 65 | 252 → 139 |
| Networking | 0.6 → 1.0 | 9 → 10 | 3.5 → 3.0 |
| **total** | **42.1 → 40.8** | **200 → 201** | **338 → 188 (−44 %)** |

Per fix, each from its own interleaved pair:

- **Store and markdown fixes:** 42.0 % → 40.1 % CPU and 337 → 275 mW in total. WebContent went from 29.5 % and 249 mW to 26.9 % and 194 mW.
- **Colour fade** (tried first as theme custom CSS on the build above, so no rebuild was needed): 273 → 186 and 191 mW in total, with the app process at 32 → 13 mW. CPU time was about the same, 40.4 % against 40.9–41.2 %.

Footprint didn't change: WebContent was 140–157 MB at the end, with peaks of 216–247 MB either way. Wakeups didn't move either; they are the token events and the 30 per second reveal tick.

**CPU time barely moved while energy fell by 44 %.** The work left is the same kind of work, but it no longer drives three processes to commit layers at 60 fps, so it runs on slower, cheaper cores. Energy is the figure that matters for a laptop on battery.

### Before and after: Chromium (`pw/w2-streamprobe.mjs profile`, production build)

| | Script time | Per token | All tasks | Layout / style |
|---|---|---|---|---|
| before (quiet run) | 1.63 s | 2.55 ms | 3.96 s | 0.34 / 0.40 s |
| store + markdown fixes (quiet run) | 0.92 s | 1.44 ms | 3.03 s | 0.30 / 0.38 s |
| before (2 runs, the window rendering alongside) | 2.10–2.16 s | 3.3–3.4 ms | 4.7–4.8 s | 0.34 / 0.49 s |
| all three fixes (same conditions) | 1.32–1.47 s | 2.1–2.3 ms | 3.5–3.9 s | 0.29–0.33 / 0.43–0.49 s |

Each run covers 27 s and about 640 tokens. Frames over 20 ms: 1–5 of about 1,630 in every run, so on this machine Chromium wasn't janky before either. The fixes save CPU, not smoothness.

### Looks the same

The same scripted answer, with code, a table with inline maths, a Mermaid flowchart, display and inline maths, and a closing paragraph, was streamed a word at a time. It was captured mid-stream and settled, before and after (`pw/w2-streamshot.mjs`, scratchpad `w2-stream-*.png`). In Chromium the answer region is pixel-identical: 0 pixels differ by more than 8/255 when settled, and mid-stream only the pulsing caret and the spinner differ. In the real window (WebKit) only the sidebar's chat list differs. Two separate "before" runs differed from each other in a Mermaid arrowhead, so that difference is Mermaid's, not the fix's.

### Still open

- **The fade still costs about 110 mW** of the remaining 188. A colour animation is still a style and paint pass per frame for the words in flight. Showing words without the fade costs about 75–80 mW in total, but that changes the look, so it stays the user's choice (Settings → Appearance → Streaming text → Animation).
- **Rise, blur and grow** still animate opacity, and blur and grow also animate filter or transform. They aren't the default and weren't changed.

## Particles (3 Dec, later): sprites instead of gradients

Same machine and release-build method. The scenario is the particles effect alone (no glass) at its defaults: density 60, which is 48 particles, and ±20° of hue. The window is frontmost, so it runs at 60 fps. The panes are opaque, so the canvas is drawn in full while little of it shows. Each run starts the app fresh, waits 20 s, then samples for 150 s, and the two builds alternate, three runs each.

### What it cost, and why

Each frame made a new radial gradient and two fills for every particle, and set a style and stroked a path for every pair closer than 130 px. Counted in Chromium on seeded frames, that is 48 gradients, 96 fills and about 58 strokes a frame at the default density, and 150, 300 and about 520 at density 190 (150 particles). WebKit records each call in WebContent and replays it in the GPU process.

### What changed (`perf(effects)`)

- **Each particle's glow and core are drawn once** into a small sheet, at 4×4 quarter-pixel offsets. Each frame copies the right one onto the canvas at a whole-pixel position with `drawImage`. Drawing one sprite at fractional positions blurred the cores, which are only one to three pixels across, so the sheet holds the offsets instead.
- **The lines are stroked once per colour and alpha step**, not once per pair. Alpha is rounded to steps of 0.025, out of 0.4 at most, and the line's hue to about 2°.

Now a frame is 48 `drawImage` calls and about 46 strokes at the default density, 13 strokes with a single colour, and 150 `drawImage` calls and about 197 strokes at density 190. At the default hue spread most lines still have a colour of their own, so the sprites are most of the saving.

### Before and after: the real window (release build)

The before binary is `feat/0.21` at a5c768c and the after binary is the same plus `perf(effects)`. Each figure is the average of three interleaved runs. The GPU process's energy ranged 215–222 mW before and 14–20 mW after.

| Process | CPU % before → after | Wakeups/s | Energy before → after (mW) |
|---|---|---|---|
| app | 1.1 → 4.9 | 90 → 94 | 8.8 → 4.0 |
| GPU | 31.1 → 20.1 | 62 → 32 | 218 → 17 |
| WebContent | 2.3 → 9.6 | 23 → 24 | 25 → 7.0 |
| **total** | **34.4 → 34.6** | **175 → 150** | **253 → 28 (−89 %)** |

The before figure is lower than the 325 mW in the results above because the machine's load had changed since then. Only the interleaved pairs are compared.

**CPU time is not comparable here; instructions and energy are.** A bare `WKWebView` running the same code on the same 1280×800 canvas (scratchpad `blank/blankview` with pages made by `pw/w2-particles.mjs`, `PAGES=`) shows the same pattern, and `ri_instructions`, `ri_cycles` and P-core time from `proc_pid_rusage` explain it. Two interleaved pairs, 60 s each:

| Process | Instructions/s before → after | Time on P-cores | Energy (mW) |
|---|---|---|---|
| host | 0.031 → 0.032 G | 96–99 % → 1 % | 7.1 → 3.3 |
| GPU | 0.88 → 0.21 G (−76 %) | 98–100 % → 1 % | 191 → 14 |
| WebContent | 0.106 → 0.073 G (−31 %) | 95–99 % → 1 % | 20 → 5.3 |

Before, all three processes ran on the performance cores. After, with about a third of the instructions, they ran on the efficiency cores, at a lower clock. The same work takes more CPU time there, which is why CPU time rose in the app and WebContent while their instructions stayed level or fell. The frame rate didn't change: 59.2–59.8 fps before and after in the bare WebView, from the page's own counter. Wakeups in the GPU process fell from about 60 to about 32 a second, which matches fewer flushes per frame, not fewer frames.

An `ImageBitmap` as the sprite source (via `OffscreenCanvas.transferToImageBitmap`) was also tried in the bare WebView. It made no difference: 14.6–15.2 mW in the GPU process either way, so the sprite stays a plain canvas.

### Looks the same

- **WebKit:** the same 48 seeded particles were drawn for 300 frames by the before and after code in the bare `WKWebView`, at the app's 0.5 opacity over its background, and the window was captured with MZ Helper (`FROZEN=300`, scratchpad `w2-pp/frozen-*.png`). 205 pixels differ by more than 8/255, none by more than 25/255, and the mean difference over lit pixels is 0.3/255. The differences are at the edges of the cores, from the quarter-pixel positions.
- **Chromium** (`pw/w2-particles.mjs`, both versions on the same seeded particles and pointer, compared at frames 1, 200 and 600, on a transparent canvas without the 0.5 opacity): at the default settings, about 100 of 13,500 lit pixels differ by more than 32/255, all at core edges or where lines cross. Crossing lines in the same stroke no longer add up. The mean difference over lit pixels is 2.6–2.9/255. Single colour, ±180° of hue and density 190 come out the same way: 2.4–5.1/255 mean.
- Zoomed side by side, before and after can't be told apart.

### Not checked

- **The other canvas effects** were ranked and the worst three fixed afterwards. See Other canvas effects below.
- **Glass over the effect** wasn't re-measured. Earlier it added nothing measurable over the effect alone.
- **The real window at 20 fps** (behind another app), and a Retina display.

## Other canvas effects (2026-12-03): ranked, and the three worst fixed

Every canvas effect was measured alone in the bare `WKWebView` (scratchpad `blank/blankview`), at the app's 60 fps pacing on a 1280×800 canvas at 0.5 opacity, with the defaults: density 60, ±20° of hue, `#7c6af7`. The pages come from `pw/w2-effects.mjs` (`PAGES=`), which lifts the whole canvas loop out of `BackgroundEffect.tsx` and generalises `pw/w2-particles.mjs` to every effect. Each figure is energy from `rusage.py`, summed over the host, GPU and WebContent processes.

### The ranking (one 40 s run each, before any change)

| Effect | Total (mW) | GPU (mW) | What it does each frame |
|---|---|---|---|
| mountains | 560 | 522 | fills a window-sized radial gradient for the sun's halo |
| fireflies | 257 | 231 | a radial gradient and two fills per firefly (42) |
| matrix | 148 | 68 (WebContent 74) | about 394 `fillText` calls |
| puzzle | 82 | 66 | 35 jigsaw pieces, each a Bézier path filled and stroked under a transform |
| orbs | 47 | 36 | 14 large radial gradients |
| fish | 45 | 28 | about 190 small fills and strokes |
| particles | 35 | 22 | already fixed (see Particles above) |
| stars | 34 | 24 | 196 arc fills, 16 of them small gradients |
| waves | 32 | 21 | 7 strokes |
| aurora | 25 | 14 | 4 gradient fills and about 187 short strokes |
| topography | 23 | 9 | 11 strokes |
| shooting stars | 23 | 13 | about 180 arc fills |
| boids | 22 | 11 | 72 small fills under a transform |

A bare page with no effect measures 0. The number of calls doesn't predict the cost: aurora makes about 190 calls a frame and costs 25 mW, while mountains makes about 100 and costs 560. What costs is shading gradients over many pixels, and laying out text. To find the cost in mountains, each part was removed in turn (30 s each). Without the halo the effect costs 23 mW. Without the stars, the mist or the ridge fills it still costs 530–550 mW.

### What changed (`perf(effects)`, fcd2e3d)

- **Mountains:** the halo is drawn once into a canvas for each colour and window height, and copied each frame at whole pixels. Its colour steps about every 3 s as the sun moves, so it is redrawn about that often.
- **Fireflies:** each firefly's glow and core come from `glowSprite` sheets, as the particles' do, drawn with `globalAlpha` because they pulse. The glow and core are separate sprites because they pulse by different amounts. Under `"lighter"` the result adds up the same. `glowSprite` now takes the glow's radius and stops and the core's alpha, and the copy is shared in `drawSprite`.
- **Matrix:** every glyph is drawn once per colour into a strip, and each frame copies from the strip at whole pixels under `globalAlpha`. Column colours are rounded to about 2° of hue, as for the particles' lines. At the defaults that is 22 strips of 330 KB.

### Before and after: the bare WKWebView

Two interleaved pairs of 40 s runs per effect. The pairs agreed to within 2 mW.

| Effect | Host (mW) | GPU (mW) | WebContent (mW) | Total (mW) | GPU instructions/s |
|---|---|---|---|---|---|
| mountains | 8.3 → 3.3 | 520 → 14.7 | 29.4 → 7.8 | **558 → 26 (−95 %)** | 3.08 → 0.27 G |
| fireflies | 7.1 → 3.5 | 232 → 14.9 | 18.5 → 5.6 | **258 → 24 (−91 %)** | 1.29 → 0.22 G |
| matrix | 5.1 → 3.5 | 71 → 44 | 79 → 8.2 | **155 → 56 (−64 %)** | 0.83 → 0.77 G |

As with the particles, the processes moved from the performance cores (100 % of their time) to the efficiency cores (2–7 %), so CPU time is not comparable. For matrix most of the saving is in WebContent, where instructions fell from 0.91 to 0.14 G/s. The 394 copies a frame still cost the GPU process about as many instructions as the text did.

**Stars were tried as sprites and made worse.** Drawing the 196 stars as `glowSprite` copies under `globalAlpha` took them from 34 to 52 mW (GPU 24 → 40), over two interleaved pairs. They are discs a pixel or two across, and an arc fill of one costs less than a copy. The change was dropped before the commit, and shooting stars and the mountains' stars were left alone for the same reason.

### Looks the same

- **WebKit:** 300 seeded frames of each effect before and after, in the bare `WKWebView` at 0.5 opacity over the app's background, captured with MZ Helper (`FROZEN=300`, scratchpad `w2-fx/fz/`). Mountains: no pixel differs by more than 2/255. Fireflies: 127 pixels differ by more than 8/255, none by more than 27/255, and the mean over lit pixels is 1.0/255. Matrix: 160 pixels differ by more than 8/255 and 11 by more than 32/255 (at most 55/255). The differences are anti-aliasing at glyph edges, and the glyphs are the same.
- **Chromium** (`pw/w2-effects.mjs`, frames 1, 200 and 600, transparent canvas): mountains differs by at most 3/255 and matrix by at most 7/255. For fireflies, 39–66 of about 11,000 lit pixels differ by more than 32/255, all at the edges of the cores, from the quarter-pixel positions. The mean over lit pixels is 1.6–1.7/255.
- Zoomed side by side, the fireflies and the glyphs can't be told apart.

### Not checked

- **The real window** (release build). Only the bare WebView was measured. For particles the two agreed in pattern.
- **Densities and hue spreads other than the defaults.** At ±180° of hue, matrix can have one strip per column, which is about 50 strips (16 MB) at density 60.
- **Memory** of the new images wasn't measured. By size: the halo is 2.5 MB at this window height, the fireflies' sheets total about 4 MB, and the matrix strips about 7 MB.
- **20 fps** (behind another app), Retina, and glass over the effects.
- **Puzzle** (82 mW) was not changed. Its cost is filling and stroking pieces that cover the window under transforms, not gradients or text. Caching each piece as an image would need two large images per piece.

## State by state (23 Dec 2026): what runs while the app is open, and the three worst fixed

Mac mini (M4 Pro, macOS 15.3), release builds, before = 7b2bb330. A profile of its own with 300 chats (one of 600 messages), 10 boards (one with 24 chat cards), 3 goals, 6 automations, and the mock model at about 30 words a second a chat. `node scripts/perf/resources.mjs <binary> [--chromium]` measures all of it and says how at its top. The machine was busy with other work throughout, so **instructions** (millions a second) are what to compare: processor time and energy moved by half between two runs of the same build, instructions by a tenth.

### The app's own window, open behind another

Processor (% of one core) of the app / the page / the process that draws; wake-ups a second and memory likewise. 40 to 60 s a state.

| State | Processor | Page, Minstr/s | Wake-ups/s | Memory, MB | Still running, a minute |
|---|---|---|---|---|---|
| Home | 0.1 / 0.1 / 0 | 1 | 3 / 3 / 0 | 38 / 97 / 24 | 5 timers |
| Long chat open | 0.1 / 0.1 / 0 | 2 | 4 / 4 / 1 | 39 / 114 / 24 | 6 timers, 1 call |
| A chat streaming | 2.6 / 12.9 / 3.6 | 800 | 121 / 34 / 23 | 45 / 189 / 166 | 864 timers, 21 calls |
| The long chat streaming | 3.1 / 15.4 / 4.1 | 775 | 121 / 34 / 26 | 51 / 227 / 155 | 864 timers, 21 calls |
| Four panes, two streaming | 3.7 / 18.6 / 5.4 | 1304 | 132 / 36 / 31 | 53 / 360 / 168 | 1120 timers, 39 calls |
| Side by side streaming | 2.9 / 18.5 / 6.1 | 1450 | 123 / 37 / 35 | 53 / 385 / 157 | 1104 timers, 22 calls |
| Grid of 24 cards | 0.1 / 0.2 / 0 | 2 | 3 / 3 / 0 | 40 / 168 / 26 | 4 timers, 1 call |
| The same, six writing | 5.1 / 4.7 / 0.1 | 55 | 130 / 20 / 10 | 45 / 177 / 25 | 601 timers, 4 calls |
| Board, after 60 strokes | 0.1 / 0.1 / 0 | 1 | 3 / 3 / 0 | 53 / 184 / 25 | 6 timers, 1 call |
| An automation in the background | 1.1 / 0.9 / 0 | 15 | 62 / 13 / 1 | 46 / 123 / 25 | 129 timers, 4 calls |
| Hidden | 0.1 / 0.1 / 0 | 2 | 3 / 2 / 0 | 38 / 122 / 25 | 3 timers |
| Hidden, a chat streaming | 1.7 / 5.3 / 0.8 | 108 | 110 / 19 / 15 | 38 / 174 / 167 | 124 timers, 1 call |
| Settings | 0.1 / 0.1 / 0 | 1 | 3 / 3 / 0 | 39 / 146 / 26 | 6 timers, 1 call |

No state draws a frame when nothing moves, and the app asks its database about once a second then. **Idle is clean; what costs is an answer being written.** In Chromium a blinking caret (long chat, settings) costs another 1.5% in the process that draws: the engine's, not ours.

### What was fixed

1. **Every message saved in a chat indexed the whole chat again for search.** All its passages were deleted, written back, and embedded again. Now a passage whose words are still there keeps its row and its vector (`brain.rs`). One more message in a chat of 600, two runs each, unoptimised build:

   | | Before | After |
   |---|---|---|
   | Rows written | 10,163 | 18 |
   | Passages sent to the embedding model | 603 | 1 |
   | Time, no embedding model | 120 ms | 16 ms |
   | Time, with one that answers at once | 379 ms | 17 ms |

   A real embedding model takes far longer than the stand-in, on your own graphics card or on your bill.
2. **Words, spinner and dots each drew frames of their own.** New words fade in steps, and the spinner and the dots turn in steps, but each had started at its own moment, so on a fast screen their steps fell in different frames. One clock now runs them (`streamTick.ts`). Frames a 240 Hz screen would draw a second (`--unlimited`):

   | | Before | After |
   |---|---|---|
   | A chat streaming | 110 to 136 | 101 |
   | Four panes, two streaming | 187 to 192 | 89 |
   | Side by side | 172 to 174 | 83 |

   At 60 Hz nothing changes: 60 before and after. Behind another window the spinner and the dots now move 24 times a second (the spinner was 12, the dots 12), and all of it in the frames the text is drawn in.
3. **Every letter of a new word was an element with an animation of its own**, though at a model's usual speed words land whole and their letters fade as one. Such a word is now one element (`rehypeReveal`). A word first seen half written keeps its letters, and so does the "Grow" look, where each letter grows from its own place.

   Fixes 2 and 3 together, the page's instructions (millions a second), in turns, a number a run:

   | | Window, before | after | | Chromium, before | after | |
   |---|---|---|---|---|---|---|
   | A chat streaming | 834, 766 | 596, 621 | −24% | 1023 | 743 | −27% |
   | The long chat streaming | 808, 741 | 570, 569 | −27% | | | |
   | Four panes, two streaming | 1381, 1227 | 959, 947 | −27% | 1933, 1826, 2121 | 1122, 1229, 1184 | −40% |
   | Side by side streaming | 1551, 1349 | 1022, 1005 | −30% | | | |

   The process that draws does 10 to 20% less in the window. Processor time in these runs did not show it: the Mac's clock moved more than that between runs.

**Looks the same.** The same words, stopped 60 ms and 120 ms into the fade, were drawn both ways: the same shades, with letters at most a pixel apart. One element is closer to where the finished text puts them.

The other states, after (25 s a state), are as they were:

| State | Processor | Page, Minstr/s | Wake-ups/s | Memory, MB |
|---|---|---|---|---|
| Home | 0.1 / 0.1 / 0 | 1 | 7 / 4 / 0 | 37 / 97 / 24 |
| Long chat open | 0.1 / 0 / 0 | 1 | 3 / 3 / 0 | 40 / 115 / 25 |
| Grid of 24 cards | 0.1 / 0 / 0 | 0 | 3 / 3 / 0 | 41 / 170 / 26 |
| The same, six writing | 3.6 / 3.1 / 0.1 | 56 | 123 / 21 / 10 | 47 / 178 / 26 |
| Board, after 60 strokes | 0.1 / 0.1 / 0 | 1 | 3 / 3 / 0 | 55 / 184 / 26 |
| An automation in the background | 1.5 / 1.4 / 0 | 13 | 58 / 12 / 0 | 56 / 139 / 26 |
| Hidden | 0 / 0.1 / 0 | 0 | 3 / 3 / 0 | 41 / 139 / 26 |
| Hidden, a chat streaming | 1.6 / 4.6 / 0.7 | 83 | 110 / 18 / 13 | 40 / 183 / 166 |
| Settings | 0.1 / 0 / 0 | 1 | 3 / 3 / 0 | 40 / 154 / 26 |

### Tried and undone

- **Sending text half as often as the page needs it while nobody can see the window** (every 500 ms, not 33). 28 fewer wake-ups a second out of about 145, but the page's instructions stayed the same (88 → 85). Not worth another rule about who is looking.
- **Drawing the hidden page every 2 s, not every 500 ms.** A quarter fewer instructions in a state that uses about 5 mW, and older text for a moment on the way back.

### Windows

- All three fixes are in code Windows runs too. **None of it was run on Windows.** Chromium stands in for WebView2, on this Mac.
- Fix 2 matters most there: at 120 Hz on the laptop and 240 Hz on the 4K screen. At 120 Hz the gain was only reasoned (there are at most 120 frames to save from, not 240).
- What these save in battery life is unknown. Nothing here reads a battery, and the drawing itself (graphics card) can't be measured without an administrator's rights.

## A long day (23 Dec 2026): does it get heavier the longer it is used?

Until now each run lasted a few minutes. This one plays a working day in a loop, nothing reloaded: 12 chats never opened before (long ones, maths, tables, code, diagrams, pictures), answers streamed and stopped, a new chat typed, two boards opened, panned, zoomed and drawn on, side by side, Settings, search, split panes and a pop-out, themes, a goal, an automation of two steps, a terminal, and chats deleted. 400 chats and 60 boards were there at the start. After every round the page is made to collect its rubbish and is counted. Chromium 131 on the Mac mini, debug build, mock model. The scripts are `t235-*.mjs` in the test harness's `pw` folder. The machine was busy, so nothing here is a speed.

**It did get heavier, and most of that is gone.** The first five rounds are warm-up; the rate is from there on (means of rounds 4 to 6 against 16 to 18, no errors in any run):

| | Before: round 5 → 17 | A round | After: round 5 → 17 | A round | After: round 32 | A round, 17 → 32 |
|---|---|---|---|---|---|---|
| Page's own memory (JS heap) | 34.6 → 48.6 MB | +1.2 MB | 33.0 → 35.8 MB | **+0.2 MB** | 37.6 MB | +0.1 MB |
| Page's process, all of it | 222 → 274 MB | +4.3 MB | 219, 225 → 260, 256 MB | +2.5, +3.4 MB | 269 MB | +0.6 MB |
| Elements in the page | 6,300 → 6,200 | 0 | the same | 0 | 6,300 | 0 |
| Of those, no longer on screen | 4,400 → 4,400 | 0 | the same | 0 | 4,400 | 0 |
| Listeners | 4,040 → 4,020 | 0 | the same | 0 | 4,040 | 0 |
| Canvases | 56 (9 MB) | 0 | the same | 0 | 56 | 0 |
| Observers | 22 → 24 | +0.2 | the same | +0.2 | 26 | +0.1 |
| Timers waiting / repeating | 1 / 2 | 0 | 2 / 2 | 0 | 2 / 2 | 0 |
| Picture addresses held, frames (iframes) | 0 / 0 | 0 | the same | 0 | 0 / 0 | 0 |
| Frames, requests a second when idle | 0 / 0 | 0 | the same | 0 | 0 / 0 | 0 |
| App (Rust): memory | 74 to 108 MB | none seen | 82 to 142 MB | none seen | 92 MB | none |
| App: threads / open files / connections | 35 / 86 / 6 | 0 | 37 / 88 / 6 | 0 | 36 / 85 / 6 | 0 |
| Database | 65 → 78 MB | +1.1 MB | the same | +1.1 MB | 95 MB | +1.0 MB |

The database grows by what is written into it. The app's own memory goes up and down by 60 MB with no direction.

### Who held it, and what was done

| What grew | How fast | Now |
|---|---|---|
| Answers kept drawn, for going back to a chat | 370 a round, 0.6 MB; the limit (1.5 million characters) was about 30 rounds away, near 25 MB | Limit 600,000 characters: the latest 16 answers of the 12 chats that keep their messages. Older chats are read again anyway. |
| A copy of the whole skill list for every chat ever opened | 34 a round, 0.4 MB | Chats with the same skills share one list. |
| Messages of chats answered while nobody had them open (automations, a goal's workers) | every one, until the next chat was opened | Let go 30 s after an answer ends. |
| The speed readout of every answer, copied for every word that arrives | one an answer | The last 500. |
| Pictures on boards, and open PDFs (a worker each) with their sharp pages (up to 190 MB a page) | every one, for the life of the page | An open board keeps its own. When it closes: PDFs go, and pictures past about 40 photos, oldest first. |
| Notebook photos | every one | The last 40. |
| The text of every file the agent has read (Rust, for merging edits) | every one | 32 MB, oldest first. Its fingerprint stays, so a file changed under the agent is still noticed. |

The day has no PDFs or photos in it and its zone had no file tools, so the last three are counted by tests, not by the run.

**Nothing got slower to go back to.** The 12 chats opened last, four of them with 300 messages: opening them the second time reads nothing from the app and parses nothing, before and after (163 and 160 pieces parsed the first time). Unsent text, the place you had scrolled to and an answer still being written came back the same in both builds, after closing the chat and opening 14 others.

### Left open and out of sight, two windows, a phone

An automation answering every 20 s, a chat and a board of live cards open. Requests from the page to the app, a minute:

| | Before | After |
|---|---|---|
| In view | 55 | 39 |
| Hidden for over 5 minutes | 54 | 38 |
| Two windows, after one had been hidden (both together) | 169 | 94 |

1. **Every return to the page left one more connection open, for good** (a phone or a browser tab; the desktop window has no such connection). The loop that reads the app's events was told to stop and start again, saw the new "running" mark and carried on beside the new one. Each event was then handled once more, too. Three returns gave four connections; a browser allows six. Now there is always one (`transport.ts`).
2. **The context meter was read again whenever any chat anywhere started or stopped.** That walks the whole chat on screen. Now only for the chat's own session.
3. **Each answer in a chat nobody has read asked four questions about its files.** Now they are asked when the chat is opened.
4. **Goals and automations changed while no board was open were read again each time.** Now they are read when a board next shows them.
5. **Clocks that ticked unseen** (time left to approve, competing candidates, the notebook's recording time, a working step's light, the automation history's re-read) stop while the window is hidden. A test lists the few that may run on.

### What still grows, and why

- **The page's process, by about 0.6 MB a round after round 17**, of which 0.1 MB is ours to see. The rest is inside Chromium: no element, listener or canvas goes with it. It slows down round by round, and was not traced further.
- **An observer every six rounds or so:** the sidebar has one for each block of chats, and the day makes new chats.
- **Four small entries a round in the page's storage:** the view of each board opened and text not sent yet, under 100 bytes each, kept on purpose. A deleted chat's go with it.
- **Small marks by chat, file or board** (a number or a date each) in the page and in the app, until it is closed.

### Measuring this: a trap

Playwright turns on the browser's network inspector, and the page then keeps a copy of every answer it fetched. That was **27 MB a round**, and looked like a leak of ours. `quiet()` in `t235-lib.mjs` turns it off. Heap snapshots also leave about 50 MB behind, so the figures above come from runs without them.

### Not measured

- **WebView2 and the Mac window.** Chromium stands in for the first; WebKit keeps more (see docs/PERFORMANCE_IDLE.md).
- **A real phone.** The connection fault was found with a browser window and is tested in the same code.
- **Real hours.** 33 rounds took 37 minutes; the hidden runs lasted 8.

## Left for later (measured, not changed)

- **Canvas effects:** particles, mountains, fireflies and matrix were fixed (see Particles, and Other canvas effects above). At 60 fps they went from about 253 to 28, 558 to 26, 258 to 24 and 155 to 56 mW, with the same look. **Puzzle** (82 mW) is now the most expensive and wasn't changed. Every other effect costs 47 mW or less. Stars measured worse as sprites, so they stay as arc fills.
- **Streaming:** profiled and partly fixed, see Streaming above. The reveal fade still costs about 110 mW of the remaining 188 mW.
- **The focused composer's caret** is WebKit's (see above). We could blur the composer when the window has been idle for a while, but that would change behaviour people rely on, so it was left alone.

## Not measured

- **GPU time and energy.** `ri_energy_nj` covers CPU energy. GPU time and WindowServer compositing aren't attributed per process without `powermetrics` (sudo), so the effect's true cost is higher than 325 mW.
- **Activity Monitor's "Energy Impact" score.** It isn't available from the command line, and `powermetrics` needs sudo.
- **A Retina display.** This display is 1×, so on a 2× screen the canvas effects and layer memory would be about 4× the pixels.
- **Windows (WebView2) and Android.**
- **Tauri's own overhead apart from the app.** tao/wry sit inside the 17 MB that is "ours" in the app process. The bare Swift WebView has no Rust.
