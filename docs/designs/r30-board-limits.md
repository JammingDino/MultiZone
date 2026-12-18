# R30: generous board limits you can raise

*18 Dec 2026, w3. Design only, for your yes (Q18 in docs/REVIEW.md). Nothing is built. You okayed 24 MB in Q6; this is the "limits you can raise" half.*

## The problem

A board stops saving at 24 MB, and pictures count towards it, so a few big screenshots can fill it. None of the limits can be changed, and the first you hear of one is the error.

The limits today, all fixed in code:

| Limit | Value | Where |
|---|---|---|
| Board size (strokes, shapes and pictures together) | 24 MB | `src-tauri/src/commands/boards.rs:13`, checked at :241 |
| Shared board | 8 MB | `boards.rs:16`, for friends on apps older than 0.23.9 |
| Pages | 100 | `boards.rs:446` |
| Undo | 200 steps | `src/components/Board/BoardTab.tsx:850` |
| Versions kept | 60, and 48 MB | `boards.rs:610, 630` |
| Board recording | 24 MB | `boards.rs:758` |
| PDF import | 80 MB, 30 pages at a time | `boards.rs:975`, `src-tauri/src/pdf_bridge.rs:36` |
| Pasted picture | shrunk to 2,400 px on its longest side | `BoardTab.tsx:138` |
| Sent to the app over HTTP | 32 MB | `src-tauri/src/api/mod.rs:258` |

Agent drawing caps (100 marks a call, 60 nodes, in `src-tauri/src/tools/boards.rs`) are per call, not per board: they stop one runaway reply and never block you. They stay.

## What you would see

**Settings → Boards**, a new section at the end:

> **Limits**
> Board size: [ 24 MB ▾ ]  (24, 48, 96, 200 MB, No limit)
> Pages a board: [ 100 ▾ ]  (100, 500, No limit)
> Undo steps: [ 200 ▾ ]  (200, 1,000)
> Big boards open and save more slowly. Your biggest board is 6.2 MB.

**On the board**, before you hit the limit:
- At 80%, a quiet line in the page bar: "This board is 19 of 24 MB." with **Raise limit** beside it.
- At the limit, in place of today's error: "This board is full (24 MB). **Raise to 48 MB** or move some to another board." Pressing **Raise to 48 MB** saves at once; nothing you drew is lost.
- Board menu → **Board info** shows its size and what takes the room: "Pictures 18 MB, ink 5 MB, recordings 1 MB".

## Options

**A. Settings you can raise, with a warning first (recommended for now).** The table above becomes app settings with today's values as defaults, the 80% line and the **Raise to** button. The 32 MB HTTP cap follows the board setting, so a raised limit works from the phone and the API too. Shared boards stay at 8 MB until no friend has an app older than 0.23.9, as noted in the code.

**B. A, plus pictures kept outside the board (recommended next).** Versions already store each picture once, by its fingerprint (`board_blobs`, `boards.rs:608-660`). The live board would do the same: the board holds "picture abc123", the picture sits beside it. Ink alone rarely passes a few MB, so the size limit almost never comes up again, and opening and saving a picture-heavy board gets much faster. This is the "make files smaller" half of Q6.

**C. No limits at all.** Simplest to say, but a board is rewritten whole on every save (the note at `boards.rs:11`): past roughly 50 MB each save takes long enough to feel, and a runaway agent or paste could grow one without bound. "No limit" is better as a choice you make than as the default.

**Why A now, then B:** A gives you the control you asked for in a few hours. B removes the reason you'd hit the limit, but changes how boards are saved, synced to the phone and shared, so it wants its own careful round and the real board sizes from the Speed report first.

## Cost

| Part | Worker hours | % of the week (rough) |
|---|---|---|
| A: settings, the warning line, Raise to, Board info, HTTP cap follows | 3-4 | 3-4% |
| A: tests (save at, under and over each limit, phone build) | 1 | 1% |
| B: pictures beside the board, moving old boards over, sync, share, export | 8-12 | 8-12% |
| **A** / **A and B** | **4-5** / **12-17** | **about 4-5%** / **12-17%** |

## What could go wrong

- **A huge board on the phone.** A raised limit on the computer could make a board too big for the phone to open smoothly. The phone shows "This board is 150 MB; open it anyway?" instead of freezing.
- **Saving slows down quietly.** We time each save; if one passes 100 ms, the page bar says "Saving is slow: this board is 140 MB" with **Board info**.
- **Lowering a limit.** Never cuts a board: boards already over it keep saving at their size and only stop growing.
- **B moves old boards.** Done per board on first open, keeping the old copy until the new one reads back identical.

## Over the HTTP API

- `PATCH /api/settings/app_settings` with `{boardMaxMb: 48, boardMaxPages: 500, boardUndo: 1000}`; `0` means no limit. Read with `GET`. Checked in `src-tauri/src/commands/setting_kinds.json`; defaults in `src-tauri/src/commands/settings_defaults_0_23_1.json` stay today's values.
- `GET /api/boards/:id` gains `size: {bytes, limit, pictures, ink, recordings}`.
- A save over the limit answers 413 with `{limit, size, raiseTo}`, so an agent can tell you, or raise it when you've said it may.
- Agents may raise these limits; they are about room, not money or safety. They can't touch the shared-board limit, which protects friends' older apps.
