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
