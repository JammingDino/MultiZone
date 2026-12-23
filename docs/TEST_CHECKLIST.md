# Pre-release Test Checklist — MultiZone

The manual pass run before flipping `releaseBuild` to `true`. Grouped by area, in
roughly the order a person would actually exercise the app.

**How to use it.** Copy the file (or the relevant sections) into the release PR
and tick as you go. A box is only ticked when the behaviour was *observed*, not
when the code looks right — most of what has broken here compiled cleanly first.
Anything that fails gets an entry in [RELEASE_PLAN.md](RELEASE_PLAN.md) rather
than a note in the margin.

**Scope markers**
- 🔁 **Regression** — a bug that has actually happened. Never skip these.
- ⚙️ **Setup-dependent** — needs a provider, key, or model that not every machine has.
- 🖥️ **Fresh-install only** — meaningless on a dev machine with existing data.

---

## 0. Build & release plumbing

- [ ] `npm run build` completes with no TypeScript errors
- [ ] `cargo test --lib` passes
- [ ] `cargo build --release` completes
- [ ] Version matches across `package.json`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`
- [ ] 🔁 Version is *ahead* of the newest git tag (v0.9.9 shipped while the stamps still read 0.9.9)
- [ ] `releaseBuild` is `true` only in the commit intended to publish
- [ ] Android: `node scripts/sync-android-icons.mjs --check` passes (CI runs it too, and a
      failure there is a release with the template robot on it)
- [ ] 🔁 The released APK is *signed*. Gradle emits `app-universal-release-unsigned.apk`
      alongside the signed one whenever the keystore is missing, and both match
      `*-release*.apk` — the upload step excludes `unsigned` for that reason. An unsigned
      APK looks like a successful release until somebody tries to install it
- [ ] The APK is about 60 MB (185 MB up to 0.23.11), and installs over the version already on a phone

## 1. First run 🖥️

Test on a machine (or VM/fresh user profile) that has never run MultiZone.

- [ ] Installer completes without a SmartScreen dead-end (note what warning appears)
- [ ] App launches without a terminal
- [ ] Curated zones pre-install; the zone library shows curated + team sections
- [ ] Built-in skills seed, including `about-this-app`
- [ ] Default file directory resolves to the OS Downloads folder
- [ ] With no provider configured, the app explains what to do rather than erroring
- [ ] Adding one provider is enough to send a first message

## 2. Chat basics

- [ ] Send a message, get a streamed answer
- [ ] Stop mid-stream — generation actually halts
- [ ] Regenerate produces a fresh answer over the whole conversation
- [ ] Edit a user message; edit an assistant message; both persist across reload
- [ ] Copy-as-markdown yields source, not rendered HTML
- [ ] Branch from a message — history up to that point is copied
- [ ] Branch from a *side by side* answer, not just the first zone's
- [ ] Auto-title fires while the answer streams and produces a noun phrase
- [ ] 🔁 **Chat crossover**: two chats each with ≥1 answer, neither streaming — switch A→B→A repeatedly. Each chat shows *its own* answer text every time. (Was: B rendered A's answer; the prompt updated but the body did not.)
- [ ] 🔁 Switching chats does not carry over scroll position, expanded step rails, or an open edit box
- [ ] Long model names truncate in the top bar instead of pushing it around

## 3. Zones, projects, tags

- [ ] Create / edit / delete a zone; save closes the editor
- [ ] Install a zone from the library; install a whole team in one action
- [ ] An installed curated zone that has drifted shows the amber **Update** badge, and updating keeps its id/name/provider/model
- [ ] Export a zone to JSON and re-import it
- [ ] Create a project, assign a directory, move a chat into it
- [ ] Project context injects when enabled and is visible in the header disclosure
- [ ] Tags: create, assign, filter the sidebar by one, toggle a tag's context independently

## 4. Tools

- [ ] Tool list in the zone editor is grouped by category; master and per-category toggles work
- [ ] Approval prompt appears for a dangerous tool and both Approve and Deny are honoured
- [ ] File tools: read, create, edit, move, copy, delete (delete prompts), create folder
- [ ] `glob` and `grep` (once `find_files` and `search_file_text`) return correct paths and line numbers
- [ ] 🔁 **Search consolidation**: the zone editor's Web category lists *only* `smart_search`, `smart_fetch`, `smart_crawl`, `http_request` — no "legacy" search entry, no separate "Read a web page"
- [ ] 🔁 A zone saved before the change (one whose `tools_enabled` still contains `web_search` or `extract`) still has working search and page-reading after upgrade
- [ ] 🔁 Settings → Search shows no provider dropdown, endpoint, or API key field
- [ ] `smart_search` returns results; blocking one engine does not produce a false empty
- [ ] `smart_fetch` reads an HTML page and a PDF; a JS-only page reports *why* rather than returning blank
- [ ] Terminals: start a long-running process, write to it, read incrementally, stop it — and confirm what it *spawned* also dies
- [ ] `update_plan` renders as a checklist; only the newest plan of a run is lifted out of the rail

## 5. Knowledge (RAG) ⚙️

Needs an embedding provider (OpenAI, or Ollama serving `nomic-embed-text`).

- [ ] Index a project directory; document list shows chunk counts
- [ ] Auto re-index picks up an edited file
- [ ] 🔁 **The model actually reaches for it**: in a chat with knowledge enabled, ask a conceptual question the indexed docs answer ("what did we decide about X"). It calls `search_local_files` rather than `list_directory` + `read_file`. (Was: the tool was offered with no prompt-level mention, so it went unused.)
- [ ] The system prompt carries a `# Knowledge` block — check the context meter shows a "Knowledge index" row
- [ ] An exact-string question routes to `grep` instead
- [ ] Retrieved passages produce inline `[n]` markers and a Sources list

## 6. Multizone / sub-agents

- [ ] Start a session with a leader and ≥2 sub-agents
- [ ] Leader fans out in one message (sub-agents run concurrently, not queued)
- [ ] Stack trace renders the call tree; expanding a node loads that transcript
- [ ] Stack trace survives a reload
- [ ] A subchat is enterable and accepts a message directly
- [ ] Cancelling the parent cancels the background sub-agents
- [ ] 🔁 **Sub-agent approval reaches the user**: give a sub-agent a tool needing approval, stay in the leader chat. An amber banner names the waiting chat with a Review button, and the sidebar row shows the shield marker. (Was: invisible until it timed out and auto-denied ~5 min later.)
- [ ] Teamwork: two sub-agents edit one file — far apart lands rebased, the same lines come back as a conflict with the other's diff

## 7. Voice ⚙️

- [ ] Dictation: push-to-talk and toggle modes both commit a transcript
- [ ] Read-aloud plays, pauses, resumes, stops
- [ ] Hands-free mode loops; speaking interrupts playback (barge-in)

## 8. Export & data

- [ ] Markdown export: frontmatter correct, sub-agent conversations nested
- [ ] PDF export: theme matches, one continuous page, tool calls and diagrams present
- [ ] Markdown mirror on: a chat writes a `.md`; an edit to that file while the app is open flows back; one made while it was closed is kept beside it as `… (your edit …).md` when the chat is next written
- [ ] Settings export → import on a second profile reproduces zones, skills, MCP servers
- [ ] Database stats load; **Compact the database** (or `POST /api/data/vacuum`) reports the size before and after, and is refused while a chat is working

## 9. Updates 🖥️

Needs two builds: install version N, then publish N+1.

- [ ] Settings → Data → Updates shows the running version
- [ ] "Check for updates" reports up-to-date when it is
- [ ] With a newer release published, the update is detected and its notes shown
- [ ] Download shows progress and completes
- [ ] Restart lands on the new version
- [x] 🔁 The published release actually contains a **signed** `latest.json` — missing signing secrets produce installers but no manifest, and the failure is silent and only visible to already-installed users. *Verified from the tree rather than by eye: `updater/latest.json` carries a real signature per platform for v0.13.0. Re-check by running `node -e "const m=require('./updater/latest.json'); console.log(Object.entries(m.platforms).map(([k,v])=>k+' '+v.signature.length))"` — a zero-length or absent signature means the secrets stopped being read.*
- [ ] Settings, chats, zones, and skills all survive the update

## 10. Uninstall 🖥️

- [ ] Uninstaller removes the program directory
- [ ] No orphaned registry entries under the app identifier
- [ ] User data left behind is documented (it is deliberately kept — confirm *where*)

## 11. Cross-platform

- [ ] Windows 11 — full pass
- [ ] macOS — launch, send a message, use file tools
- [ ] Linux (AppImage) — launch, send a message, use file tools

## 11b. Planning & task control (0.12.x)

- [ ] Asking for a plan in prose ("plan this first") puts the chat into plan mode — there is no button, and no "Plan first" entry in the new-chat menu
- [ ] While plan mode is on the composer shows the indicator, and it is not clickable
- [ ] In plan mode, a request that would write refuses to write: the model reads and asks instead, and the tool list it is offered contains no mutating tool
- [ ] A model asked to do something large calls `enter_plan_mode` itself, and says why
- [ ] `exit_plan_mode` ends the turn and shows the plan card — the model does not also ask "is this plan ok?" in prose
- [ ] The plan card reorders, edits, strikes and adds steps; "Approve my version" runs the edited steps and the model does not reinstate what was removed
- [ ] "Comment" leaves the plan waiting and focuses the composer; the next message revises the plan. "Discard plan" asks in place, then declines the plan and leaves plan mode
- [ ] The approved plan renders as a live checklist and ticks off as the turn works
- [ ] A step that fails is marked with its reason and the run continues or stops deliberately — not silently
- [ ] Striking a step mid-run is honoured at the model's next step
- [ ] "Stop after this step" finishes the step in flight and reports, rather than cancelling it
- [ ] Closing and reopening the chat still shows the plan and its state
- [ ] In a Multizone run, the leader's plan and each sub-agent's render in one tree
- [ ] Replay shows the turn's tool calls, any declined approval, any failure, and the plan decisions, in order
- [ ] Exported Markdown and PDF both carry the Session log

## 11c. Chat window & launch (0.12.3)

- [ ] Replay interleaves the transcript with the log: the question asked, each answer, thinking markers, and every tool call's **output** — in the order they happened, with the time since the start on each row (the clock time is in the Timing tab)
- [ ] Selecting a tool row shows its output as text and its arguments as JSON; a failed tool reads as failed
- [ ] A very long tool output is clamped with a note rather than freezing the pane
- [ ] Replay on a subchat (whose messages were never opened) is complete — the transcript is fetched, not read from the store
- [ ] Kind filter chips cover the new kinds and filtering still steps/plays correctly
- [ ] 🔁 **Every dropdown opens over the transcript and is clickable** — the zone picker and the pane menu in the chat's tab bar, the menus in Workspace → Chat (project, tags, zones, Export), and the composer's message-options popover. (0.12.3's entrance animations filled `forwards`, which kept a stacking context alive on the un-positioned header and put all of them *under* the message thread, unclickable. Fill mode is `backwards` for this reason — do not "tidy" it to `both`)
- [ ] One header row (34c2841): the conversation indicator, context meter and zone control sit at the end of the pane's tab bar at the same glyph size; Rename, View replay session and Workspace are in the pane menu; project, tags, zones and Export are in Workspace → Chat
- [ ] The spend chip is a legible dollar sign; hovering explains the figure is billed *tokens*, not currency 🔁
- [ ] The zone control shows the zone name only; the model id is on its tooltip and on every menu row
- [ ] No project/tag bar or header chip (gone with the header in 34c2841): the project (with its colour) and tags are set in Workspace → Chat
- [ ] Opening the first chat animates rather than cuts; returning to the landing view animates too
- [ ] With the OS set to reduce motion, every one of those animations is off; the start-up animation is then the still mark, whichever is picked
- [ ] 🖥️ **Launch in light mode shows no dark flash**, and no panel changes colour after the window appears
- [ ] 🔁 **Interface font size is correct on the first frame** — set it to 22px, restart, and confirm without opening Settings → Appearance (this used to appear to need that visit)
- [ ] A custom font is the first text drawn, not Inter replaced by it a beat later
- [ ] 🔁 **Opening Settings → Appearance changes nothing on screen.** Compare the section headers before and after: the app used to run on Segoe UI until that tab's preset previews happened to pull Inter down, and every glyph in the app then changed
- [ ] The landing greeting varies between visits and suits the hour — check the small hours, the morning and late evening
- [ ] 🖥️ **Touch/stylus: the window drags by its title bar**, follows the contact without lag, and a maximized window restores and then follows. Double-tap still maximizes/restores, a tap does not leave the bar stuck, and mouse dragging is unchanged
- [ ] 🖥️ 🔁 **Opening the app never shows a window of plain colour**: with a start-up animation the window comes with its first frame, with None it comes with the app in it; maximised too, and the extra windows of a second screen
- [ ] Each start-up animation (Settings → Appearance) plays on the theme's own background in the accent colour and ends on the same M as the app fades in; a click, tap or keypress skips it immediately
- [ ] It does not reappear when the window is reloaded mid-session, and never appears twice
- [ ] ⚙️ Clearing the webview's localStorage (or a fresh install) launches on the defaults with no stale palette or size

## 11d. Tool visuals & editing (0.13.0)

Everything here typechecks and builds; none of it has been seen in the Tauri
shell. The edit-resolution rules underneath are covered by `cargo test --lib`,
so what needs eyes is the rendering and the approval path.

- [ ] Expanding any tool step shows a **Visual · Input · Output** tab strip. Input still holds the exact arguments and Output the exact result string — both unedited
- [x] A tool with no family (**any MCP tool**) renders shaped — a table for a list of like objects, a folding key/value list otherwise — and never as escaped JSON ⚙️ *(verified 0.13.1)*
- [ ] A tool result carrying JSON *inside a string field* is shaped too, not shown escaped
- [ ] `create_file` shows the new file as an addition; `edit_file` shows a real diff with unchanged surrounding lines as context
- [ ] `run_command` shows the command, its output, and a green/red **exit** pill. stderr is tinted differently from stdout
- [x] A command printing thousands of lines keeps the last 200, says so, and scrolls inside its own box without pushing the turn off screen *(verified 0.13.1)*
- [ ] An **errored** tool opens on Input, and shows no visual card duplicating the error
- [ ] Plans, diagrams, plots and saved files render exactly as before, above the tabs, with no second copy inside them
- [ ] In compact mode the lifted visual still appears once, not twice

**Replay (0.13.1)**

- [ ] Opening a tool row in **Replay** shows the same visual the transcript does — a diff for an edit, a console for a command, a tree for a listing
- [ ] The raw output is still there below it, under an "Output" label
- [ ] A tool whose result is prose rather than JSON still shows its output, with no empty visual above it
- [ ] Replay on a subchat renders visuals too (its messages were never opened in the transcript)

**Image-only chat titles (0.13.4)**

- [ ] 🔁 Send **an image with no text** as the first message. The chat gets a title naming what is in the picture — not a blank row, not "New Chat", not "Image Attachment" ⚙️ *(needs a vision-capable model)*
- [ ] The same with **auto-title off** (Settings → Chat): the chat reads "Image", or "3 Images" for several — never an empty row
- [ ] The same against a **non-vision** model: a title still appears rather than a blank
- [ ] A message with both an image and text still titles from the text

**Session log in the PDF (0.13.4)**

- [ ] Settings → Appearance → Chat export carries **Append the session log**, and it is **off** on a fresh install and on an existing one that has never seen it
- [ ] With it off, a PDF export ends at the conversation — no "Session log" table
- [ ] With it on, the log is appended, timed from the first event
- [ ] The Markdown export still carries its own log section either way — the setting is PDF-only

**The rest of the families, and export (0.13.3)**

- [ ] 🔁 **Visuals appear in the chat itself, not only in Replay.** Expand a tool step in a normal conversation — the Visual tab is there and is the one it lands on. (The activity rail's `hideVisual` flag used to suppress every family card, and the rail is the whole chat)
- [ ] A `smart_search` step shows the engine strip; an engine that was blocked or rate-limited shows as failed rather than being silently absent ⚙️
- [ ] `smart_fetch` shows the page title, domain and word count; `smart_crawl` shows one row per page and reports pages read vs errored
- [ ] `http_request` shows a status pill — green 2xx, red 4xx/5xx — with headers folded and the body shaped, not escaped
- [ ] Memory shows its scope; a skill shows its files; `change_zone` and `tag_chat` read as one line
- [ ] `get_current_datetime` renders as a plain line with no card around it
- [ ] Step icons differ by family — a collapsed run is not a column of identical wrenches
- [ ] **PDF export** of a turn that edited a file and ran a command carries the `+/−` diff and the console with its exit code
- [ ] Markdown export of the same turn is unchanged in structure (no stray HTML)

**Multizone legibility (0.13.2)**

- [ ] A `spawn_subagent` step shows the zone, the task, a status pill and the reply — not a JSON object with the answer as one escaped string
- [ ] **Transcript** expands inside that step and shows the same leader↔sub-agent exchange the stack tracer does
- [ ] A `background: true` spawn reads as still running and names `collect_subagents` as the way to pick it up; `collect_subagents` then shows one card per agent
- [ ] `team_status` renders as a board — agents, recent edits, notes — and the same agent is the same colour in the edits list and the notes feed
- [ ] 🔁 **An edit refused as a conflict** renders as an "Edit conflict" card naming who changed the file, with their change as a diff, not as a red error string. A multi-file edit draws one diff per file; a rebased edit says "Applied on top of …'s change".
- [ ] An ordinary single-zone chat shows none of the teamwork UI

**Editing (0.14.0 rules, landed early)**

- [ ] 🔁 An `edit_file` whose `old_text` appears **twice** is refused with the count — it must not silently edit the first one
- [ ] The same call with `replace_all: true` changes every occurrence
- [ ] An anchor with a stray trailing space, or quoted without its leading indentation, still applies — and the replacement lands at the file's own indentation, not the model's
- [ ] An edit that breaks a `.json` or `.rs` file's syntax is **reverted on disk** and reported as reverted
- [ ] An edit that *repairs* an already-broken file is allowed through
- [ ] 🔁 The approval prompt's diff matches what actually lands, including for a whitespace-tolerant match (preview and execution now share `resolve_edit` — if these ever disagree, that sharing has been broken)
- [ ] Review mode: staging, narrowing to some hunks, and applying still work against the shared resolver

## 11e. Unattended runs (0.18.0)

Typechecks, builds and passes `cargo test --lib` (next-run arithmetic, the rolling
cut, smart-compaction rules); none of it has been seen in the Tauri shell.

**Tray and Stop**

- [ ] The close button hides the window; the tray icon brings it back; the tray menu's Quit quits
- [ ] A turn started before closing is still streaming, and finished, when the window comes back
- [ ] Launching the app again while it is in the tray shows the running window — no second window, no second tray icon
- [ ] With *Close to the tray* off, the close button quits
- [ ] 🔁 Stop during a long prefill (a local model, a big prompt) releases the composer immediately; a message sent straight after runs once the old turn has let go
- [ ] Stop while the provider is retrying, and while Smart routing is choosing a zone, both release at once
- [ ] Something queued *before* pressing Stop is dropped; something sent *after* it is delivered

**Compaction and rolling context**

- [ ] The compact button → *Smart compact* moves the context meter down, with the transcript unchanged on screen
- [ ] *Summarize* still works from the same popover
- [ ] After a smart compaction the next turn's request (Replay → a tool call's input) shows trimmed output and hidden inputs for old calls only
- [ ] Set a chat's rolling context to ~8k and run a long tool-heavy task: old messages drop out, the model calls `mark_important`, and the notes appear in the popover
- [ ] 🔁 A rolling chat never fails with "tool must follow tool_calls" — the cut never splits a call from its result
- [ ] The task you sent survives even after everything around it is forgotten

**Dictation on this computer**

- [ ] Settings → Dictation → *Download and use* with Base (English): progress shows, then *In use for dictation*
- [ ] The mic button transcribes with no provider configured anywhere, and no console window flashes up
- [ ] Live partials appear while speaking, and the first dictation after launch starts only one `whisper-server` (Task Manager)
- [ ] Cancel mid-download leaves no half file; a second attempt succeeds
- [ ] After ten idle minutes `whisper-server` is gone; the next dictation starts it again
- [ ] Quitting from the tray leaves no `whisper-server` running
- [ ] Deleting the model in use turns local dictation off rather than leaving it broken
- [ ] ⚙️ With an NVIDIA GPU: *Use the GPU* appears naming the card; the download finishes; the section says *Running now on the GPU* after a dictation
- [ ] ⚙️ Turning *Use the GPU* off: the next dictation says *Running now on the CPU*, with no new download
- [ ] Without an NVIDIA GPU the toggle is not shown at all

**Scheduled runs**

- [ ] Settings → Schedules: a once-run two minutes out fires, creates a titled chat, and shows *Last ran*
- [ ] A daily run shows the right *next* time, and editing its time moves it
- [ ] *Add to an existing chat* while that chat is busy queues the prompt behind the running turn
- [ ] *Report on a chat* hands the run that chat's latest conversation (ask it what the other chat is doing)
- [ ] An agent's `schedule_run` asks for approval, then the run appears in Settings → Schedules
- [ ] Fires with the window hidden in the tray
- [ ] A run due while the app was closed fires once at the next start

## 11f. Folders handed to a chat (0.19.3) 🖥️

- [x] Drop a folder on an open chat: it appears on the *Access* strip and under Files → *Granted*; the next turn can `read` inside it
- [x] Drop a file: it still attaches, and is not granted
- [x] Drop a file and a folder together: the file attaches, the folder is granted
- [x] The zone-library drop and dropping a settings export still work
- [x] Paste `"C:\…\something.pdf"` (Explorer → *Copy as path*): the text stays, a *Give access* chip appears, clicking it grants
- [x] *Add folder…* grants through the picker
- [x] ✕ on the Access strip (or Revoke under Files) and the next turn is refused
- [x] A sub-agent of a chat with a grant can read it; its Files panel shows the grant locked
- [x] Home screen: drop a folder, send — the first turn already reaches it
- [x] Home screen: a folder inside an existing project shows *→ in Project*, and the chat lands in that project
- [x] A folder that looks like a repo offers *Make it a project*; doing it moves the chat in and drops the grant
- [x] `multizone.exe D:\some\folder` with the app closed, then again with it in the tray: a new chat on it each time
- [x] `multizone.exe` with no argument behaves exactly as before
- [x] Right-click a folder → *Show more options* → *Open in MultiZone*; same on a folder's background
- [ ] Explorer address bar: `multizone .` — record whether it opened the folder on screen
- [x] After uninstall, none of `App Paths\multizone.exe`, `Directory\shell\MultiZone`, `Directory\Background\shell\MultiZone` remain under HKCU

## 12. Performance

- [ ] Cold start time recorded: ______
- [ ] Time to first token recorded: ______
- [ ] A 500+ message chat scrolls without stutter *(known gap: no virtualization yet)*
- [ ] A long sustained stream drops no tokens
- [ ] Memory footprint after an hour of use is stable

---

## Sign-off

| | |
| --- | --- |
| Version | |
| Date | |
| Tester | |
| Platforms covered | |
| Known issues accepted | |
