# Worklog

Dated entries: what changed, what was verified, and what was deliberately left
alone. Newest first. Detail belongs in the linked docs; this is the thread.

---

## 2026-11-29 (0.22) — Sunday evening: pushed, then a bug-review sweep

`feat/0.21` pushed at 44ca6f7 on the user's word (a branch, not `main`, so no release). Everything since is committed and unpushed. Two workers plus me, gate (tsc, npm test, cargo test --lib, tauri 2.11.2) green after every merge.

**Built or finished**
- Streaming a long paragraph (2d67f2d): the cost was style and layout over one reveal span per character, not the parse. Words more than two 32-word runs back are plain text in an `<mz-run>`; 4× CPU p95 33 → 18 ms, worst 83 → 19–34 ms; each character still animates once (1602 starts on 1602 elements). The 1.0 Performance item is closed.
- Probe → Plan → Teach finished (w1): prerequisite edges (a DAG, cycles dropped), Teach next respects them, known topics come back on SM-2 intervals; due reviews in the chat, the Study panel and the API.
- macOS close and Dock (w2): the Dock icon reopens a window closed to the tray; closing main with closeToTray off quits even after the quick window existed.
- Long press opens every right-click menu on touch screens (w1), once in shared code.
- Settings writes (w2): a stale tab wrote its whole in-memory copy over newer settings (reproduced); now only the change is sent and the backend merges every write under one lock (`patch_setting`, PATCH /api/settings/:key).

**Bugs found by review and fixed** (each reproduced first, each with a test unless layout-only): research run left "running" after a crash; memory Undo losing a capped-out memory; stray `@replay`/`@settings` tabs; scratchpad save dropping a model write; quiz blank option shifting the answer; SM-2 first Easy = Good; approval card missing for an approval asked before load; the `narrow:` variant never applying in landscape; phone cosmetics; Claude Code restarts mid-turn after a note; home-screen `/` missing project skills; relative `.mcp.json` commands; duplicate agent and server names on import; PATCH /api/window answering mid-animation and dropping a resize from full screen; raw tab/CR in tool-call JSON; legacy tool names in another case; `git commit` of earlier work counted as a change, first commits not listed; edit dropping a BOM and mangling Latin-1; Replay strip overflowing on a long run; cloned voices race.

**Later the same night: security and robustness reviews** (each finding reproduced on a worker instance first, fixed with a test, rechecked live):
- *High*: locked chat deletion left branches/sub-agents unlocked; an agent could approve another chat's tool call via a `#fragment`; the viewer's `mzfile` scheme served any file to any page (exfiltration, reproduced on a release build); `app_control` could loosen its own approval rules.
- *Medium*: shell rules judged only a chain's first command; locked research readable; a revoked device kept its event stream; settings import could set the API token; zone-library and zone ids could name paths; `app_control` file writes bypassed edit rules; cloned-voice file names unchecked. API token compared in constant time.
- Robustness: atomic writes/copies/moves; children reaped after a crash (`util/children.rs`, Windows job object unrun); scheduled-run overlap, time zone, huge intervals, deleted zone; a panicking tool no longer wedges its chat; saved-run render; terminal UTF-8 and cleanup; knowledge-base staleness, Latin-1, binary, dimension change, watcher under `build/`, changes mid-index; Markdown mirror attachments and `## ` headings.
- The updater refuses a changed signature, a tampered bundle and a missing signature on a real release build (throwaway key).
- Policy calls left for the user: on the review page (cards BG, BH, BI).

**Checked, nothing wrong**: crash resume, the corrective nudge and loop guard, fallback and probe, search/replace CRLF and ambiguity, hybrid FTS triggers, CLI images and folder, Files menu, quick assistant.

**Not checked**: a real phone (long press under iOS's own selection), Windows anything, Codex (not installed), displays with different scale factors, iOS (no Xcode on the Mac mini).

## 2026-11-29 (0.21.2) — Release-candidate smoke pass on macOS

The release bundle built from feat/0.21 (`npx tauri build --bundles app`,
ad-hoc signed, 0.21.2), run from its own profiles beside the user's app: `rc`
(a copy of a worker's data, mock provider) and `rcfresh` (an empty data
folder). Scripts are `pw/rc-smoke.mjs` and `pw/rc-ui.mjs` in the harness; the
native window, tray and Dock were driven and photographed with MZ Helper.
Nothing in the app failed, so nothing here needed a fix.

**Passed.**
- §0: `npm run build`; `cargo test --lib`; the release build (2m19s);
  versions agree at 0.21.2 and are ahead of v0.21.0; `releaseBuild` is false;
  `sync-android-icons --check`. The updater-signing message at the end of the
  build is expected without the private key; the .app and .tar.gz are made.
- §1, on the empty profile: the no-provider screen explains what to do
  (welcome card with free-tier providers); built-in skills seed, including
  `about-this-app`; the default directory is ~/Downloads; adding one provider
  installs the five curated starter zones within a second and is enough to
  send a first message; the zone library holds 6 curated, 7 curated-team and
  6 community entries. Launched without a terminal.
- §2: the answer streams (304 SSE chunks); Stop halts it; Regenerate makes a
  fresh answer; edits to a user and an assistant message persist; Branch
  copies the history; chat crossover A→B→A→B→A in the release UI shows each
  chat's own answer every time.
- §4: write, read, edit, glob, grep (path and line 2), create_folder,
  copy_file through scripted turns; the tool list offers no `web_search` or
  `extract`.
- §8: database stats load; the Markdown mirror writes one `.md` per chat with
  correct frontmatter (title, chat id, zone, model, project, times).
- §11: macOS launch, send, file tools.
- §11d editing: an `old_text` found twice is refused with both line numbers;
  `replace_all` changes both; an edit that breaks a `.json` file is reverted
  on disk and reported as reverted. (An edit before a `read` is refused,
  which is intended.)
- §11e tray, in the release window: the close button hides the window and
  the process keeps running; the tray menu (Open app window, Open in browser,
  Quit MultiZone) brings it back and its Quit quits; reopening the app while
  it is hidden (the Dock's reopen event, sent with `open`) shows the window;
  ⌘Q quits; with *Close to the tray* off the close button quits. A turn
  started with the window hidden streams and finishes.
- §12: API up 1.3 s after a cold start; first chunk after 2 ms (mock, local).

**Not runnable here, and why.**
- Windows-only and Linux items, the installer, SmartScreen, uninstall and
  registry checks (§1, §10, §11, §11f): left alone.
- The APK signing check (§0): no Android release build on this Mac.
- §9 updates: needs a published N+1 release.
- Anything needing a real model: auto-title quality, image-only titles,
  `smart_search`/`smart_fetch`, knowledge (RAG), the model choosing plan mode
  or `search_local_files`, sub-agent fan-out timing, voice and dictation.
  The mock answers what it is scripted to.
- Launching the binary a second time on the same profile: test profiles skip
  the single-instance plugin on purpose (so they can run beside the user's
  app), so a second copy starts. The real single-instance path needs the
  unprofiled app, which is the user's own data.
- *Open in browser* from the tray: it would open a tab in the user's browser.
- Visual-only items (light-mode flash, font on the first frame, dropdown
  stacking, animations, touch drag, Replay visuals) were not walked one by
  one this pass.

**Harness note.** The first launch of `rcfresh` opened in browser mode (the
profile default) and its new database came up holding another test profile's
settings (`apiToken`, `defaultDirectory`, theme). The app has no code that
copies settings between profiles, and two stale Brave tabs titled MultiZone
were open on the shared loopback address, so a tab left over from an earlier
profile writing its in-memory settings into the new server is the likely
route. Unconfirmed and profile-only: one install has one data folder.
Reset that profile's rows and set `openIn: window` before launching it.

---

## 2026-11-28 (0.22) — Parallel workers, and a lighter thread

**Workflow.** Test agents now run their own app instances beside the user's
(`MULTIZONE_PROFILE`, 37afd5a) from their own worktrees, with Vite per worker
and a mock provider each; the harness (`mzh`, `mzmem`, Playwright scripts)
lives machine-wide in `~/.claude/skills/multizone-harness`. Two workers ran
beside the coordinator: the agent loop manager (repair, nudge, resume) and the
small review fixes; both merged into feat/0.21 with the gate green.

**Memory.** Measured on a release build installed to /Applications, in the
real window: the empty app is ~136 MB (app, GPU, WebContent, networking);
opening a 500-message chat added ~225 MB, all of it the mounted thread. Every
turn stayed mounted (content-visibility skips paint, not memory), so the
thread now mounts its latest 40 turns and grows as you scroll up: ~361 →
~195 MB. Settings, plots and the pairing QR load on first use; the startup
chunk went from 2,015 to 1,561 KB.

**Found on the way.** Closing a dialog could take the browser tab off the app
(and close the Android app): a history push landing before a pending back()
resolved. Fixed (0eff83a). Settings as a tab through `POST /api/layout/show`
does not open in browser mode: the page's store and its Trellis layout
disagree. Pre-existing, handed to a worker. *Later the same day: the
real cause was simpler. The event bridge never forwarded `show-tab` or
`layout-set`, so a browser window never heard the request (0fd12fc).*

**Second batch.** Replay rebuilt after DeepSeek Harness's trajectory view and
Kilo Code's task timeline: run numbers on top, a coloured strip of the run,
turns with numbered tool steps, search, and detail tabs (60dfa2c). Worker 2
pinned the plan above the composer and let a short reply ("go ahead") approve
it. Worker 1 made a turn's changed files a before/after diff, so a command's
files count too. All three are on the review page as non-blocking items; the
merge only conflicted on one import line.

**Third batch: memory pass 2.** The ~950 MB was streaming. Four chats
streaming for 10 minutes in the real window took the app from 168 to 758 MB,
still climbing. There were two causes. The frozen thread window kept every new
turn while you followed the stream (3893128). Each stream event was its own
store `set()`, which woke every subscriber, and React keeps its update queue at
the largest size it ever reached (263f7d4: `batchUpdates` holds notifications
until a drain ends). On a clean profile, WebContent now peaks around 454 MB
and falls back to ~344 MB. The Rust process still grows a little, but `heap`
shows live bytes flat; the growth is SQLite's page cache, capped at about
18 MB, plus allocator fragmentation. Not a leak. Also: the release build
would have failed, because the quick assistant's plugin pulled Tauri past the
JS package (1bad6ce).

**Workers, same batch.** Claude Code zones now see attached images and run in
the chat's project folder, so the environment line Claude Code adds is true
(126f0f6). A user-role note (recalled memories) changed the user messages
every turn, so the parked CLI run was never continued. Prompt caching went
from 76% to 95% once turns are compared as groups (d61e18c). The run key now
includes the system prompt and the folder. Research answers list their sources
once; page excerpts keep the passages that answer, and read tables (1 → 7 of
10 facts kept on the JWST pages, 15dd1ed). A model that entered plan mode by
itself never got plan mode's rules, so it never asked first. It does now
(67505d3), and the whole plan path is ticked.

**Afternoon: measured, then finished.** Startup against v0.21.0 (release
builds, fresh profiles): ready in ~0.7 s both, idle memory 362 → 144 MB, nearly
all of it GPU, from the solid default look. Scrolling a long chat: p95 under
20 ms. An hour of streaming in the real window: WebContent held, then fell to
~285 MB; the app process stayed at 100–120 MB. The speed loop is ticked. With
the CPU slowed 4×, one very long paragraph still stutters; a finished reveal
animation no longer stays live (730613f), which cut its worst frame from 150 to
66 ms.

The workers covered the rest of the plan's open items:
- **Study mode:** keyword search beside embeddings, source coverage, five
  source-grounded study tools, a scratchpad, and Find my level → curriculum →
  Teach next with a check question that counts.
- **Folders handed to a chat:** `{granted}`, large drops by path, the Files
  menu, recent folders.
- **Projects:** a project's own skills, `.mcp.json` and agents.
- **Screen lock:** locking the screen relocks the app (macOS; Windows written,
  untested).
- **Window API:** `GET`/`PATCH /api/window`, after an agent-control audit.
- **Diagrams:** Mermaid now fills its column. Every diagram had been drawn at
  300 px.

A bug review of the afternoon's merges found six real bugs, each fixed with a
failing test, two of them in the morning's thread and store changes. A plan-mode
pass with Haiku listed nine frictions. The bug-level ones are being fixed; the
design ones are on the review page for the user.

**Harness lessons:**
- `innerText` in a frame probe forces a layout and makes the probe the jank.
- A build older than 37afd5a ignores `MULTIZONE_PROFILE` and hands off to the
  user's running app; for a before/after, apply that one commit.
- `target/debug/build/multizone/<hash>` grows by GBs per build and filled the
  disk once. Prune folders over an hour old.

## 2026-11-28 (0.21) — Overnight runtime-test pass on the Mac mini

**Why.** A long list of release-plan items were built and unit-tested but had
never run in the app. A mock provider that follows a scripted agentic turn
(`script=[…]`) and records every request (`MOCK_DUMP`) made most of them
runnable without a real model, from the API and a scripted browser.

**Passed and ticked in RELEASE_PLAN:** revert (0.10.1), plan mode end to end
(0.12.0/0.12.1), the loop guard in a sub-agent (0.14.1), a 22-step plan's
scrolling (0.14.6), a saved run from ⌘K (0.15.4), the PDF session-log toggle
(0.13.4), the `{project}` edit boundary and AGENTS.md handling (0.14.5), fork
scopes (0.15.2), MCP prompts and resources against a spec-shaped server (0.15.3),
and frame timings for one and four streams (0.9.16).

**Bugs the runtime tests found, all fixed with a regression test that fails
without the fix:**

- Checkpoints, the approved plan and stop-after-step were written under the
  zone's id and read under the perspective lane (or none), so Revert never
  appeared, the executing turn never saw its plan, and Stop did nothing.
- An approved absolute path outside the allowed folders was re-read under the
  project: the prompt showed one path and the file went to another.
- A "with branches" fork carried sub-agent runs spawned after its cut.
- A nested fork with branches or everything copied itself into itself until the
  stack overflowed and the app aborted.
- An API turn sent with `?wait=true` died when the caller hung up.
- From a browser or a paired phone, every upsert (providers, zones, projects,
  skills, …) failed with "missing field `name`": the transport sent
  `{provider: {…}}` where the route reads the struct itself.

**Keyboard leftovers from 0.21, fixed:** Trellis's own F6 and Ctrl+Shift+Enter
acted behind an open model list (and the combobox took Ctrl+Shift+Enter as a
pick); the Settings tab's Ctrl+F reached past the palette or a list. Also, a
skill whose name has spaces is now one `/word`.

**Built:** Settings → Saved runs, the 0.15.4 editor — parameters as rows, blanks
without one offered as chips, one-file export and import with the zone by name —
and ⌘K now asks for a run's parameters before starting it. The browser-upsert
fix first guessed from the body's shape and emptied a run's `values`; the
commands are now named in `BODY_IS_ARGUMENT`, with a test against the call sites.

### Not done

- Items that need a real model's judgement are annotated, not ticked: plan mode
  from prose, the research path, cross-zone reachability, image-only titles, and
  a model repairing a failing typecheck.
- No "before" build was measured for 0.9.16; the numbers are after only, in
  headless Chromium rather than the Tauri webview.

---

## 2026-10-08 (0.19.0) — A lighter app, and the plan cut down to what is current

**Why.** Task Manager showed WebView2 at ~4% CPU and ~5% GPU with the window
in the tray. The topography background effect was redrawing the whole window
every frame: Tauri hides the window but never tells WebView2, so the page
believed it was on screen.

- **Hidden means hidden.** `background.rs` sets the webview invisible and its
  memory target low while the window is in the tray or minimised; tray, second
  launch, taskbar and focus all mark it visible again. Timers in a hidden page
  are throttled to about 1 s, which stream draining tolerates (its timers are
  not chained, so intensive throttling does not apply).
- **Effects paced** (`lib/appActivity.ts`): ≤60 fps, 20 fps unfocused, none
  hidden. Topography's per-frame Path2D and closures are gone; the grid stops
  re-rendering when the pointer is still.
- **Pollers.** The approval queue polled every 2 s forever despite a comment
  saying otherwise; staged edits likewise. Both now poll only while a turn runs.
- **Startup script 5.9 → 2.3 MB.** mermaid, pdf.js and Prism grammars are
  dynamic imports. Two traps worth remembering: a `manualChunks` entry for a
  dynamically imported library pulls the modules it shares with the app into
  its chunk, and so the whole library back into the preload list; and
  `PrismAsyncLight` imported from the package root still bundles every grammar
  through the root's full-Prism export — import it from its own entry.
- **GPU engine delete.** The release plan's open item turned out to have no
  code behind it; built (Settings → Dictation) rather than ticked.

**Docs.** RELEASE_PLAN.md drops 0.1.x–0.16.x into RELEASE_HISTORY.md (verbatim,
by script, links rewritten both ways and checked); their 28 open items are
carried into the plan. 0.18.2 is written up from its commits. ROADMAP's status
table had 0.2.x–0.15.x as "Planned" — all shipped — and now matches the tags.
Six runtime checks confirmed by hand are ticked.

**Version.** 0.18.3 was CI's post-release bump and never shipped; study mode is
a minor release, so 0.19.0. `releaseBuild` stays false.

**Verified how.** A vite harness with Playwright: 61 / 20 / 0 fps focused /
unfocused / hidden and 60 again on show; Rust highlighted, a flowchart drawn
from the lazy chunk. `tsc -b`, `npm test` (105), `cargo test --lib` (453).
Not run in the Tauri shell: the tray and taskbar paths of `background.rs` are
the first thing to watch.

---

## 2026-10-08 — Study mode, second slice: cheat sheets, study tabs, projects the model sets up

- **Cheat sheets.** `make_cheatsheet`: one dense Markdown page per topic, kept
  as a study set (`kind = 'cheatsheet'`, `body` and `updated_at` — migration
  051), editable by the learner and revisable in place by the model via
  `set_id`.
- **Study sets as tabs.** A deck, quiz or sheet pops out of the chat into its
  own tab (`study:set:<id>`), and a project's review session is
  `study:review:<projectId>`; `Study/StudyTab.tsx` hosts both, with grid, list
  and one-at-a-time layouts and printing. An auxiliary tab keeps the chat it
  came from active, so the workspace panel stays with that chat.
- **Maths that survives JSON.** `lib/studyMath.ts` puts back LaTeX commands
  JSON escapes ate (`rac` → form feed + `rac`) and wraps bare LaTeX in short
  fields; `scripts/study-math.test.mjs`.
- **Projects the model sets up** (`project_setup.rs`). "New project" and "New
  study project" from the composer: the project is made under a placeholder,
  the model names it and picks an icon and colour from the opening message,
  and it gets a folder under the save directory before the first turn runs.
  Optionally the model draws an SVG icon (sanitised, kept in
  `generated_icons` — migration 050) offered under "Generated" in the icon
  picker for any project or zone. Sources can be added from the same flow and
  are indexed.

**Verified how.** `tsc -b`, `npm test` (105), `cargo test --lib` (452). Not
yet run in the Tauri shell.

---

## 2026-10-06 — Study mode, first slice

The backlog entry in [RELEASE_PLAN.md](RELEASE_PLAN.md#backlog--unscheduled),
cut to grounding + flashcards + quizzes + spaced repetition. No audio, slides,
probe/plan/teach loop or shared mode surface yet.

- **Per project.** `projects.study_mode` (migration 049), a toggle in the
  project editor. A chat in a study project gets a `Study mode` system snippet
  (answer only from the sources, cite everything, say "the sources don't cover
  this"), the project's `search_local_files` whether or not the chat opted into
  knowledge, and loses the web tools — withheld from the request and refused at
  dispatch, the same two locks plan mode uses.
- **Tools, injected by the mode** (`study::apply`, beside every
  `apply_plan_mode`): `make_flashcards`, `make_quiz`, `study_progress`. Not a
  zone tool group, so the toolset budget test is unchanged.
- **State.** `study_sets`, `study_cards` (SM-2: four grades, "Again" back in 10
  minutes, Easy ×1.3), `study_questions`, `study_attempts` (every answer kept).
- **UI.** Inline deck (flip, grade) and quiz (answer, explanation, source,
  restored on reload) renderers; a Study tab in the workspace panel, shown only
  in a study project, with the due count, a keyboard review session, and every
  deck and quiz. Six routes under `/api/projects/:id/study` and `/api/study/*`,
  and `study-changed` is forwarded to remotes. Exports draw decks and quizzes.

Also fixed in passing: `GET /api/projects` selected its own column list, which
had been missing the 0.14.5 check commands, so it could not decode a row; it
uses `PROJECT_COLS` now.

**Verified how.** `cargo test --lib` (447; new tests for the SM-2 ladder,
lapses, the ease floor, deck/quiz storage, answer-index refusal and the tool
withholding), `tsc -b`, `npm test` (96, including the route-map drift check).
Not yet run in the Tauri shell.

---

## 2026-09-28 (0.18.1) — Visual coherence

A feature request written from an annotated walk-through of the app, then
worked through one commit per section; the checklist is in
[RELEASE_PLAN.md](RELEASE_PLAN.md) under 0.18.1. The version was already
0.18.1 — CI bumps it after a release — so nothing was bumped.

**Verified how.** A browser harness (a scratch Vite entry, not committed)
mounted the sidebar, settings, zones, composer, plots, context panel and the
attachment tray with seeded store state, and headless Chrome screenshotted
them. It caught one real bug before commit: media staging went through the
image reader, which decodes to downscale and so rejected every recording.
`tsc -b`, the script tests (a new one for notification endings) and
`cargo test --lib` (435, new tests for plot normalisation and the media wire
shapes) pass. Nothing here has run in the Tauri shell yet.

**Worth knowing.** `plot_function` used to echo its arguments; it now
normalises and validates them, and the renderer prefers the result over the
arguments — older saved calls still draw from their arguments. Audio/video
capability is a name heuristic kept in two places (`ocr.rs`, `lib/media.ts`),
the same arrangement vision already had. Settings → Chat was split into Chat,
Runs and Approvals; the setting keys did not change.

**Left alone.** A shared settings-section component (the tabs already agree by
convention); a notification click that opens the chat (the desktop
notification plugin has no click action).

**Second pass, same day.** From a look at the running build:

- The composer's top rule and the sidebar footer's ran across the window at
  different heights; the composer's is gone.
- Same rail component was not the same rail: Configure Zones is now a page of
  Settings, its items nested under "Zones". `settingsTab` moved into the store
  so "edit this zone" from anywhere can land there; the separate modal, its
  back-to-settings breadcrumb and the old Zones tab were deleted.
- The chat sidebar snapped shut because the collapsed `<aside>` dropped the
  transition class; the workspace panel unmounted instantly. Both slide now.
- Thinking defaults on, and hosted models get a fallback chain of four request
  shapes plus a per-model manual choice — the case was OpenCode Go, where the
  one guessed field was refused and thinking silently went away. The
  catalogue's `reasoning` flag is read for models the name does not identify.
  Which shape OpenCode Go actually accepts has not been tried against it.
- Exports now mention recordings and videos.

---

## 2026-09-28 (0.18.0) — Runs nobody is watching

Five changes for the run that is left alone. Each landed as its own commit.

**Stop, before the first token.** The cancel flag was read once per stream
chunk, so a server prefilling a long prompt — minutes on a local model — or a
provider that never answered held Stop, and the composer, for as long as it
liked. The request, every chunk wait and the Smart-routing call are now raced
against the flag (polled every 100 ms; the flag is a plain `AtomicBool` every
caller already shares). Dropping the request closes the connection, which is
also how llama.cpp learns to abandon the prefill. The window no longer waits
for the backend's `cancelled` either: `stopChat` settles the turn locally.
That opened one hole worth closing: a message sent while the old turn was
still unwinding was queued behind it and then *dropped*, because a cancelled
turn discarded its queue. The queue is now dropped at the moment of the stop,
in `cancel_chat` — shared with the HTTP API, whose cancel only ever flipped the
flag — so what is left at the end was sent after the stop and is delivered.

**Close to tray.** `CloseRequested` is handled in Rust, so the title bar's X,
Alt+F4 and the taskbar all agree. It hides only once a tray icon actually
exists. The single-instance plugin came with it: with the app usually still
running when someone "reopens" it, a second launch would otherwise be a second
process on the same database — and, once schedules existed, a second scheduler
firing every run twice.

**Smart compaction.** Four rules before a `smart_compact_through` cutoff:
superseded results (same call, same arguments, later) dropped; tool output
trimmed to head and tail; long argument values replaced by their length; old
inline thinking stripped. Request-only and deterministic, like the summary
cutoff, so the prefix cache holds. Auto-compaction now tries it first and only
writes a summary when trimming did not bring the chat under its window; an
overflow error retries once trimmed, then once summarized. The meter was the
awkward part: its conversation estimate is computed in TypeScript from the
messages it holds, and duplicating the rules there would be a second copy to
drift. The backend reports `trimmedTokens` instead and the meter subtracts it.

**Rolling context.** A per-chat limit; past it the cutoff jumps to 70% of the
limit, only ever on a unit boundary, so the provider never sees a result
without its call and the prefix holds still between moves. The latest user
message is exempt — in a long agentic turn it is the task. A turn that
outgrows the limit mid-run is rebuilt at the next step. `mark_important` notes
are shown at the top of what is kept; a pinned *result* that has been
forgotten comes back as text, since a bare tool message would be rejected by
every provider. The standing prompt is mostly the user's point: check your
notes before exploring or testing, and do not re-verify what a note says is
done.

**Scheduled runs.** Once, every N minutes, daily, or on weekdays; into a new
chat or appended to one; optionally handed the tail of another chat, for
progress reports. A 20-second scheduler reschedules each run *before* firing
it, so a crash cannot fire it twice, and a run missed while the app was closed
fires once rather than once per miss. Firing goes through `run_send_entry`,
so a scheduled turn is an ordinary turn. `schedule_run` is dangerous and
always asks.

**Verified:** `cargo test --lib` (427, including new tests for the next-run
arithmetic with a weekday skip, the rolling cut against a real database and
the smart-compaction rules), `tsc -b`, `npm test`, and the route-map drift
check.

**Not verified:** any of it in the running app. The tray, the scheduler firing
with the window hidden, and Stop against a real prefill all need a pass —
listed in TEST_CHECKLIST §11e.

**Deliberately not done:** a notification when a scheduled run finishes (a
finished turn does not notify, on purpose — 0.14.3); rolling context for
multi-model chats, whose transcript is built differently; saved-run templates
as scheduled prompts.

**Later the same day — dictation on this computer.** One click in Settings →
Dictation downloads whisper.cpp's prebuilt server and a model and makes it the
dictation provider. The alternatives were weighed and dropped: embedding
whisper.cpp through `whisper-rs` is what 0.8.0 removed for needing libclang at
build time, and a pure-Rust whisper (candle) is a large dependency plus a
decoder loop to maintain. The prebuilt server needed no client work at all —
`--inference-path /v1/audio/transcriptions` makes it answer the request
`stt_api` already sends, including `verbose_json` — so the whole feature is a
downloader, a process supervisor, and one branch in `stt_config`.

Both downloads are pinned and verified: the engine to the SHA-256 GitHub
publishes for the v1.9.2 asset, the models to Hugging Face's content hashes
at one repository commit. Checked by hand (the archive layouts, the server's
flags, a live request) and by an opt-in test that starts the downloaded
server the way dictation does and transcribes `jfk.wav` — 0.7 s, one line.
Two things only the live run showed: whisper.cpp joins segments with `"\n "`,
which would have put line breaks mid-sentence in the composer; and Git Bash
rewrites a `/v1/...` argument into a Windows path, which looked like the
server ignoring `--inference-path` (it does not affect the app, which spawns
without a shell).

**…and on the GPU.** whisper.cpp's CUDA packages were measured rather than
assumed. The 11.8 one (273 MB) does not ship cuBLAS: its GPU backend fails to
load without a word and the server says "no GPU found", which on a machine with
no CUDA toolkit is every machine. The 12.4 one (670 MB) carries cuBLAS and the
runtime and needs only the driver. On this machine's RTX 4070 Ti SUPER, Large v3
Turbo on the 11 s sample: ~16 s on the CPU build, ~0.13 s on the CUDA build,
same text. With CUDA made unavailable it falls back to the CPU on its own, so
the GPU download replaces the CPU one rather than sitting beside it, and `-ng`
is how the toggle turns the GPU off. The opt-in test now runs in both modes
and asserts the server reports where it actually ran.

---

## 2026-08-17 (0.14.5) — What the agent knows before it starts

Five things an agent should have had before its first step, and until now had
to earn one tool call at a time.

**Where an edit may land.** 0.14.2 shipped approval by kind of work and left
the deferred half open: the category answers *whether* editing is
auto-approved, never *where*. Path allow and deny lists, the same shape as the
shell lists — and one deliberate asymmetry between them. A command matching no
shell rule falls through to the category, because an allow list there is a
shortcut. A path allow list is a **boundary**: an edit outside every entry is
asked about even where the category says auto, since being asked about exactly
those is the reason to draw one. `{project}` stands for the chat's own
directory, so the rule almost everyone wants survives changing projects.

The matcher is where the work is. Canonicalize first — symlinks followed, `..`
resolved, `\\?\` stripped, case folded on Windows and only on Windows — then
compare a whole segment at a time, so `/srv/app` does not quietly cover
`/srv/app-backup`. Both ends of a move are checked. A rule that cannot be
anchored is dropped rather than widened: dropping an allow rule costs a prompt,
and keeping it, read as a rule about the filesystem root, could cost a
repository.

**The repository's own instructions.** Most repos an agent meets already carry
`AGENTS.md` or `CLAUDE.md`, written for exactly this purpose, and we walked
past them. Read from the working directory up to the repository root — and no
further. The walk that keeps climbing is how a stray `CLAUDE.md` in a home
directory ends up in the prompt of every project underneath it, which is very
hard to notice from inside a chat. The preamble states precedence, because
these are instructions from a third party: above the model's habits, below what
the user asks for now.

Directory-specific rules are the same idea with different timing. `src/generated/`
saying "never edit these by hand" is relevant when someone opens a file there,
not in every prompt forever, so it arrives on the first read under that folder
and once per folder per turn.

**The repo map.** Seven agents each spend their first several steps working out
where things are, in parallel, to reach the same answer. The map is a
fixed-size answer: definitions ranked by a PageRank over which files refer to
which. Ranking is the whole point — an alphabetical dump of 4,000 symbols costs
the budget and buries the ten names that matter, and "referenced by something
itself referenced" is the only thing separating a map from a word count.

Two decisions worth recording. It is **held for ten minutes past a change**:
an agent editing files moves the signature almost every turn, and a system
prompt that moves every turn is a provider prefix cache discarded every turn,
to reflect one function appearing in one file. And extraction is line patterns,
not the tree-sitter the plan named — a C grammar per language is tens of
megabytes on every clean build, in a repo that moved CI onto this machine to
keep the edit loop short. The failure mode of a missed definition is that it
ranks lower than it deserves; the map says of itself that it is a map rather
than an index.

**Checks after an edit.** An agent that has just edited four files reports
success in prose, which is what it is best at and therefore what tells you
least. A project carries a lint and a test command; they run when a turn that
changed files is about to finish, and the output comes back as one more step.

The plan said "fed back as the next turn's input". It is fed back within the
same turn instead, because a failing test the model learns about next turn is
one the user has already been told was a success. Lint first, since a type
error explains a test failure and is cheaper to read than the same failure as
fifty lines of stack. Once per turn — re-running after every repair is how
thirty seconds of tests becomes the whole step budget. Truncated from the
front, because a compiler prints its errors last. A command that never ran has
not passed. And the model is told it may disown a failure that was already
there, or this becomes a repair loop over someone else's bug.

### Verified

`cargo test --lib` 296 passed (49 new across the four modules), `npm run
build`, `npm test`. Migrations 039 and 040. The three runtime tests on the
release plan are open: all three need a live model against a real repository,
which is the only place any of this can actually be judged.

### Left alone

Nothing was inferred where it could have been guessed. No default lint command,
no assumed test runner, no instruction file invented for a project that has
none — a check nobody wrote down producing a confident failure about the wrong
thing is worse than no check.

---

## 2026-08-17 (0.14.4) — Whose limit, and what the clock was measuring

Two corrections, both the same kind of mistake: a number that was accurate
about something other than what it claimed to describe.

### The limit belonged to everyone

Raising it from the card in one chat raised it everywhere, because it was a
single app setting. That is the opposite of what someone means by lifting a
ceiling to let *this* piece of work finish — they have decided about this task,
not about every future one.

Chats now carry their own `spend_limit`, resolved against the **session root**.
The root matters: spend is counted across a chat and every sub-agent under it,
so a sub-agent holding a ceiling of its own would be a limit inside a limit,
and whichever was smaller would silently win without saying so.

`NULL` inherits the global default; `0` means unmetered. That is why the column
is nullable rather than defaulted to zero — "no limit" is an answer somebody
gave, and it has to be distinguishable from never having been asked.

The Settings value stays, and its copy now says what it actually is: the
default for chats that have not chosen.

The API drift test caught the new command before I did, which is the second
time that test has paid for itself. It is now `POST /api/chats/:id/spend-limit`
rather than a GUI-only exemption, because provisioning a chat with a budget is
exactly the sort of thing a script would want.

### The clock was counting reading as writing

After every tool result the model re-encodes the whole conversation — which has
just grown by that tool's output — before it streams anything back. On a
ten-step turn that prefill is most of the wall clock, and all of it was being
counted as generation time.

Tracked per step and excluded now. The subtlety worth writing down: the *first*
step's prefill must not be counted, because it is the time-to-first-token and
the turn's clock does not start until the first token arrives. Counting it here
would subtract it twice and report a speed higher than the provider ever
reached. So the prefill clock only starts on steps after the turn has produced
something.

The status line says **"Reading the conversation…"** during it rather than
"Generating…". The difference between "the model is slow" and "the context is
large" is the entire diagnosis, and the previous label hid it. The stats card
carries `…of which read the context` beside the tool and approval rows.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 246 passed, 0 failed |
| `npm run check:all` | clean |
| Per-chat limits, two chats side by side | **not yet** |
| tok/s against a provider's own logs | **not yet** — the number to compare against is the point of the change |

---

## 2026-08-17 (0.14.3) — What the first real run showed

Everything here came from using 0.14.1 and 0.14.2 rather than from the plan.

### The spend limit did not stop anything

A session limited to 0.1M went past it during the first test and kept
answering afterwards — just without tools. That is not what a limit is. The
user set a number meaning "do not spend more than this"; the app read it as a
suggestion.

The 0.14.1 design was the bug in miniature: on reaching the limit it gave the
model one more tool-free step to explain itself. That step is **another paid
request, and the largest kind** — a wrap-up re-sends the entire context. A
limit that spends past itself to apologise for spending is not a limit.

Now: the loop ends at the boundary, no further request, in this chat or any
other in the session. The user is told by the app, for free.

And it asks. The card carries the numbers and three answers: a specific higher
limit computed from what was *actually spent* (offering 110k to a session
already 26% past 100k is not an offer), a much higher one, or none. Taking one
raises the limit and **continues the stopped run** — a limit you have to raise
and then re-ask is one people turn off permanently. Leaving it alone is an
answer too, and the card says so rather than nagging.

Made visible before it bites: `126.4k/100k` on the header chip, amber at 80%,
red at 100%, and a bar in the popover — the only bar there, because it is the
only number with an end. Labelled *spend, not context*, which is the confusion
that meter invites by design: context is how big the next request is, spend is
what the whole session has been billed, and only one of them stops a run.

### "The model wants to run run command"

That is what the approval prompt said. The command itself — the entire content
of the decision — was behind a link that unfolded raw JSON.

Approving a shell call without reading the command is not approval, it is
assent, and the prompt was asking for assent. It now draws the call the way the
step card draws a finished one, same families, so what you approve looks like
what you will later inspect. Raw arguments stay one click down.

The other half, and the better half: a rule can be written *from the prompt*.
*Always allow* / *Never allow*, with the prefix chosen from a short list
(`npm run build` → `npm run build`, `npm run`, `npm`) and shown in full, saved
to the same lists Settings edits. Walking to Settings to write a rule about a
call you are being asked about, while the turn sits blocked waiting for you, is
a trip nobody makes.

### Notifications, for the two moments that block

A tool approval and an `ask_user`. Both stop a run indefinitely — the approval
until its five-minute timeout auto-denies it and leaves the agent stalled with
no visible cause — and both are most likely to arrive while you are somewhere
else, because the reason to start a long run is not to sit watching it.

Only when the window is in the background: a toast about something already on
screen is noise. Taskbar attention always, OS notification when unfocused,
cleared when nothing is waiting any more.

A finished turn deliberately does **not** notify. Completion is the expected
outcome, and a toast for every one of them is how people learn to dismiss
toasts unread — including the two that mean a run is blocked on them.

### 1.0 tok/s from a provider running at fifty

Both halves of that number were wrong.

The live figure was a whole-turn average, which cannot answer the question
someone watching a stream is actually asking: *how fast is this provider going
right now*. An average is dragged down by every pause already in the turn and
moves more slowly the longer it runs, so a model falling off a cliff and a
provider swap that changed nothing look the same. It is now a rolling
five-second window, falling back to the average when nothing is streaming —
where a rolling window would read a truthful, useless zero.

The final figure excluded tool time but not the two minutes the turn spent
waiting for someone to press Approve. That is a number about the person, not
the model. Approval wait is now tracked separately and excluded, and the stats
card names both waits — `…of which tools ran`, `…of which awaited approval` —
so the gap between total time and generating time is never a mystery.

### A field-name mismatch nobody could see

`StreamPayload` serialised `message_id` and `zone_id`; every reader in the
frontend used `messageId` and `zoneName`. `rename_all` renames variants, not
fields. Both reads were silently `undefined` — the routing chip named no zone —
and nothing threw, because a wrong field name across that boundary is not a
type error on either side of it. Fixed with `rename_all_fields`, which is what
the TypeScript types had always described.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 246 passed, 0 failed |
| `npm run check:all` | clean |
| The new frontend logic | **untested** — there is still no frontend test runner (TEST_STRATEGY item 2); the rolling-rate window, the prefix suggestions and the limit card are all covered only by the typechecker |
| Notifications, live | **not yet** — needs a real background window |

---

## 2026-08-17 (0.14.2) — Approval that isn't all-or-nothing

The shipped advice, in the README, was: before a long run set auto-approval to
*Everything*, because a sub-agent cannot show you a prompt. Read the warning,
turn the safety off, hope.

The slider could not express anything better, because it measures the wrong
thing. "How dangerous is this tool" and "what kind of work do I want to be
asked about" are different axes. `delete_file` and `run_command` are both
danger 2; someone who lets an agent edit a repo has not thereby agreed to let
it run arbitrary commands. Reading files all day is nobody's idea of twenty
useful prompts.

**Seven categories**, not the five the plan scoped: read, edit, shell, web,
MCP, sub-agents, app state. Web earned its own — "search the web but do not
touch my files" is a real policy someone holds. App state earned its own
because `app_control` rewriting the user's own app belongs nowhere else.

Each is auto / ask / **inherit**, and inherit is a real third state rather than
a styled default. An install that never opens the panel has to keep behaving
exactly as it did, which means "undecided" must be representable. An unknown
tool categorises as app state, not read: a tool this build does not recognise
is the last thing to wave through.

**Shell prefix lists.** Longest match wins, so "allow `git`, deny `git push`"
reads the way it resolves. Two details that matter more than they look:

- Prefixes match on **whole words**. Allowing `git` must not allow `gitleaks`.
- A tie goes to deny. Two equal-length rules disagreeing is a configuration
  mistake, and the safe reading of a mistake is the strict one.

A denied command is refused outright, not prompted. The user answered that
question by writing the rule down; asking again would be asking it twice.

**Per-zone overrides** merge per key, so a zone with an opinion about shell
does not silently discard the global decision about reads. Zone prefix lists
are *added to* the global ones — a deny list that can be dropped by configuring
something else is not a deny list.

### Deferred, deliberately

"An implementer gets edit inside the project root" is in the plan for this
release and is **not** here. The category answers whether editing is
auto-approved, not where. A path constraint wants the same treatment the shell
lists got — a real matcher with its own rules about what a prefix means — and
bolting a boolean onto a category would have shipped something that reads like
a guarantee it cannot make. Moved to 0.14.3, next to the project-root work.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 246 passed, 0 failed (12 new) |
| `npm run check` | clean |
| A zone with shell on *Ask* and `npm run test` allowed | **not yet** — needs a live run |

---

## 2026-08-17 (0.14.1) — Guardrails on a runaway turn

### What the step budget was not doing

It stopped a long turn, but late and silently. A model calling the same
failing command twenty times spent the whole budget, paid for twenty requests,
and ended with a wrap-up that never mentioned it. Seven panel members multiply
that by seven; a background sub-agent does it unwatched.

`llm/runaway.rs` hashes `(tool, arguments, result)` per call over a window of
12 and catches four shapes. Three were in the plan — four identical triples,
three consecutive identical errors, the A/B/A/B oscillation. The fourth turned
up while writing the tests for the others:

**A leader re-briefing one sub-agent all turn.** Every message differs, every
answer differs. Nothing repeats, nothing alternates, and the turn runs its
entire budget passing one task back and forth. None of the three pattern rules
can see it, because there is no pattern — only a count. Seven delegations to
the same target now stops it. Reading and collecting are deliberately not
counted: those are how a leader *uses* what came back, which is the behaviour
the cap is trying to produce.

### Stopped, not aborted

The turn gets one more step with tools withheld, carrying a note that states
the evidence rather than the verdict. "You called X four times and got the same
result each time" leaves reporting as the only move. "You are looping" invites
a model to argue, or to try once more with a preamble.

A hard abort would be one request cheaper and much worse: the user gets a dead
run with no sentence, and a sub-agent's parent gets nothing at all — what the
parent reads is the sub-agent's last message.

Surfaced in three places, because a background sub-agent that went in circles
still returns a confident-sounding paragraph: an amber card in the thread
(amber, not red — nothing failed, and neither "open settings" nor "try again"
applies), a `runaway` session event, and a mark on the node in the stack
tracer. A sub-agent's runaway is recorded on the parent chat too.

The tests are mostly about what must **not** trip it. A false positive kills a
working turn mid-task, which is worse than the loop it prevented.

### There was no 429 path at all

A rate limit came back as a provider error and ended the turn. One chat rarely
meets a limit; seven members hitting one provider in the same second meet it
constantly, and all seven retrying at once is how a brief limit becomes a
sustained one.

Retries now: 429, 5xx and transport failures, up to three, **full-jitter**
exponential backoff, `Retry-After` honoured up to 20s. Full jitter rather than
exponential-plus-a-bit for the reason above — seven agents that all wait 1s
arrive together again. Three failures within a minute put the provider on ice
for 30s. 401s and 404s never count toward that: a zone naming a model that does
not exist must not take the other zones down.

Retries happen before the first byte streams, which is the only place they are
safe.

### Fallback zones, and a bug found on the way

A zone can now name another to answer with when its provider will not serve.
Once per turn, never itself.

Adding the column found four copies of `ZONE_COLS`, and they had drifted — the
API's had been missing `is_leader` since that field was added, so
`GET /api/zones` failed to map a row and returned an error. Nothing in the app
reads that route, so nobody had seen it. `query_as` needs every field, which
means a stale copy compiles cleanly and fails at runtime, in whichever path
nobody is watching. One definition now, beside the struct.

### Windowed reads

`read_file` takes `offset`/`limit` and always reports the file's real line
count. When something was left out it names the exact next call, because
"truncated" alone produces either a model that answers from a fragment as
though it were the file, or one that re-reads the same window forever. Long
lines are clipped by character — a byte cut lands mid-codepoint and returns an
edit anchor that cannot match.

### The spend cap ships off

`maxSessionTokens` counts the chat and every sub-agent under it, since the
panel is what spends. Default 0, meaning no limit, and that is a decision
rather than an oversight: against a model on your own machine a long session
costs time, not money, and a default that stopped legitimate local runs would
be the wrong trade for the people this app is for. It exists for a panel
spending someone's budget unattended. Loop detection, on for everyone, is what
catches the runaway shape.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 234 passed, 0 failed (33 new) |
| `npm run check` | clean |
| A real runaway, end to end | **not yet** — needs a live model told to repeat itself |
| Fallback against a dead provider | **not yet** |

---

## 2026-08-17 (0.14.0) — Checks come home, servers start themselves

Three unrelated pieces of ground-clearing before 0.14.1's guardrails.

### The CI job moved onto this machine

Yesterday's entry is about fixing two CI jobs. Today they are off — the fix was
right, the placement was not. The Rust job is ~13 minutes of rustc on a hosted
Windows runner per commit; the same suite against a warm local target directory
is ~40 seconds, and this repo only pushes in order to publish.

`.githooks/pre-commit` runs `npm run check` (typecheck + script tests, ~15s).
`.githooks/pre-push` runs `npm run check:all` (+ build + `cargo test --lib`,
~75s) — the right place to pay, since a push to main with `releaseBuild: true`
*is* a release. `npm run hooks:install` points `core.hooksPath` at them.

ci.yml keeps both jobs, `workflow_dispatch`-only, triggers commented out rather
than deleted.

**What this gives up is exactly what yesterday's entry is about.** Both jobs
failed on v0.13.3 because this working tree differs from a clean runner —
Node 22 here, 20 there; a `dist/` that has been sitting here since the first
build. A hook runs in the same tree that hides those, so it cannot catch that
class at all. Dispatching ci.yml before a release is the mitigation, and it is
a judgement each time rather than a gate. Written down in TEST_STRATEGY.md so
this can be reversed by someone who decides the trade was wrong.

### MCP servers connect at launch

Servers sat at "Disconnected" until Connect was pressed. `Manager::call`
connects lazily, so no tool was ever *unavailable* — what was wrong was
everything around that: npx startup landed inside the first turn that needed
it, and a server broken since the last launch reported itself as a failed step
mid-run instead of a red row in Settings.

`commands::mcp::start_enabled` runs from `setup()`, reads the enabled servers,
and returns. Each connection is its own spawned task — three npx spawns and a
hosted endpoint on a slow link must not queue behind each other, and none of it
may sit in front of the first window paint. Each emits `mcp-status-changed` as
it settles; the Settings tab subscribes instead of reading status once on mount.

The per-server `enabled` switch is the opt-out, so no new setting. Tool
reconciliation came out of `connect_mcp_server` into `sync_tools`, shared by
both paths.

The test worth having: a resync keeps the user's danger level. That code now
runs on every launch, so had it been wrong, every level a user had set would
reset on the first restart after upgrading — a quiet, permanent, one-way loss.

### Mobile, re-scoped

The backlog said "Mobile: Tauri mobile target (iOS/Android)" and left the only
interesting question unanswered: what runs the message. It is a **remote for the
desktop** — same chats and zones on the phone, the desktop runs the turn with
its models, its files, its MCP servers.

Most of it exists. 0.11.0 made the API the whole app, `src/lib/tauri.ts` is a
single seam a remote transport can implement, and the agentic loop already
streams over SSE. What does not exist: a LAN bind (opt-in, its own switch — it
is a different security posture from a loopback socket), pairing by short code
with per-device tokens and a revocable device registry, answering approvals from
the phone (which wants 0.14.2 first), and mDNS discovery. LAN-only by design.

Design in CONNECTIVITY.md part 3. Nothing built.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 201 passed, 0 failed (4 new) |
| `npm run check` | clean, via the pre-commit hook on each commit |
| Launch autostart against real servers | **not yet** — needs a run with a good and a deliberately broken server |

---

## 2026-08-16 (CI) — Both jobs failed on their first real run

The CI workflow I added last session had never executed — it cannot until
something is pushed, which I noted at the time. It ran on the v0.13.3 push and
both jobs failed. Both were defects in the workflow, not in the code, and both
were the same shape: **verified on this machine, which differs from the runner
in exactly the way that mattered.**

### Script tests — `Could not find 'scripts/**/*.test.mjs'`

`node --test` only learned to expand glob patterns in Node **22**. The runner
was pinned to 20, which took the pattern as a literal path. Locally it passes
because this machine runs 22.16.

Fixed by moving CI to Node 22, and **release.yml with it** — a release built on
a different Node major than CI verifies is a gap that only shows up in a
published build. Node 20 is also past end of life.

### Rust tests — `frontendDist "../dist" doesn't exist`

`tauri::generate_context!()` resolves `frontendDist` at *compile* time, so the
library will not build without `../dist` — even though no test in it reads a
frontend asset. It passes locally for the dullest possible reason: `dist/` has
been sitting in this working tree since the first build.

Reproduced properly by moving `dist` aside, which failed with the runner's exact
error, then fixed with a placeholder `dist/index.html` and confirmed green
(192 passed) before restoring the real one.

The placeholder is deliberate over building the real frontend in that job: it
keeps the Rust job independent of the Node one, and building the frontend there
would mean a duplicate `npm ci` on a job already spending 13 minutes in rustc,
to embed files nothing under test reads.

### Merge

`origin/main` had CI's post-v0.13.3 bump to 0.13.4. This branch was already at
0.13.4, so the only conflict was `releaseBuild` — kept `true`, since the intent
to publish is this branch's rather than the bot's. `updater/latest.json` came
across unchanged, still describing v0.13.3 with both signatures intact.

### Lesson worth keeping

Twice now — the replay-only rendering bug, and this — something was reported
working on the strength of a surface that did not exercise the real path. The
cheap habit that would have caught this one: when a check can only run somewhere
else, make the local environment resemble that place before believing it.

---

## 2026-08-16 (0.13.4) — Image-only chats had no title

Reported: a chat opened with just an image stays "New Chat", or shows a blank
row beside a blank icon.

The obvious diagnosis — "the image isn't being sent to the title generator" —
was wrong. `build_title_context` has handled vision since it was written: it
sends the first image at low detail for a vision-capable model, and a
`[image attachment]` stand-in for one that cannot see. Nothing was missing
there.

The actual cause was three separate fallbacks, each assuming text exists:

1. **Auto-title off.** The frontend derives the title from the message's text
   parts, and for an image-only message that is `""` — so it called
   `renameChat(chatId, "")`. That is the blank row exactly.
2. **Auto-title on, model reply rejected.** `clean_title_candidate` is strict
   (and should be); when it rejects, `fallback_title` takes the first message's
   text, which is empty, and returns "New Chat".
3. **The instruction.** It asks for "a noun phrase naming the topic". Ask that
   of a wordless turn and models name the *medium* — "Image Attachment",
   "Uploaded Screenshot". Technically correct, and useless in a list where
   every image chat gets the same one.

Fixed at all three: the frontend names the attachment and never renames to
nothing; `fallback_title` counts images in the stored content; and a wordless
image gets its own instruction telling the model to name what the picture
shows, explicitly not the words "image", "photo", "screenshot" or "attachment".

The fallback titles are deliberately plain — "Image", "3 Images". They stand in
for a model-written title, and a guess dressed up as a description
("Screenshot of a Terminal") would be worse than admitting the app only knows
an image arrived.

5 tests, including the malformed-JSON case, since that content is read back out
of the database. `cargo test --lib`: 197 passed. `tsc --noEmit` clean, build
green.

Bundled into 0.13.4 as asked, alongside the session-log setting.

---

## 2026-08-16 (0.13.4) — The session log becomes opt-in

The PDF export always appended the session log. It is now a setting,
`pdfExportSessionLog`, sitting with the other Chat export controls in
Settings → Appearance, **off by default**.

The reasoning for off: the log is the run as *recorded* rather than as read —
every turn started and finished, every tool run, every approval declined. That
is evidence, and it is what you want for a bug report or an audit. It is not
what you want appended to a document being handed to someone who asked for the
conversation, where a long run means page after page of table.

Scoped to the PDF, as asked. The Markdown export keeps its log section
unconditionally: a markdown file is far more often the machine-readable copy,
and the reason to suppress the log — pages of table in a document a person
reads — does not apply to it. Said so in the setting's own description rather
than leaving it to be discovered.

Existing installs get the default: `loadAppSettings` merges per key over
`DEFAULT_APP_SETTINGS`, so a stored blob without the key picks up `false`.

`npx tsc --noEmit` clean · `npm run build` green · `npm test` 7 passed. Version
0.13.4, `releaseBuild` still true.

---

## 2026-08-16 (backlog) — Study mode

Docs only. Added a study mode to the Post-1.0 backlog, with NotebookLM as the
reference — grounded answering over a project's own sources, plus the artifacts
a reader actually uses: study guide, briefing, FAQ, timeline, mind map,
flashcards, quizzes, audio overview.

The useful part of writing it up was the audit of what already exists. The
corpus (knowledge base with a re-indexing watcher), the citations, the diagram
renderer, TTS and the HTML report renderer are all built, so most of the
artifacts are a skill plus an existing renderer. Two things are genuinely
missing and they are the ones that make it a study tool rather than a chat with
a document:

- **Source-only grounding**, where the refusal is the feature. A study tool that
  quietly fills a gap from the model's own knowledge is worse than none, because
  the gap is invisible exactly where the user is least able to catch it.
  Mechanically it is close to plan mode — a chat state that withholds tools and
  constrains the prompt — which is a shape already built once.
- **Spaced repetition**, which is new state, a scheduler and a UI of its own.

Also corrected COMPETITORS.md, which had dismissed NotebookLM's multimedia as
"out of scope; listed for completeness". Video is fairly out of scope; audio was
undersold — an audio overview is TTS over a corpus we already index, and we
already ship TTS. The larger miss was that the analysis never named the study
tooling at all, which is the thing NotebookLM is actually used for, and the
clearest case where local-first is the product argument rather than a principle:
using NotebookLM means uploading the material, which rules it out for anything
under NDA, unpublished, or personal.

Noted in the entry that this must not be scheduled as one release. The artifacts
are cheap and shippable on their own, and they are the honest test of whether
anyone wants the retention machinery at all.

**Second pass, after seeing NotebookLM's Studio panel.** Its nine generators —
audio overview, slide deck, video overview, mind map, reports, flashcards, quiz,
infographic, data table — are not nine features. Each is a tool that returns
structured data plus a renderer that draws it, which is exactly the
`update_plan` → `PlanBlock` and `render_graph` → `MermaidBlock` pattern already
running in the app. Written up as a table of tool → renderer → what exists, so
the entry sizes them honestly rather than as a wall of new work: the mind map
and the four report types are prompts over renderers we ship today, the slide
deck and infographic are templates over `HtmlReportBlock`, and the audio
overview is a script problem rather than a synthesis one.

Two things fell out of that pass worth recording:

- **The data table converges with 0.16.1**, which already schedules interactive
  tables. Same renderer, different producer — study extracts rows from
  unstructured sources, 0.16.x sorts and filters them. Build once.
- **Video overview** was dismissed in the first pass as a production pipeline.
  That was lazy: it is a slide deck plus an audio overview plus a recorder. If
  the first two land it is a capture step. Still last and still lowest value, but
  no longer refused as a category.

**A "mode surface" is now its own backlog item.** Study mode wants a workspace —
sources on one side, conversation in the middle, generated artifacts collected
somewhere returnable — and so does the code interface. Two modes asking for the
same shell is the signal to build the shell once. That is the roadmap's own
principle applied to itself: components before modes, and a workspace a mode can
furnish is a component. Whichever mode lands first pays for it.

---

## 2026-08-16 (updater) — Correction: the signing secrets were never missing

Docs only, no code.

I recorded "the signing secrets are not in the repo" as the highest-consequence
open item in the 1.0 list. It was wrong, and it was wrong in a way I could have
checked from the tree at the time.

**The evidence is `updater/latest.json`**, which is committed. Every platform
entry for v0.13.0 carries a real 420-character signature — something only a
build holding the private key can produce — and every URL is already the
token-authenticated API asset endpoint, which means `rewrite-updater-manifest.mjs`
is working in production too. The whole CI half of the update path is proven by
an artifact that was sitting in the repository.

What misled me: a local clone genuinely cannot see the secrets, and the compile
prints `MULTIZONE_UPDATER_TOKEN not set — this build cannot check for updates`
on every local build. That warning is about the *local* binary and is expected;
GitHub exposes secrets only to workflows, so a local build produces unsigned
bundles, which is correct for a build that will never be published.

Corrected in RELEASE_PLAN.md (both the 1.0.0 blocker line and the 0.9.12
auto-updater entry), TEST_STRATEGY.md §4, PRE_1.0_PASS.md's "action required"
block, and the earlier worklog entry.

**What is still genuinely unverified** is the receiving half: nobody has watched
an installed build find an update, download it and restart into the new version.
Three releases have shipped, so it needs no special setup — install the previous
one, publish the next, watch it.

The checklist item is now ticked with a command that re-checks it from the tree,
so the next person confirms this in seconds instead of inferring it:

```
node -e "const m=require('./updater/latest.json'); console.log(Object.entries(m.platforms).map(([k,v])=>k+' '+v.signature.length))"
```

---

## 2026-08-16 (0.13.3) — The bug that hid all of it, then the rest

Version 0.13.3, **`releaseBuild` set to `true`** — the next push publishes.

### The bug

The visuals rendered in Replay and nowhere else. The activity rail passes
`hideVisual` on *every* step, and the tab strip read that as "this card already
shows a visual", so it suppressed the family card for every tool in the rail —
and the rail is the whole chat. Replay bypasses it, which is exactly why it was
the one place that worked.

`hideVisual` only ever meant "the lifted visual is on screen elsewhere", and
lifting only applies to the `existing` family (plans, diagrams, plots, saved
files) — which `ToolVisual` returns nothing for anyway. The flag had no business
in that condition. Removed, and the landing tab is now unambiguously Visual
wherever one exists.

Worth recording as a lesson: the feature typechecked, built, and was verified in
the one surface that didn't exercise the real code path.

### Built (0.13.3)

- **Web and page cards.** `smart_search` gets the **engine strip** — which
  engines contributed, which failed. The tool has always returned this and
  nobody could see it, so a result merged from six engines looked identical to
  one from the single engine that happened to answer. `smart_fetch` and
  `smart_crawl` render as page cards with word counts, per-page errors and the
  crawl's shape.
- **HTTP.** Method, URL, status pill — 2xx green, 4xx/5xx red, 3xx amber,
  because a redirect that wasn't followed is a fact rather than a failure —
  headers folded, body shaped rather than escaped. `app_control` shares the
  family since it speaks the same shape against the app's own API.
- **Memory, skills, state.** Scope chips, file chips, and one-line before/after.
  `get_current_datetime` renders with *no card at all*: a bordered panel around
  "it is Tuesday" makes the transcript worse.
- **Export fidelity.** A file write exports as a real `+/−` diff and a shell
  tool as command / output / exit code, both tail-anchored like the screen.
  Sub-agent transcripts already nest under the spawning turn, so an agent card
  there would have duplicated what the export does better — left alone
  deliberately.
- **Family icons on step cards.** A run of twenty steps was a column of
  identical wrenches, and the strip is usually read collapsed.

0.13.x is now complete: 14 families, every built-in tool mapped, MCP tools on
the shaped fallback, and the raw call one click away throughout.

### Verified

`npx tsc --noEmit` clean · `npm run build` green · `npm test` 7 passed.

### Not verified

The new families have not been seen in the shell. The two worth doing first are
in TEST_CHECKLIST §11d: the engine strip with an engine actually blocked, and a
PDF export of a turn that both edited a file and ran a command.

---

## 2026-08-16 (0.13.2) — A Multizone run you can read

Version 0.13.2. 0.13.1's remaining item closed and 0.13.2 built.

### Built

**Agent cards (family 9).** The leader's step list was the least legible part of
the app: a spawn rendered as a JSON object whose most useful field — the
sub-agent's entire answer — was one escaped string. Now: zone name, the task as
prose, a status pill, and **Transcript** expanding in place.

`SubchatTranscript` is exported from `StackTrace.tsx` and reused rather than
reimplemented, so the step and the tracer show the same leader↔sub-agent
exchange and cannot drift. A background spawn reads as still working and names
`collect_subagents` as the way to pick it up, which is the thing a leader
forgets to do.

**The team board (family 10).** The differentiator nothing else surveyed has,
and until now completely invisible. Claims render as file chips with the stated
intent, releases struck through, notes tinted by kind, and `team_status` as the
board itself. Agents are tinted by a hash of their name, so the same agent is
the same colour in the claims list and in the notes feed — that consistency is
what makes a board scannable rather than something read line by line.

**One error look, where the backend earned it.** A write refused because
another agent holds the file carries `error_kind: "claimed"` plus the holder,
their intent and the hold duration. That is the exact moment the teamwork layer
exists for and it was arriving as a red string; it now renders as a board card.

Generic errors are deliberately still their own text on the Output tab. A card
repeating the same string adds nothing, and "every error gets a card" would
have been the kind of consistency that costs more than it returns.

**PDF page facts** (0.13.1's last open item). `read_file` already reported
`page_count` and `pages_read`; a PDF read is a *selection*, so which pages came
back leads the card.

### Verified

`npx tsc --noEmit` clean · `npm run build` green · `npm test` 7 passed.
Checked by hand that `StackTrace` imports nothing from the visuals, so the new
`AgentVisual → StackTrace` edge is not an import cycle.

### Not verified

Nothing in 0.13.2 has run in the shell. New checks are in TEST_CHECKLIST §11d —
the refused-write one needs two agents in one session (have one claim a file,
then have the other write it), which is also the least likely thing to be
exercised by accident.

---

## 2026-08-16 (0.13.1) — Families 2–4, and replay gets the visuals too

### Confirmed working in the app

Both 0.13.0 runtime checks passed, ticked in TEST_CHECKLIST §11d:

- An MCP tool result renders shaped rather than raw JSON.
- A long `run_command` output tail-anchors and stays inside its own scroll.

### Built

**Replay renders the same visuals as the transcript.** This was the ordering
mistake worth fixing early: replay is opened precisely when something went
wrong, so showing a worse view of a tool call there than in the chat was
backwards. The family dispatch moved out of `StepBlock` into `ToolVisual.tsx`
and both call it. Raw output stays below the visual under its own label, and a
tool returning prose rather than JSON behaves exactly as before.

**Family 2 — file card.** `read_file` shows path, size, line count, extension
and the first 15 lines *as text*; previously it was the file's own content
escaped inside a JSON string, which is the worst possible way to look at a file.
Paths are clickable and reveal in the OS file manager. Move and copy read
`from → to`; a delete shows the path struck through.

**Family 3 — tree.** `list_directory` returns a nested object (folder → children,
file → extension) that is compact to send and unreadable to look at; it now
draws as an indented tree with counts, and the backend's `…` depth marker reads
as an ellipsis rather than as a file called "…". `find_files` groups its flat
list by folder. Truncation is stated explicitly — a listing that silently
stopped at the limit is how someone concludes a file isn't there.

**Family 4 — match list.** Hits grouped by file with per-file counts and the
term highlighted. The highlight matches literally rather than compiling the
query: `search_file_text` takes a regex by default, and a highlight that threw
on the user's own pattern would take the whole card down with it.
Knowledge-base passages carry their score and source document.

One design point worth recording: `hasToolVisual` promises the tab strip that a
card exists, so the family components must never render nothing. Their
degenerate cases (a write with no path, an image read that came back as content
parts) fall back to the shaped view rather than leaving an empty pane behind a
tab the reader was invited to click.

### Verified

`npx tsc --noEmit` clean · `npm run build` green · `npm test` 7 passed.

### Not verified

The new families and the replay integration have not been seen in the shell —
new checks are in TEST_CHECKLIST §11d, including replay on a subchat, whose
messages were never opened in the transcript.

---

## 2026-08-16 (later) — 0.13.0 built, and the edit primitive fixed

Version bumped to **0.13.0** across `package.json`, `Cargo.toml` and
`tauri.conf.json`.

**`releaseBuild` was set to `false`.** It had been left `true` by commit
`47c7870` ("marked for release"), which was never pushed — so with the bump, the
next push to main would have published this UI as a release without it ever
having run in the Tauri shell. Flip it back when you actually want to ship.

### Built

**0.14.0's edit fix, landed early** (`tools/filesystem.rs`). 0.13.0's diff
visual is only honest if the edit it draws is the edit that happened, so this
came first.

- Ambiguity is refused with the count, or applied to all with `replace_all`.
  Previously `replacen(.., 1)` edited the first occurrence and reported success.
- An empty `old_text` — which passed `contains` and inserted at offset zero — and
  a no-op edit are both refused.
- A failed exact match retries line-wise ignoring indentation and trailing
  whitespace, re-indenting the replacement onto the file's own indentation.
  Ambiguous tolerant matches are refused too.
- A syntax check reverts the write when the file breaks, reported only as a
  *regression* (parsed before, doesn't after) so the checker's own blind spots
  cancel out. JSON is really parsed; C-like files get a bracket scan that
  understands strings and comments.
- `resolve_edit` is shared with `review::proposal`, so the approval diff and the
  applied edit cannot drift apart.

15 new tests. One of them found a real bug in the bracket scanner: a file ending
inside a `//` comment was treated as unterminated.

**0.13.0 tool visuals.** Family map over all built-in tools, Visual/Input/Output
tabs, shaped fallback, `DiffView` finally called from the step card, and the
terminal family pulled forward from 0.13.1. Errored steps open on Input.

**Testing infrastructure**, from TEST_STRATEGY.md's recommended order:

- `.github/workflows/ci.yml` — build, `npm test`, `cargo test --lib` on every
  push and PR. Nothing ran between releases before this.
- The updater manifest rewrite is now a pure function with 7 fixture tests,
  including the percent-encoded-filename case that would publish a manifest with
  unrewritten URLs and silently stop every install updating.

### Verified

| Check | Result |
| --- | --- |
| `cargo test --lib` | 192 passed, 0 failed |
| `npx tsc --noEmit` | clean |
| `npm run build` | green |
| `npm test` | 7 passed |
| `cargo build --lib` | clean at 0.13.0 |

### Not verified

- **Nothing has run in the Tauri shell.** Every visual is typechecked and built,
  not seen. Runtime checks are in TEST_CHECKLIST.md §11d.
- The CI workflow has never executed — it cannot until something is pushed.
- The edit rules are covered by unit tests; the *approval prompt* showing the
  same diff has not been exercised end to end in the app.

### Still open from the same releases

Windowed `read_file` (0.14.0), families 2/3/4 and 6–13 (0.13.1–0.13.3), and the
mock streaming provider — the one item on the test strategy with the highest
value per hour, and the one that closes "no dropped tokens" for good.

---

## 2026-08-16 — Comparison pass, tool visuals spec, 1.0 test strategy

Docs only. No source changed, nothing to runtime-test.

### What was done

**[BORROWABLES.md](BORROWABLES.md) — new.** A mechanism-level comparison against
roughly twenty open-source agents and chat clients (aider, SWE-agent,
mini-swe-agent, OpenHands, Cline, Roo Code, opencode, Goose, LiteLLM, LibreChat,
LobeChat, Open WebUI, Cherry Studio, CrewAI, AutoGen, SWE-bench and others).
Distinct from COMPETITORS.md, which sizes the market — this one lists specific
mechanisms to implement.

Our own Rust and React were read before the comparison, which changed the
result: six things such a pass would normally surface are already built
(checkpoints with redo, review-before-apply with hunk narrowing, compaction,
plan mode, teamwork locks, cache-aware token accounting) and are recorded as
struck so the next pass does not rediscover them.

Fourteen real gaps found. Every "ours today" claim cites the file it was checked
against. The three sharpest:

- `edit_file` uses `replacen(.., 1)` — when `old_text` appears twice it edits the
  first occurrence and reports success. A wrong edit that claims to have worked.
  [tools/filesystem.rs:1490](../src-tauri/src/tools/filesystem.rs)
- No 429 path anywhere in `llm/client.rs`. A rate limit mid-run kills whichever
  sub-agent hit it, and a seven-member panel meets limits long before one chat.
- Nothing detects a stuck agent. A background sub-agent can repeat a failing
  call until the task budget is gone, and nobody is watching it.

**[TOOL_VISUALS.md](TOOL_VISUALS.md) — new.** `renderToolOutput` handles 5 of 52
tools; the other 47 render as escaped JSON. Spec resolves them into 14 visual
families with a Visual/Input/Output tab strip, so the raw call stays available
rather than being the only thing on offer, plus a shaped fallback so MCP tools
never drop to raw JSON either.

Notable: `DiffView` already exists — built for 0.10.2's approval prompt and
review queue — and the step card has never called it. The file-edit visual is
wiring, not building.

**Scheduling.** [ROADMAP.md](ROADMAP.md) and [RELEASE_PLAN.md](RELEASE_PLAN.md)
gained three pre-1.0 releases:

| Release | Theme |
| --- | --- |
| 0.13.x | Tool visuals — dispatch and fallback, then file/shell tools, then sub-agents and the team board, then the rest and export |
| 0.14.x | The agent floor — edit reliability, loop detection and backoff, per-category approval, `AGENTS.md` and repo map, hybrid retrieval, cost in currency, eval harness |
| 0.15.x | Smaller lifts — chat search, command palette, fork scope, MCP resources/prompts, saved runs, quick assistant |

**[TEST_STRATEGY.md](TEST_STRATEGY.md) — new.** How each open 1.0.0 item can
actually be closed. Three of the six cannot be closed by a manual pass at all.

Ground state recorded while writing it: 37 Rust files carry tests and **CI never
runs them**; there is no frontend test runner; the only workflow fires on
publish, so nothing is verified between releases.

The load-bearing ideas: a mock OpenAI-compatible provider streaming a *known*
token sequence turns "no dropped tokens" from an unfalsifiable claim into a
named-index diff, and needs no provider, key or network — so it also runs in CI.
The updater can be verified end to end locally with a throwaway keypair and two
builds served from `python -m http.server`, without touching the release
pipeline where a build is a publish. Uninstall is a snapshot diff on a VM.

Four new items were added to the 1.0.0 list, led by what was then believed to be
the highest-consequence one: the `TAURI_SIGNING_PRIVATE_KEY` secrets being
absent. **That was wrong — see the correction on 2026-08-16 (updater).**

### Decisions taken

- macOS and Linux installers are a **distribution project, not a test task**.
  Options are laid out in TEST_STRATEGY.md §3; 1.0's scope depends on which is
  chosen and the choice has not been made.
- The edit-engine work in the backlog is not a prerequisite for the code
  interface. The cheap 80% — ambiguity refusal, whitespace tolerance, syntax
  check — is scheduled at 0.14.0 because it helps every zone immediately.
- `Ctrl/Cmd+K` is already bound to composer focus; a command palette would need
  a rebind. Noted in the 0.15.x item rather than silently assumed.

### Not done

- No source changed. Everything above is a plan; none of it is implemented.
- The tool-visual families are specified, not built. Open questions on export
  fidelity per family and on the activity rail's icons are recorded at the
  bottom of TOOL_VISUALS.md rather than guessed at.
- External claims were read from project documentation in August 2026 and not
  from the source of each project. Versions move — confirm before implementing
  against a specific mechanism.
