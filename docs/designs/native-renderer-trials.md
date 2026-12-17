# Native Rust renderers, round 2 (17 December 2026)

Should MultiZone's interface be rewritten in a native Rust toolkit? Today it is Tauri 2: a Rust backend (about 126,000 lines, kept either way) and a React interface (about 90,800 lines of TypeScript) in the system web view. Round 1 is in [PERFORMANCE.md](../PERFORMANCE.md#would-another-framework-be-faster). The prototypes, data, scripts and raw results are outside the repo, in `mz-prototypes/` (`egui/`, `slint/`, `gpui/`, `shared/`, `results2/`).

## In short

- **Speed doesn't pick the winner.** GPUI, Slint and egui all keep the 2,000-message chat, streaming and 10,000 chats inside 4.17 ms a frame (240 Hz) at 4K, mostly 0.4 to 3.5 ms. React with a thin page (round 1, "React, stripped") is in the same range.
- **None has everything the app uses:** Windows pen pressure, input methods, screen readers, Android and a web view inside. GPUI lacks pen pressure and Android; Slint lacks pen pressure and a web view; egui has the features but weaker text and selection.
- **Recommendation: no rewrite now.** Make every long list virtual in React first (2 to 4 weeks, every platform gains). Then read the Speed report on the Surface with the 4K screen. Only if frames are still missed with a thin page: GPUI for the desktop (6 to 9 months), the phone and web apps staying React.

## What each toolkit can do

Read from source, crates.io and GitHub, 16 and 17 December. "Pen" means pressure from a Windows pen.

| | Pen | Input methods | Screen readers | Text | Web view inside | Android | Licence |
|---|---|---|---|---|---|---|---|
| GPUI 0.3 (Zed) + gpui-kit | no: a pen is a mouse | yes | yes | best (DirectWrite) | yes | no | Apache |
| Slint | no (a small patch could add it) | yes | yes | very good | no | yes | GPL-3, royalty-free with credit, or paid |
| egui 0.38 | yes, as touch with force | rough | yes | fair, no ClearType | child window | yes | MIT/Apache |
| Iced 0.14 | no | yes | no | good | no | no | MIT |
| Makepad 2.0 (unreleased) | unclear on Windows | partial | in 2.0 | own | in 2.0 | yes | MIT |
| Xilem/Masonry | no | yes | yes | very good | no | examples | Apache, alpha |
| Floem | no | yes | being added | good | no | no | MIT, last release Nov 2024 |
| Freya (Skia) | touch force only | yes | yes | excellent | no | community | MIT, one main author |
| Dioxus Native (Blitz) | yes: pressure, tilt, twist | yes | yes | very good | is HTML/CSS, no JavaScript | yes | MIT/Apache, alpha |

## Measured

Headless on the Mac mini (M4 Pro) into a 3840x2160 picture, same data and steps as round 1, median / p95 of 3 runs, other builds running (load 4.5 to 18). Web figures are from round 1 and PERFORMANCE.md, taken another way: compare sizes, not decimals.

**Chat, one pane, ms of processor a frame**

| | App (round 1) | React, thin page | GPUI | Slint | egui |
|---|---|---|---|---|---|
| Back to a small chat | 23 / 38 | 1.7 / 8.1 | 0.6 / 0.7 | 0.8 / 0.9 | 0.4 / 0.4 |
| Back to the 2,000-message chat | 29 / 48 | 4.4 / 12 | 1.2 / 1.3 | 2.7 / 3.1 | 1.2 / 1.4 |
| A frame while streaming | 0.5 / 1.7 | 0.5 / 1.7 | 2.1 / 2.9 | 1.3 / 2.0 | 0.5 / 0.6 |
| Scrolling up | 1.3 / 9.1 | 0.1 / 0.9 | 0.9 / 1.7 | 0.7 / 0.8 | 0.5 / 0.6 |
| A key in the composer | 2.5 | 2.1 | 3.5 / 3.7 | 0.8 / 1.0 | 0.4 / 0.5 |
| Peak memory, MB | 145 (whole app) | – | 86 | 60 | 63 |

With 4 panes, GPUI's only steps over 4.17 ms were a key (p95 6.2) and focusing the composer (5.6).

**Board, 4K, p95 ms a frame, 1,500 / 10,000 strokes**

| | Web now | GPUI | Slint + GPU picture | egui + GPU | GPU surface alone |
|---|---|---|---|---|---|
| A long stroke | 0.4 / 0.4 | 29 / 67 | 0.34 / 0.36 | 0.21 / 0.22 | 0.06 / 0.07 |
| Zoom far to near | 2.3 / 2.4 | 25 / 121 | 0.32 / 0.35 | 0.15 / 0.16 | 0.04 / 0.05 |
| Pinch | 0.6 / 0.7 | 22 / 127 | 0.37 / 0.44 | 0.24 / 0.16 | 0.03 / 0.06 |

GPUI redraws every visible stroke on each pan or zoom (its paths take no transform), so a GPUI board would need the web's tiles again. A hand-made GPU surface keeps strokes on the graphics card: one draw call whatever the board's size.

Which graphics card Windows would use: GPUI, Slint and WebView2 take the default (normally the Iris Xe); egui's launcher asks for the RTX 3050 Ti. Any can be told otherwise.

## The routes, with cost

| Route | Work | What it gains | What it loses |
|---|---|---|---|
| **Virtual lists in React** | 2 to 4 weeks | Long chat switch 29 → 4.4 ms, scroll p95 9.1 → 0.9 (round 1's thin page); every platform | Risks: find in page, jump to a message, selecting across messages, keeping place as rows grow |
| **A GPU board surface inside today's app** | 6 to 10 weeks, desktop only | Board's slow cases (13 to 300 ms) under 1 ms | Two ink renderers for good (phone, browser app, guest page and agent pictures stay web); transparent window work on WebView2 and macOS |
| **GPUI rewrite of the desktop** | 6 to 9 months | Native speed and memory everywhere on the desktop | Pen pressure on Windows; Android stays React; maths, diagrams and PDFs need new parts; two interfaces to keep in step |

## Ranking

1. Virtual lists in React.
2. GPUI, if a desktop rewrite is ever chosen.
3. Slint.
4. egui.
5. The GPU board surface, as a half-way house for boards only.
6. To watch: Blitz (full pen data, HTML/CSS) and Freya (Skia text); then Makepad, Iced, Xilem, Floem.

## Not checked

Nothing on Windows, the Iris Xe or a real 240 Hz screen; headless only. The prototypes draw no maths, diagrams or tool cards. No Freya, Blitz or Makepad prototype. GPU figures are upper bounds. Launch times were taken differently per toolkit. The months of work are judgement, not measured.
