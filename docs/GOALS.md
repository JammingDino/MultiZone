# Goals

*Phases 1 (code goals, w3) and 2 (goals that aren't code, w2) of [designs/long-projects.md](designs/long-projects.md), 12 Dec 2026. The user's decisions are in [designs/DECISIONS.md](designs/DECISIONS.md).*

## What it does

Give MultiZone a goal that takes days. You pick the kind per goal: **code** (on a git folder, below) or **research, writing or planning** (no folder; see [Goals that aren't code](#goals-that-arent-code)). A code goal runs by itself:

1. **The lead plans.** A chat on the lead zone (titled "Goal: ...") reads the project and writes a plan of items with its `goal_plan` tool.
2. **Workers build.** Each item runs as a sub-agent chat ("Goal item N: ...", nested under the lead) in its own `git worktree`, on its own branch `goal/<name>--<n>-<item>`, made from the goal branch. One or two at a time.
3. **The app merges, with your tests as the gate.** When a worker's turn ends, anything it left uncommitted is committed, and its branch is merged (`--no-ff`) into the goal branch `goal/<name>-<id>`. Then the test command runs. A conflict or a failed check undoes the merge and goes back to the same worker as a fix round; after two fix rounds the item is "Not merged" and you get a card.
4. **Check-ins on a clock.** A scheduled run (one per goal, in Settings, Automations, under Made by goals) wakes the lead every N minutes. It reads the board (the goal in your words, each item's state, the spend, what you decided on cards before) and your new card answers, may re-plan (`goal_plan`) or ask you something (`goal_card`), and writes 2-4 lines that become a check-in card and a phone notice. A check-in on the clock with nothing new since the last one (no item moved, no answer from you) is skipped: no turn is paid for and no notice sent. **Check in now** always runs.
5. **A review page.** Dated cards, newest first: one per merged item, each failed item, each check-in and each question. Rate 1-10, tick "Looks good", or comment. Your answers reach the lead at the next check-in.
6. **Pacing.** Spend is the reported cost of the lead and every worker. With a cap, the goal stops once spend reaches 95% of it, and says so on a card: no new worker starts, none is sent back for a fix round, and a turn under way stops before its next step (sooner if that step, taken to cost as much as the last one, would pass the cap). Its work is kept, and goes on from there when you raise the cap. With a deadline too, no new worker starts while spend is ahead of the straight line from the start to the deadline; the page says when the next one will. A Claude Code or Codex plan's weekly limit is paced by the existing setting that holds scheduled runs above a share of the week (`planUsagePauseAt`).
7. **The end.** When every item is merged or skipped, the lead has seen the cards of any that failed, and you have answered what the lead asked, the goal is done: its worktree is removed so you can check the goal branch out, and a card says how to merge it, what wasn't done and why, what it cost and how long it took. A goal never pushes and never touches your current branch.

Goals run autonomously (your call): in a goal's chats, anything that would ask for approval is answered yes. Deny rules and the `.git` guard still refuse. An MCP tool whose server changed what it says it does or takes is refused too: the goal is told so and goes on without it, until you agree to the change in Settings → MCP. The goal's turns (the lead's plan and check-ins, and every worker) are autonomous for the [shell sandbox](SANDBOX.md) too: the zone's or app's `shellSandbox` setting decides, and its default (`unattended`) fences them, so on macOS a worker can write only in its worktree (plus the temp folders and tool caches) and the lead only in the project folder. `sandboxed: false` on a goal turns the sandbox off for its turns; a zone or app set to `off` does too. Off macOS nothing is fenced and each command's result says so.

## Goals that aren't code

Research, writing, planning, a trip, a purchase decision (`kind: "general"`). The same lead, workers, check-ins, cards, cap and pause, but no git:

1. **The lead breaks it into items** with `goal_plan` (2 to 8), each something a worker can do on its own.
2. **Workers do the items in their own chats** ("Goal item N: ..."), up to the ceiling at a time (Settings, Chat, Goals: default 3, up to 12; `goalMaxWorkers`), with the worker zone's tools: web search, the browser group if the zone has it on, Everything, boards, files. Each has a scratch folder (`goals/<goal id>/item-<n>`, the sandbox's writable place) and is told to reply with the result itself and a "Sources:" list.
3. **Results go on the goal's board.** When a worker's turn ends, its reply is the item's result: the item is "Done" with its count of sources, the result goes on the board "Goal: ..." as a note (three columns, blue), and an item card carries it with its links. A failed turn or an empty reply goes back to the worker, twice at most, then the item fails with a card, as for code.
4. **Done is judged against the finish line.** You can give a finish line ("a shortlist of 3 with prices, each with sources"); empty means the goal's own text. When every item is finished, the lead reads all the results (and your new card answers) and calls `goal_finish`: met, with a summary, ends the goal (the summary goes on the board in yellow and on the "Goal finished" card); not met, with what is missing, and new items from `goal_plan`, goes on. Not met with nothing added, no verdict, or a third "not met" pauses the goal with a question card; resume to let the lead judge again.
5. **The cap** works as for code: spend is shown with the cap on the list and the goal page, and at the cap the goal stops politely with a card and a notice until you resume with a higher cap.

### A folder to work on (a copy)

A goal that isn't code may also be given a `folder` (a folder of notes, drafts or data; it need not be git). The app copies it once (an instant clone on a Mac, else a plain copy; the app's own data folders are refused) into the goal's own folder, and every worker and the lead work in that copy: **your folder is not written to until you press Apply.** Workers are told to touch only the files their item needs, as they share the copy.

- The goal page shows **Changes in the copy**: the files, lines added and removed, and the patch to read. **Apply to my folder** writes all of it, or none: if you changed a file meanwhile that the workers also changed, nothing is written and it says so. The write is checkpointed on the lead's chat. Only what the panel showed is applied: if a worker changed the copy since, nothing is written and the panel shows the changes as they are now. After applying, what was applied is the new starting point, so the panel shows only later changes.
- `GET /api/goals/:id/changes` reads them (`{folder, files, added, removed, patch, tree}`), `POST /api/goals/:id/apply` applies them. Send `{tree}` to apply only what you read (409 if the copy changed since); without it, what is there now is applied. Applying is the user's yes: an agent's call is refused. Starting a folder-copy goal over the API: `{"kind":"general","folder":"/abs/folder",...}`; the goal's JSON has `folderCopy: true`.
- Cancelling the goal keeps the copy: the page still shows what changed, and **Apply to my folder** still works.
- Deleting the goal removes the copy, with anything not applied. The confirm says how many changed files that is.

### Workers and the disk

- **More than three workers.** Settings, Chat, Goals sets the most workers a goal that isn't code may run at once (`goalMaxWorkers`, default 3, 1 to 12; over the API `PATCH /api/settings/app_settings {"goalMaxWorkers": 6}`). A goal asks for its own number with `maxWorkers`, within it. Code goals stay at two: each worker is a worktree and a build.
- **A disk floor.** While the disk holding the app's data has less free space than `goalMinFreeGb` (default 5 GB; 0 turns the guard off), no new worker starts: the goal's note says "Waiting: the disk has 2.1 GB free, below the 5 GB floor...", one card and notice say so, and work in hand carries on. It looks again every minute, and goes on once there is room. Starting a folder-copy goal is refused the same way. If the amount can't be read, nothing is held.

## How to use it

- **Open Goals** from the sidebar (above Zones), the command palette ("New goal…"), the home screen (the **Goal** start: describe it in the box, set a folder, check and spending cap, **Plan it**) or a pane's menu ("Goals").
- **Start one:** pick "Code" (a git folder) or "Research, writing or planning". For code: what should be true when it's done, the git folder, a test command (the merge gate; strongly suggested), a cap in dollars (suggested at $10; empty means no cap), the lead and worker zones, the check-in interval and one or two workers. It starts from the folder's current branch. With no lead zone picked, the project's own zone leads, else the first zone that has file tools. Its chats are filed in the project you start it from, or in the project that works in that folder, and follow that project's instructions when the project shares them. For the other kind: the goal, an optional finish line, the cap, the zones (the worker zone's tools are what the workers use), the interval and up to three workers.
- **Watch it:** the goal page shows, in this order: the status, how many items are done, spend against the cap, the goal branch (or the finish line and a "Results" button) and why it waits if it does; the questions it has for you; the lead's latest update; the plan with each item's state and a link to its worker's chat (more than five finished items fold away); and the cards. The list and the home screen say the same in a line, questions first. "Lead's chat" opens the lead's conversation.
- **Steer it:** answer cards; press "Check in now" to have the lead read them at once; Pause (workers finish the item in hand; nothing new starts; check-ins stop), Resume (a goal stopped at its cap asks for a new cap), Cancel (see below), Delete (the goal's record, and for a general goal its copy or scratch folders, with anything not applied; the results board is kept unless you say to delete it too).
- **What Cancel keeps.** Workers' turns are stopped and end before any file is touched. Code goals: work a worker had not committed is committed on its item's own branch (no hooks; ignored files are left out), then the worktree is removed. If that commit fails, or the worktree is not on a branch or holds a repository of its own, the folder stays and the "Goal cancelled" card says where. The goal's own worktree is the engine's and is removed. A goal with a copy of your folder, or with scratch folders, keeps everything until you delete it.
- **Finish it:** **Merge into <branch>** on the finished goal's page merges `goal/<name>-<id>` into the branch it started from, after a confirmation that says how many files change. It refuses, leaving your folder as it was, when another branch is checked out, uncommitted changes are in the way or the merge conflicts. It never pushes. `git merge` by hand works too.
- **A part that failed:** **Try again** works on a finished goal too: it reopens with the same limits. If the spending limit is in the way, it asks for a new one.

Where things live: worktrees under the app's data folder, `goals/<goal id>/goal` (the goal branch) and `goals/<goal id>/item-<n>`. An item's worktree is removed when it is merged or fails; its branch stays.

## When something is in the way

Whatever stops a goal, its page (and its row in the list and on the home screen) says why, and what to press if anything. One notice each, never one per item.

| What | What the goal does |
| --- | --- |
| The provider is down or turns requests away | Waits and tries again by itself after 2, 5, 10, then every 15 minutes. No item loses a try. A card and a notice once it has lasted half an hour. |
| The plan's usage limit | Waits until it resets (half an hour at a time if the time isn't known). A fallback zone takes over if there is one. |
| The key, the account or the model is refused | Pauses with one card: put it right in Settings, then Resume. |
| The project folder is gone, or the disk is full or can't be written to | Waits, with one card that says what to do, and goes on by itself when it is back. Finished work waits to be merged. |
| The project's check can't be started at all | Waits in the same way, with the reason on the card. That says nothing about the work, so no item loses a try. |
| A worker says nothing, stops short, goes round in circles or clashes with merged work | Sent back, three tries in all, then "Couldn't finish" with **Try again**. Work of a turn that failed is never merged as done. |
| Three items fail one after another | Pauses, before the rest is paid for. |
| You stop a worker, or delete its chat | The item is "Couldn't finish", its branch kept. **Try again** goes on with it. |
| You delete the lead's chat | It is made again at the next check-in, with all it needs to know. |
| The lead gives no plan, or fails at its check-ins | Tried again at the next check-in; after three times it pauses and asks you. Your answers wait for a check-in that works. |

**Check in now** and **Resume** cut a wait short. Waits are kept in memory: after a restart the first try finds out again.

## If the app closes or crashes (0.23.9)

- A worker cut off mid-turn carries that turn on from its last finished step, in the same chat and worktree. One whose turn had ended goes straight to its merge. It doesn't count as another try.
- The check runs on the merge before it is committed, so a close during the check leaves the goal branch as it was. A merge that had been committed is recognised, not made twice.
- Commands an agent was running are stopped by a quit, and after a crash at the next start (macOS and Linux; on Windows they run on), and a git lock they left in a goal's own worktrees is removed, as are worktrees of finished items.

## A goal whose chat is locked

A goal belongs to the lock of its lead's chat. While that is locked and not open for you, the goal shows as "Locked goal" with its state, counts and spend; its words, plan, cards, model instructions and changes don't show anywhere, and are encrypted on disk like the chat (`chat_lock/results.rs`). `GET /api/goals` and `GET /api/goals/:id` say `locked: true`; everything that would show or change more is refused. A running goal waits, and goes on when the chat is unlocked (in the app's window, a browser or on a phone) or its lock is removed. Once it is locked again everywhere, the goal finishes the step at work and waits; a phone locks it as soon as its screen goes off or MultiZone is not in front. Notices say only that there is news. Its results board stays as it is, with no new notes while the lead's chat has a lock. Branch names and commits in your folder keep their words. A locked chat that leads a goal can be deleted only after the goal.

## The API

All routes take the session token like every other route. Changes emit `goals-changed` `{id, notify?}` on `GET /api/events`.

| Route | What it does |
| --- | --- |
| `GET /api/goals` | Every goal, newest first, with `itemsTotal`, `itemsMerged` (merged or done), `openCards`, `openQuestions` (of them, the ones that ask you something), `spentUsd`, `unpriced` |
| `POST /api/goals` | Start one: `{description, kind? ("code" with a folder, else "general"), folder (code), title?, finishLine? (general), baseBranch?, projectId?, leadZoneId?, workerZoneId?, workerModel?, testCommand? (code), capUsd?, deadlineAt?, checkinMinutes? (60, 5 to 10080), maxWorkers? (1-2 for code, 1-3 for general), sandboxed? (true)}` → the goal as below |
| `GET /api/goals/:id` | The goal: `kind`, `status` (planning, running, paused, done, capped, cancelled), `note`, `goalBranch` (empty for general), `boardId` (general: the results board, `GET /api/boards/:id`), `finishLine`, `finishChecks`, `leadChatId`, `scheduleId`, `spentUsd`, `tokens`; `items` (the plan and its workers: `status` pending, working, merged (code), done (general), failed or skipped, `branch`, `workDir`, `chatId`, `attempts`, `note`); `cards` (newest first: `kind` item, question, checkin or note, `title`, `body`, `question`, `rating`, `ticked`, `comment`, `answeredAt`, `fedBackAt`) |
| `GET /api/goals/:id/changes` | A copy goal's changes not yet applied: `{folder, files, added, removed, patch, tree}`. A general goal without a folder: the files in its scratch folders (`scratch: true`) |
| `POST /api/goals/:id/pause` | Pause |
| `POST /api/goals/:id/resume` | Resume a paused or capped goal; `{capUsd?}` raises the cap |
| `POST /api/goals/:id/cancel` | Cancel. Keeps the work (see "What Cancel keeps") |
| `POST /api/goals/:id/checkin` | Check in now (204; the turn runs on) |
| `POST /api/goals/:id/items` | Replace the items not yet started: `{items: [{title or step, detail?, acceptance?}]}`; merged, failed and working ones stay, and one named again is not added twice. One that waits part-way done keeps its chat and branch when named again, and becomes `skipped` when it isn't |
| `POST /api/goal-cards/:id` | Answer a card: `{rating? 1-10, ticked?, comment?}` (an empty comment clears it) |
| `DELETE /api/goals/:id` | Cancel if live, then delete the record, once the workers have stopped and their work is saved. Branches and chats stay. **A general goal's copy or scratch folders are deleted, with changes never applied** (read `GET /api/goals/:id/changes` first). `?deleteBoard=true` also deletes the results board, default keep |

**What the spending limit counts** (`usage_history::cost_of`, the same count as Compete's and an automation's daily limit): each chat of the lead, the workers and their sub-agents at the cost its provider reports, else its tokens at the price of its model in Settings → Usage. A model on your own computer without a price is free. What has no price can't be counted: `unpriced` is then true, and the page shows "$1.20+", or "—" when none of it has one. Before 0.23.16 only reported costs counted; a goal that was going then leaves what it had spent out of its limit, and a card says how much.

The workers' and the lead's chats are ordinary chats: read them with `GET /api/chats/:id/messages`. The check-in clock is `GET /api/schedules` (the run named "Goal check-in: ..."); `POST /api/schedules/:id/run` checks in now, as the clock does.

Example:

```sh
curl -s -X POST "$API/api/goals" -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"description":"Add a dark mode to the settings page","folder":"/Users/me/code/app","testCommand":"npm test","capUsd":10}'
```

A research goal:

```sh
curl -s -X POST "$API/api/goals" -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"kind":"general","description":"Find the best mirrorless camera under $1500 for travel","finishLine":"A shortlist of 3 with prices and weight, and one pick, each with sources","capUsd":5,"maxWorkers":3}'
```

## Learning (phase 4)

Design: [designs/goals-p4-learning.md](designs/goals-p4-learning.md). All plain sums over rows the app keeps; no model call, nothing sent anywhere.

- **Recording.** When an item ends it keeps its real numbers (migration 410): `started_at`, `active_ms` (worker turns actually running, summed over tries), `cost_micros`, `tokens`, `model_used`, and the estimate it was given at the start. Older items get approximate values once, marked `backfilled`. Cancelling a goal snapshots the cost of its working items too (they spent money; they go back to pending, so no estimate learns from them). A restart in the middle of a worker turn settles that turn's time up to the last thing the chat logged. A goal's real finish time is `goals.finished_at` (migration 421).
- **Estimates** (`goal_estimate.rs`). Each unfinished item shows "About 10-25 min, $0.40-0.70": the 25th to 75th percentile of the closest 8 finished items of the same goal kind, ranked by shared title and detail words, then by model. With fewer than 3 like it: "No estimate yet (n like it so far)", and with none, nothing. "1 in 4 like this failed" shows as a risk. The goal shows a total for what is left (time shared among the workers, plus the lead's usual cost). If the likely cost is over the cap, the start form and goal page warn; the cap still does the stopping. The lead gets one read-only line per item when it plans. A start form prices its description as one task.
- **Weekly summary** (`goal_week.rs`). Monday to Sunday, local time, worked out on request: items finished, failed and open, goals done (by their finish time), spend and working time per goal (the lead's spend is included, shared by the week's items since the app keeps no dates for it, and shown as "$x of it the lead"), the dearest item, fix rounds, items that hit the try limit, cards waiting, and the estimate score ("7 of 9 landed in their range; time ran 20% over"). It is the "This week" strip at the top of the Goals page and on each goal page (arrows for earlier weeks), and the `goals-week` board widget (optional `goal` filter). A notice goes out Mondays at 08:00 on the scheduled-runs clock. Two app settings, over `PATCH /api/settings/app_settings`: `goalWeeklySummary` (default true; false turns the notice off) and `goalWeeklyAt` (`HH:MM`, default `08:00`).
- **Templates** (`goal_templates.rs`). A saved New-goal form plus a starting plan. Five are built in and read-only (fix the failing tests, add a feature with tests, tidy up and update dependencies, research and shortlist `{{thing}}`, write a draft of `{{doc}}`); yours are in `goal_templates`. Text may hold `{{blanks}}`, filled in when you use it (the same blanks as saved runs); the form asks for each. "Save as template" under More on any goal page keeps its description, finish line, test command, cap, interval, workers, zones, models and the plan's item titles (the folder only if you tick "keep the folder"). If a template has items, the lead starts from them. A template shows "used n times, usually $a-b, x-y h" once two of its goals have finished. Use one from the "From a template" button on the New goal form or the palette's "New goal from template…". Agents may list, make, change and start from templates; only you delete one (refused through `app_control`). Built-in templates have a Copy button in the picker. Templates reach the phone computer-to-phone only.

New routes (each also listed by `GET /api/routes`):

| Route | What it does |
| --- | --- |
| `GET /api/goals/:id` | Now also `estimate` on the goal (the total) and on each unfinished item `{lowMs, highMs, lowUsd, highUsd, basis, failShare}` or `{basis}` |
| `POST /api/goals/estimate` | Price a plan before starting: `{kind?, items: [{title, detail?, model?}], model?, maxWorkers?, capUsd?}` |
| `GET /api/goals/summary?week=2026-W51` | The week's summary of all goals (default this week) |
| `GET /api/goals/:id/summary?week=` | The same for one goal |
| `GET /api/goal-templates`, `POST /api/goal-templates` | List (built-ins first, with `blanks`, `uses`, `history`); make one |
| `PATCH /api/goal-templates/:id`, `DELETE /api/goal-templates/:id` | Change or delete one of yours (400 for a built-in) |
| `POST /api/goals/:id/template` | Save a goal as a template: `{name, keepFolder?}` |
| `POST /api/goals` | Also takes `{templateId, params: {blank: value}}`; fields given beside it win |

Proved end to end on the mock with `pw/goals-p4.mjs` in the harness.

## How it is built

`src-tauri/src/goals.rs` is the engine; tables `goals`, `goal_items`, `goal_cards` (migration 102; `kind`, `finish_line`, `board_id`, `finish_checks` in 180). It reuses what exists: worker chats are compete-style sub-agent chats (`agent_spec` + `work_dir`, run by `subchat::run_turn_boxed`); merges and checks use `compete::git` and `compete::run_tests`; check-ins are a `scheduled_runs` row that `schedule::fire_inner` hands to `goals::check_in`, so the weekly-plan hold and "run now" apply; plan items are parsed with the plan tool's `plans::sanitize_steps` (`plan_items`); a general goal's results go on an ordinary board (`commands::boards`), its sources are the links in the worker's reply (`sources`), and the lead's `goal_finish` verdict is read by `finish_verdict`; notices go out as the window's own notifications (desktop and paired phone, from the `goals-changed` event) and through `phone_notify` on a standalone phone. The page is `src/components/Goals/GoalTab.tsx` (tabs `goal:all` and `goal:<id>`).

Tests: `goals::tests` (pacing, plan parsing and replacement, the finish-line verdict, sources, the general board note, the merge gate against a real repository: no change, merged, conflict, failed check undone, a dirty goal worktree), `approvals::tests::an_autonomous_chat_is_not_asked_but_deny_rules_hold`, and `scripts/goals.test.mjs` (day groups, the tab id). Proved end to end on the mock with `pw/ww3-goals.mjs` and `pw/ww3-goalsui.mjs` in the harness, and phase 2 with `pw/ww2-goals2.mjs` (the mock's `"cost"` step reports a request's cost, so a cap can be reached).

## On the phone (phase 3)

A standalone phone gets `goals`, `goal_items` and `goal_cards` through phone sync (migration 400, `sync.rs`). The computer's rows go to the phone; only card answers come back (`sync::merge_cards`: the answer columns only, `fed_back_at` cleared so the next check-in carries it to the lead, a goal or plan edit from a phone is dropped). If the card was answered on the computer meanwhile, the later `answered_at` wins (the phone's stamp corrected for clock skew), a tie stays the computer's; on the phone's pull, an unsynced local answer is kept unless the computer's is later. The phone never runs the goal engine (`goals::start` is desktop only) and its goal page shows progress and cards only (`phoneStandalone()`). `/api/sync/*` writes are refused to an agent (`app_control`), as the cards route is. Tests: `sync::tests::a_card_answered_on_the_phone_*`, `a_card_answered_on_the_computer_meanwhile_*`.

## Not built yet

The lead reviewing a diff before the merge (the tests are the gate); applying only some files of a folder copy (all or none today). Proved end to end on the mock with `pw/w2-goals-copy.mjs`: five workers at once, a copy changed then applied, a disk floor holding a worker.

**Per-item model, downloads, automations.** An item may carry its own `model` (in `POST /api/goals/:id/items`, or the "Model" field on a waiting item on the goal page); empty uses the goal's `workerModel`, then the worker zone's, and a re-plan by the lead keeps it for items it names again. What a worker's browser downloaded (kept in its chat's files) is listed by name and path under its result on the board and on its card. A result note on the board is sized from its words (the board's own wrapping rule), so a long one no longer runs past its note. An automation step can't start a goal (`POST /api/goals` through `app_control` is refused there): a goal's spend would sit outside the automation's daily cap.
