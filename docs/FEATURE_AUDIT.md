# Feature audit — 0.23.2

Each feature was watched working, not read in the code, and then given one of these grades: **Works well**, **Works, rough** (what is rough is in the note), **Broken**, **Missing**, or **Not checkable here** (the note says why). Small faults were fixed on the spot, and each fix is listed against its row. Bigger ones went to RELEASE_PLAN.md under "0.23.2 — Feature audit findings".

## Audit B (2026-12-02/03)

**Scope:** TEST_CHECKLIST §5, §8, §11c, §11e, §11f and §12, and the 0.22–0.23 features: study, memory, deep research, the quick assistant, browser pairing and the phone, chat locks, schedules, Settings, Appearance, the home screen, and the plan usage meter.

**How it was checked:**
- Most checks ran on instance w4 (build 0.23.2, branch work/w4) with the mock provider, its stand-in web (`MULTIZONE_SEARCH_STUB`) and its embeddings, in Chromium through Vite or the served UI.
- Four short Claude Code chats on Sonnet were run, for the plan meter. Two of them happened by accident, when a perf script picked the first zone.
- Scripts are in `~/.claude/skills/multizone-harness/pw/auditb-*.mjs`.
- Screenshots of the faults are in the session scratchpad, named `audit-b-*.png`.

**Totals:** 39 rows.

| Grade | Rows |
|---|---|
| Works well | 25 |
| Works, rough | 9 (8 of them fixed) |
| Broken | 0 |
| Missing | 1 |
| Not checkable here | 4 |

| Item | Grade | Note | Fix |
|---|---|---|---|
| Settings: every section reachable | Works well | All 18 sections open from the nav and from `/api/layout/show` `@settings:<page>`. | |
| Settings search | Works, rough | Searching "idle" or "font size" found nothing. | 4469f9d |
| Every setting over the HTTP API | Works well | `GET`/`PUT`/`PATCH /api/settings/:key` read and write every app setting, and a change applies live. `/api/theme` checks its values and answers a bad one with a 400 that says what is wrong. Layout is set through `/api/layout`. One gap: there is no `GET /api/chats/:id` (it answers 405), so a script reads a chat from the list. | |
| Settings → Data → Chat locks row | Works, rough | The "Lock again after" select squeezed its label to one letter per line, because of the unlayered `.input { width: 100% }` rule (audit-b-chatlocks-squeezed-label.png). | 4469f9d |
| Appearance: themes, light/dark, pane gap and radius, glass | Works well | All of these apply live from the UI and over the API, and an out-of-range gap is refused. Glass was seen in the browser only. | |
| Knowledge / RAG (§5) | Works well | Indexing shows chunk counts. An edited file is re-indexed by itself. The system prompt gets a `# Knowledge` block, and the meter shows a "Knowledge index" row. An exact string is routed to `grep`. Answers carry inline [1] markers and "1 source cited". With the mock only, so whether a real model reaches for the tool was not seen. | |
| Export to Markdown (§8) | Works well | The file has frontmatter, with sub-agents nested under the chat and the session log included. Native dialogs were answered in the test. | |
| Export to PDF | Not checkable here | Another worker owns this area. | |
| Markdown mirror | Works well | The file is written, and an edit made outside the app flows back into the chat. | |
| Settings export / import on a second profile | Works well | Everything comes across. The import warns that the file sets the API token. That is deliberate since f2bbe4e, but the 0.22.0 release note says the opposite (see RELEASE_PLAN). | |
| Database stats | Works well | | |
| Database vacuum | Missing | The checklist line exists, but there is no button and no API route. Moved to RELEASE_PLAN. | 4b0746c (2026-12-03) |
| Replay (§11c) | Works, rough | Each step and each failed tool reads correctly, long output is clamped, the filter chips work, and a sub-chat's replay is complete. Rows show the time since the start, and the clock time is in the Timing tab. A sub-chat's prompt was labelled "You:". | 119c568 |
| Dropdowns above other content | Works well | The zone menu and the message options open on top of everything. | |
| Chat window header | Works well | The checklist's header items (Export, Perspectives, project and spend chips) moved in 34c2841 to the pane's header row and its menu. The checklist wording is stale. | |
| Boot splash | Works, rough | A reload mid-session played the splash again. | c896bdc |
| Font size on the first frame, reduced motion, greeting | Works well | The font size is right from the first frame of the second load. Reduced motion keeps only the fades, by design. The greeting suits the hour. | |
| Touch dragging of panes | Not checkable here | There is no touch screen on the Mac mini. | |
| Stop (§11e) | Works well | A turn stops in about 300 ms. A message queued before Stop is dropped, and one sent after Stop is delivered. Stop during a retry was not caught: the mock's 503 gave up too fast. | |
| Smart compact | Works, rough | The meter fell from 26.7k to 18.2k, and the next request was trimmed. But compact keeps the last 6 messages, so on a short chat it does nothing and says nothing. `/api/chats/:id/usage` `messageTokens` also does not change after a compact. Moved to RELEASE_PLAN. | 590aa58 (2026-12-03) |
| Summarize | Works well | | |
| Rolling context (8k) | Works well | Old messages drop out with no orphaned tool results. The task is kept, and the `mark_important` note is in the rolling block. | |
| Schedules | Works well | A once-run fired at +78 s, made a titled chat and showed "Last ran". Editing a daily run moves its next time. "Report on a chat" carries that chat's conversation. Settings lists the schedules. | |
| Tray, dictation, approving a scheduled run, a run while the app is closed | Not checkable here | These need the real window, a microphone and a model download, or a closed app. They are headless instances here. | |
| Folders handed to a chat (§11f) | Works well | Folders granted over the API are listed. A file inside one is read with no prompt. Those folders become the home screen's recent folders. | |
| Study: Find my level, curriculum graph, Teach next | Works well | | |
| Study: cheat sheets in Markdown, HTML and SVG | Works well | The HTML sheet runs sandboxed, with its scripts blocked. The print button is there, but the OS print dialog was not watched. | |
| Study: scratchpad mind map, study guide, workspace panel | Works, rough | On a dark theme, the mind map was drawn in black (audit-b-mindmap-black-before.png). | 7299b69 |
| Memory: scopes, topic tree, Memory Manager, recall | Works well | App, project and chat scopes all work. Recall stays within its budget and leaves out another project's memories. Pin and move work. The chat shows "Remembered … Undo". | |
| Deep research, one agent and a team | Works well | `w1-research.mjs` (its API part) and `w4-team.mjs` pass on the mock web. The UI part of `w1-research.mjs` is stale: it waits for "Sources". | |
| Research entry points: Telescope, ⌘K, Research tab, hiding the card | Works, rough | ⌘K showed the "Actions" header twice (audit-b-cmdk-actions-twice.png). Hiding the card keeps the run going, and the run stays listed in the Research tab. | 0bc0344 |
| URLs in a sent message | Works, rough | A URL in a sent question was drawn as a folder chip (audit-b-url-as-folder-chip.png). | f1e2b51 |
| Quick assistant | Works well | The `#quick` page sends and answers. `POST /api/quick/chat` makes a chat tagged Quick, even with no base zone, and the shortcut reports as registered. The real floating window was not watched. | |
| Browser pairing by IP | Not checkable here | The macOS firewall blocks incoming connections to the unsigned dev binary, and arming refuses a loopback-only API. On loopback, the pairing page names the machine, pre-fills "Chrome on 127.0.0.1", skips discovery, and shows "Open Pair a device on the computer first". Moved to RELEASE_PLAN. | |
| Phone remote (simulated iPhone 13) | Works well | `w1-phone.mjs` passed all 18 checks: the drawers, the approval bar and prompt, approving from the phone, the plan strip, the workspace drawer, sending, and no sideways scroll. | |
| Chat locks: lock, encrypted at rest, unlock, idle relock, delete with password | Works, rough | Locking encrypts at once (`mzenc:v1:`), and an API read answers 423. The UI unlocks with the password, and the idle relock closes the chat. Delete needs the password, and the static token is refused with 400 even while a browser tab has the chat open. That tab's own session may delete, by design. The rough part: a browser tab showed the password form, which only failed after the person had typed the password twice. In a debug build an unlock takes about 5 s (PBKDF2 600k, unoptimised). | cf423c3 |
| Home screen and recent folders | Works well | It shows a greeting and the recent folders. Clicking one stages it for the new chat, both as a chip and as a path in the composer. | |
| Plan usage meter | Works well | A real Claude Code turn filled `/api/plan-usage`. The chat bar shows "5h 36% · wk 69%", with both reset times in its tooltip, and it matches the plan's own figures. | |
| Performance (§12) | Works well | Served UI in Chromium: <br>• **Send:** your bubble shows in 32–63 ms and the first token in 50–144 ms. At 4× CPU slowdown that is 53–66 ms and 113–129 ms. <br>• **Streaming:** frames p50 16.7 ms, p95 18 ms (18.5 at 4×). <br>• **Scrolling** a 600-message chat: p95 16.8 ms (19.4 at 4×), with one 284 ms frame at 4× while older messages load. <br>• **Cold start:** API up 0.26 s after launch, composer 0.23–0.27 s after page load. | |

**Fixes made** (each passed all six commit gates):
- 4469f9d
- c896bdc
- f1e2b51
- 7299b69
- 0bc0344
- cf423c3
- 119c568

**Areas owned by other workers:** issues seen there were reported to the coordinator, not fixed here.

## Audit A (2026-12-02/03)

**Scope:** TEST_CHECKLIST §2, §3, §4, §6, §11b and §11d, and the 0.22–0.23 features: plans (live card, plan tab, reply to approve), the edits engine (rebase and conflict cards, multi-file edits), sub-agents "Only when I ask" and its chip, the reviewer, the team board, the zone editor's reasoning picker, the usage-limit auto-resume card and the fallback hand-off.

**How it was checked:**
- On instance w3 (build 0.23.2, branch work/w3), with the mock provider (`script=` turns), in Chromium through Vite, plus the HTTP API.
- Three short Claude Code chats on Sonnet: plan mode entered from prose, the plan approved and run, and an auto-title.
- The usage limit was simulated with a mock error that names a limit and a reset (the mock's new `"message"` on a `status` step).
- Scripts are in `~/.claude/skills/multizone-harness/pw/w3-*.mjs`, with the earlier workers' `rc-plan-*`, `w2-plan*`, `w4-*`, `w5-*`, `w1-limit` and `w*-fallback*` scripts run on w3.
- Screenshots are in the session scratchpad, named `audit-a-*.png`.

**Totals:** 40 rows.

| Grade | Rows |
|---|---|
| Works well | 31 |
| Works, rough | 7 (1 of them fixed) |
| Broken | 2 (both fixed) |
| Missing | 0 |
| Not checkable here | 0 |

Several rows had parts that were not checked; their notes say which.

| Item | Grade | Note | Fix |
|---|---|---|---|
| §2 Send, stream, stop | Works well | Tokens arrive while you watch. Stop halts the stream at once, and the partial answer is kept. | |
| §2 Regenerate | Works well | The new request carries the whole conversation up to that answer. | |
| §2 Edit a user message and an assistant message | Works well | Save & resend for the user message and Save for the answer both persist across a reload. | |
| §2 Copy as Markdown | Works well | The clipboard gets the source, with fences and tables, not HTML. | |
| §2 Branch, and branch from a perspective card | Works well | The branch copies the history. Branching from the perspective card makes a chat on the perspective's zone. | |
| §2 Auto-title | Works well | On Sonnet the title was "Plan hello.py name flag" (Haiku titles it). On the mock the title is the first message, as designed. | |
| §2 Chat crossover A→B→A, and state not carried over | Works well | Four rounds, and each chat showed its own answer. Every chat opens in its own tab, so an open edit box stays with its chat and never moves to another. | |
| §2 Long model names | Works well | The top bar shows the zone name. A 90-character model name in a perspective header fits with no overflow. | |
| §3 Zones: create, save closes, delete | Works, rough | Create zone closes the editor. The rough part: Delete in the rail menu acts at once, with no confirmation and no undo. | |
| §3 Library: install one, install a team | Works well | Install team adds all 7 zones. | |
| §3 Drifted curated zone: Update badge and update | Works, rough | The amber Update badge shows, and "Update from library" keeps the zone's id, name, provider and model. The rough parts: a zone is linked to its library entry by **name**, so renaming an installed curated zone loses the link: the card offers Install again and no update is ever shown. Installed curated zones are also listed under "Saved by you". | |
| §3 Export a zone to JSON and re-import it | Works well | | |
| §3 Projects: folder, moving a chat in, project context | Works well | The snippet reaches the system prompt only while the chat's Context toggle is on. The toggle is in the "This chat" pane (the checklist's "header disclosure" moved). | |
| §3 Tags: create, assign, context, filter | Works well | A tag's context is toggled per chat, independently of the project's. Filtering the sidebar by the tag leaves only its chat. | |
| §4 Tools grouped by category in the zone editor | Works well | Seen in the new-zone form: Files, Web, Knowledge, Agents and System, each with an "n of m on" toggle. | |
| §4 Approval prompt, Approve and Deny | Works, rough | With "safe + moderate" auto-approved, `delete_file` shows the card at once, and Deny and Approve are both honoured. The rough part: the shipped default is `autoApproveLevel: "all"`, so out of the box nothing asks, not even a delete. This needs a decision; see RELEASE_PLAN. | |
| §4 File tools: read, create, edit, move, copy, delete, create folder | Broken | Every tool works when called by its own name and arguments. But `create_directory` (the MCP filesystem server's name) answered "unknown tool", and `copy_file`/`move_file` with `source`/`destination` were refused as missing `from`/`to`. Both are now repaired like the other harnesses' names. | 89dd2fb |
| §4 `find_files` / `search_file_text` (now `glob` / `grep`) | Works well | The old names are repaired, and `grep` gives the path and line number of each match. | |
| §4 Search consolidation, and legacy `web_search`/`extract` zones | Works well | A zone saved with `web_search` and `extract` is offered `smart_search` and `smart_fetch`. | |
| §4 `smart_search` / `smart_fetch` | Works well | Real web: 8 results from duckduckgo, bing and wikipedia. Fetching an HTML page and an arXiv PDF (1,147 words) works, and Google Maps reports "the page likely renders its content with JavaScript". | |
| §4 Terminals | Works well | Start, write, read and stop all work. A write returns only the new output, and a read takes a `cursor` for the same. Stop also killed the `sleep` that the shell had spawned. | |
| §4 `update_plan` as a checklist | Works well | "Plan 1 of 3 done", with ticks. Only the newest plan is lifted out of the rail. | |
| §6 Fan-out, concurrency, collect | Works well | Two background sub-agents with 4 s turns finished in 4.1 s. `collect_subagents` returns both replies, and the spawn cards show the zone, the task, a status pill and Transcript. | |
| §6 Subchat is enterable; cancelling the parent | Works well | A subchat answers a message sent to it directly. Cancelling the lead cancelled the background sub-agent's turn ("You stopped the turn"). | |
| §6 Sub-agent approval reaches the user | Works well | Staying in the lead chat showed the top banner and the in-chat bar naming "↳ Audit tools" with Review, and the shield marker on the sidebar row. | |
| §6 Stack trace | Works, rough | It is listed under the answer, and it is still there after a reload. The rough part: two sub-agents on the same zone are both called "↳ Audit tools", in the sidebar and in the tree, so they can't be told apart. Expanding a node was not exercised. | |
| §11b Plan entry from prose (Sonnet) | Works, rough | "Plan this first…" made Sonnet call `enter_plan_mode`. With the default `planEntry: ask`, that is an approval card, so a user who has just asked for a plan is asked again. Left unanswered, it timed out after 5 minutes and nothing was planned. Once approved, the plan card came up with no question in prose, and nothing was written. | |
| §11b Plan card, strip, plan tab, past plans | Works well | `rc-plan-card`, `rc-plan-tab`, `w2-planstrip` and `rc-past-plans` all pass on w3. Steps can be edited, reordered, removed and added from the strip. Open plan opens a full tab, and replaced and declined plans show greyed. | |
| §11b Reply to approve | Works well | `w2-planwords` passes: an edit is kept as the user's version, "looks good, go ahead" approves, and plan mode then ends. | |
| §11b Live checklist while the plan runs (Sonnet) | Works well | It ticked to "3 of 3 done", and Sonnet's tests passed. Striking a step mid-run, "Stop after this step", a failed step and the Multizone plan tree were not exercised. | |
| §11d Visual · Input · Output tabs and family visuals | Works, rough | Every family card checked lands on Visual: search, fetch, read, edit diff, bash console with its exit pill, create folder, copy, spawn, collect and conflict. `update_plan` has no visual, so it lands on Input, as designed. The rough parts: a `write` over an existing file is drawn as "new file +16 −0", and a multi-file edit said "Applied to 2 occurrences" (now fixed). | dd22291 |
| 0.23 Edits engine: rebase and conflict | Works well | Two agents (two chats on two zones, one folder): an edit 20 lines away from the other's change, made on a stale read, landed on top of it. An edit 2 lines away was refused, and its "Edit conflict" card names the other agent and shows their diff. | |
| 0.23 Multi-file edits | Broken | The tool description says "put `path` on each block to change several files at once", but the schema required a top-level `path`, so the repair step refused exactly that call. Now it lands both files as one change. Revert and the review queue were not exercised. | 7842ec8 |
| 0.23 Changed files after a refused edit | Works, rough | A turn whose only edit was refused as a conflict still shows "1 file changed". That change was the other agent's, seen in the before/after diff. | |
| 0.23 Team board | Works well | `team_status` and `GET /api/chats/:id/team` list the agents and their recent edits. The board's notes and conflicts are per session tree, so two separate chats share none, as designed. | |
| 0.23 Sub-agents "Only when I ask", and its chip | Works well | `w5-agents`, `w5-agents-ui` and `w4-agents` pass: a plain message offers no agent tools, while `/agents`, a phrase or the message option offer them, and a regenerate keeps the ask. The header chip reads "agents allowed", and first-run setup suggests it on a plan. | |
| 0.23 Reviewer | Works well | `w5-reviewer` passes all 27 checks: one review per changed response, read-only tools, the card with Fix (which fills the composer and sends nothing), Dismiss, and nothing when it is off. | |
| 0.23 Zone editor reasoning picker | Works well | `w4-reasoningpick`: Claude Code offers Off to Max, a model with no reasoning shows no picker, a detected reasoning model offers Off to High, and the pick reaches the request (`reasoning.effort`). | |
| 0.23 Usage-limit auto-resume card | Works well | The card reads "Usage limit reached — continues at Thu 0:21", with Run now and Cancel. Run now sent the hidden continue message. The mock refused it again, so it waited again (attempt 1 of 3), as designed. | |
| 0.22 Fallback hand-off | Works well | `w2-fallback` and `w1-fallback-ui` pass: it fails over at once, the zone stands down, a background probe brings it back in 5 s, and "Answered by Sweep zone: Main… isn't responding" shows with check, back and dismiss. The notice pill sits over the top message's header. | |

**Fixes made** (each passed all six commit gates):
- 89dd2fb: tool repair takes `create_directory`/`mkdir` and `source`/`destination`.
- 7842ec8: a multi-file `edit` needs no top-level `path`.
- dd22291: the edit card says "occurrences" only for `replace_all`.
- e1d25a6 (test tooling): a mock `status` step can carry the error's `message`, so a usage limit can be simulated.

**Not covered:**
- Stopping or striking a plan step mid-run, a failed plan step, and Multizone plan trees.
- Replay (§11b/§11d), image-only titles, and the PDF session log, which another worker owns.
- `http_request`, memory and skill visuals, and compact mode.
- Replace-all, whitespace-tolerant edits, edits that break syntax, and review mode (these are covered by `cargo test`).
