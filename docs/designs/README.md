# Designs for the seven goals of 12 Dec

*12 Dec 2026, w3. You ticked seven big goals on 12 Dec. Each has a short design here with its own "Decisions for you". Nothing was built when this was written; see Status (20 Dec 2026) at the end.*

## Suggested build order

1. **[Shell sandbox](computer-use.md)** (computer use, phase 1, about 1 week). Agent commands can only write inside the project. First because every unattended run below needs it to run commands without asking you.
2. **[Long projects](long-projects.md)** (about 2 weeks for phase 1). Give MultiZone a multi-day goal; it plans, runs workers in their own copies, paces to a budget, and keeps a review page you tick. Next because it is your own daily workflow, and it builds the review cards that triggers reuse for approvals.
3. **[Triggers and workflows](triggers.md)** (about 1.5 weeks). Runs that start on a file, webhook, schedule, later email, GitHub or calendar, with approval steps and a run history. Grows out of scheduled runs; its email reader feeds the second brain.
4. **[Second brain](second-brain.md)** (about 1.5 weeks). One index over chats, boards, memories and files; ask across it, decisions, timelines. The indexer comes before the notebook, which writes into it.
5. **[Meeting and lab notebook](notebook.md)** (about 1.5 weeks). Record, transcribe, and get decisions and to-dos on a board, with photos and readings. Builds on boards and dictation; searchable once the brain exists.
6. **[Sharing and platforms](sharing-and-platforms.md)** (about 1.5 weeks for phase 1). Packs for zones, skills and boards with one-tap install; the web app; the iPhone app later. The web app and its paired tokens are what guests use in live sharing.
7. **[Live sharing](live-sharing.md)** (about 2 weeks for phase 1). A friend in your chat or board, with cursors and the agent in the room. Last: it needs the web app, scoped guest tokens and a new board format, and carries the most risk.

Computer use's later phases (an agent's own browser, then a whole desktop) slot in any time after step 2; the browser phase is about 2 weeks.

## Why this order

- **Safety first.** The sandbox makes long projects and triggers safe to leave alone.
- **Each step reuses the one before**: review cards (2) become approval steps (3); the email reader (3) feeds the brain (4); the brain (4) indexes notebooks (5); the web app (6) carries guests (7).
- **Value early.** Long projects is the workflow you run by hand today, so it pays back soonest.
- **Risk late.** Live sharing opens your computer to another person; it goes last, on the most-tested pieces.

Phase 1 of all seven is about 11-12 weeks of worker time; everything is months, as expected.

## Status (20 Dec 2026)

Most of phase 1 to 3 of every design is in the code. Built means in the code and listed in docs/REVIEW.md part 3 (T rows, waiting for your okay) unless said otherwise. Checked by reading docs and files, not by running anything.

| Design | Built | Partly built (what is missing) | Not started | Evidence |
|---|---|---|---|---|
| Computer use | P1 shell sandbox (macOS), P2 browser tools | P4: a WSL fence exists but never ran on Windows; native Linux and Windows are policy-only (reads of ~/.ssh and the like are blocked on macOS and in the WSL fence, T157; agents' own file tools ask first everywhere, T161) | P3 container desktop | `src-tauri/src/sandbox.rs`, `tools/browser.rs`, `secret_places.rs`, `key_guard.rs`, `tools/wsl.rs`; T31, T157, T161 |
| Long projects (Goals) | P1 code goals, P2 non-code goals with folder copies and Apply, a worker ceiling setting (up to 12), a disk-space floor, model per task, P3 goals and cards in phone sync (answers come back; T102), P4 learning (estimates, weekly summary, templates: [goals-p4-learning.md](goals-p4-learning.md); T105, T108-T110) | none | none | `src-tauri/src/goals.rs`, docs/GOALS.md; T16 |
| Triggers | P1 folder, webhook, schedule, approvals, history; P2 chains, conditions, retries, GitHub polling | P3: IMAP, Gmail drafts and ICS calendar links done (`ics.rs`; daily and weekly repeats, zones read as the computer's); Google Calendar writes missing, Gmail is draft-only | P4 visual editor (but see T97, automations shown on a board) | `src-tauri/src/triggers/` (`chain.rs`, `github.rs`, `imap.rs`); T17, T18 |
| Second brain | P1 index and ask, P2 decisions and timelines, P4 people and topics | P3: email indexing built, phone only asks the computer; neither checked on a real mailbox or device | none | `src-tauri/src/brain.rs`, `brain_mail.rs`, `brain_people.rs`; T21 |
| Notebook | P1 record, transcribe, write up; P2 bench mode; P3 speakers, to-dos to schedules, several recordings, phone audio copy | P2 bench mode complete (spoken readings after transcribing, phone photo moments, several numbers per photo, editing a reading); P1: live words are a preview, off by default (processor use of whisper not measured) | none | `src-tauri/src/notebook.rs`, docs/NOTEBOOK.md; T22 |
| Sharing and platforms | P1 packs and web app, P2 library from a GitHub repo | nothing left out of P1 and P2 (boards and automations are updated in place since T181) | P3 iPhone (no iOS target), P4 family and team budgets | `src-tauri/src/skillpacks.rs`, docs/PACKS.md, docs/WEB_APP.md; T27, T28 |
| Live sharing | P1 shared chat, P2 shared board, P3 public link (Funnel), P4 two apps on one board (minimal) | P3 and P4 not tried with real Tailscale, internet guests or two computers | none | `src-tauri/src/remote/share.rs`, `remote/funnel.rs`, `src/lib/boardLive.ts`; T25 |

## Next to build

The first three phases not fully built, in the README's order. Sizes are worker hours and share of one weekly usage.

1. **Computer use, phase 3: container desktop.** A virtual screen in Docker with `desktop_*` tools next to the browser tools, opt-in, image downloaded once (1-2 GB). About 20 worker hours, 8% of a week. No decision needed: your 12 Dec answers (docs/designs/DECISIONS.md) cover computer use. It does need Docker installed and running on the build machine, and 1-2 GB of disk.
2. **Goals, phase 2: finish non-code goals.** Done 20 Dec (w2): folder copies with Apply, a worker ceiling setting and a disk-space floor; waiting for your okay (T row in docs/REVIEW.md).
3. **Goals, phase 3: the standalone phone.** Done 20 Dec (w2): goals and cards join phone sync, so you can tick cards away from home; waiting for your okay (T102 in docs/REVIEW.md).

Not on this list but waiting on you: the iPhone app (sharing P3) needs Xcode and an Apple Developer account, and DECISIONS.md says do not start or spend until you say so. Family and team budgets (sharing P4) are in scope but late.
