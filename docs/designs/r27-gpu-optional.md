# R27: start the app with or without the graphics card

*18 Dec 2026, w3. Design only, for your yes (Q16 in docs/REVIEW.md). Nothing is built.*

## The problem

Your laptop has two graphics chips: the built-in Iris Xe and the RTX 3050 Ti card. MultiZone can't choose between them, so Windows decides, and the card can wake up and drain the battery when the built-in chip would do.

Today nothing in the app picks a chip. The window comes straight from `src-tauri/tauri.conf.json` (lines 12-24) with no WebView2 flags. The Speed report only *reads* Windows' own choice (`src-tauri/src/speed.rs:222`) and which chip is drawing (`src/lib/speed.ts:124`).

## What you would see

**Settings → Data**, under the Speed report, a new section:

> **Graphics**
> Which chip draws the app. Takes effect next time it starts.
> ( ) Let Windows choose
> ( ) Built-in: longer battery
> ( ) Graphics card: smoothest
> ( ) Built-in on battery, card when plugged in
> [Restart now]

- "Let Windows choose" is the default, so nothing changes until you pick.
- Only shown on a PC with two graphics chips. On a Mac or a phone it is hidden: they have one.
- The Speed report gains a line: "Drawing with: Intel Iris Xe", so you can see the choice worked.
- To **start** without the card when the app is closed: right-click MultiZone on the taskbar or in the Start menu and choose **Start on built-in graphics** (or **Start on graphics card**). That start only; the setting stays as it is.
- The command palette gets "Graphics: built-in" and "Graphics: graphics card", each asking "Restart now?".

## Options

**A. The app asks WebView2 for a chip at start (recommended).**
Before the window opens, the app reads your choice and starts its web engine with Chromium's own switch: `--force_low_power_gpu` or `--force_high_performance_gpu`. "On battery" checks the power state at that moment. The main window moves from `tauri.conf.json` into code in `src-tauri/src/lib.rs` `setup` (line 268), so it can be given `additional_browser_args`. The choice is mirrored to a small file next to the database, because the settings database opens after the window. Only MultiZone is affected.

**B. Write Windows' own per-app graphics setting.**
The same setting as Windows Settings → Display → Graphics (the `UserGpuPreferences` key that `speed.rs:222` already reads). It works reliably, but the chip that draws is WebView2's shared `msedgewebview2.exe`, so it would also change Teams, new Outlook and every other WebView2 app. Not recommended.

**C. A "no graphics chip at all" switch (`--disable-gpu`).**
Everything is drawn by the processor. It uses *more* battery and boards get slow, so it is no good for battery life. Worth keeping only as a rescue start for a broken graphics driver, reachable from the taskbar list as **Start without graphics (safe mode)**.

**Why A:** it touches only MultiZone, uses the switches Chrome itself uses, and keeps today's behaviour as the default. C's safe mode comes almost free with A, so it is included as one extra taskbar entry.

## Cost

| Part | Worker hours | % of the week (rough) |
|---|---|---|
| Setting, mirror file, flags at start, window built in code | 2-3 | 2-3% |
| Settings section, Speed report line, palette, Restart now | 1-2 | 1-2% |
| Taskbar and Start-menu entries (a jump list, plus command-line flags `--graphics=built-in` etc.) | 1-2 | 1-2% |
| Checks: Mac build, phone build (`npm run check:android`), tests | 1 | 1% |
| **Total** | **5-8** | **about 5-8%** |

Your laptop is the only real test: the Mac mini has one chip.

## What could go wrong

- **The switch may be ignored.** Chromium honours these switches on Windows for most drivers, but NVIDIA's own control panel can override them. The "Drawing with" line shows it at once; if it fails we fall back to B for MultiZone's own exe only and say so.
- **Tauri's own flags.** Giving the window our own arguments replaces Tauri's defaults (`--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`), so we must pass those too, or the PDF viewer and pop-ups change.
- **The board going black again.** The 16 Dec fix (commit a83874e3, `src/components/Board/liveInk.ts`) was about how the board draws over panels. Changing chip changes the driver path, so the board, pen ink and export get tested on both chips.
- **The web engine's chip is fixed per start.** Plugging in while open does nothing until the next start. The section says so.
- **A wrong choice can't trap you.** If the window fails to appear in 10 seconds, the next start goes back to "Let Windows choose" and tells you why.

## Over the HTTP API

- `PUT /api/settings/graphics` with `"auto"`, `"builtIn"`, `"card"` or `"battery"`; `GET` reads it. It goes through the settings routes in `src-tauri/src/api/mod.rs:679` and is checked by `src-tauri/src/commands/setting_kinds.json`.
- `GET /api/speed-report` (the Speed report) gains `graphics: {chosen, drawingWith, chips: [..]}`.
- `POST /api/app/restart` restarts the app (new, and useful beyond this). An agent can change the setting and restart, as for any other setting.

## Later, and the real goal

You said you'd rather the app be fast enough never to need the card. The speed work (Q15, R28) keeps going; this switch is for battery today, and the Speed report's "Drawing with" line will show whether the built-in chip keeps up at 120 Hz.
