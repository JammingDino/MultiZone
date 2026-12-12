# Goals

*Phase 1 of [designs/long-projects.md](designs/long-projects.md), 12 Dec 2026 (w3). The user's decisions are in [designs/DECISIONS.md](designs/DECISIONS.md).*

## What it does

Give MultiZone a goal that takes days, on a git folder. It runs by itself:

1. **The lead plans.** A chat on the lead zone (titled "Goal: ...") reads the project and writes a plan of items with its `goal_plan` tool.
2. **Workers build.** Each item runs as a sub-agent chat ("Goal item N: ...", nested under the lead) in its own `git worktree`, on its own branch `goal/<name>--<n>-<item>`, made from the goal branch. One or two at a time.
3. **The app merges, with your tests as the gate.** When a worker's turn ends, anything it left uncommitted is committed, and its branch is merged (`--no-ff`) into the goal branch `goal/<name>-<id>`. Then the test command runs. A conflict or a failed check undoes the merge and goes back to the same worker as a fix round; after two fix rounds the item is "Not merged" and you get a card.
4. **Check-ins on a clock.** A scheduled run (one per goal, in Settings, Schedules) wakes the lead every N minutes. It reads the board (each item's state, the spend) and your new card answers, may re-plan (`goal_plan`) or ask you something (`goal_card`), and writes 2-4 lines that become a check-in card and a phone notice.
5. **A review page.** Dated cards, newest first: one per merged item, each failed item, each check-in and each question. Rate 1-10, tick "Looks good", or comment. Your answers reach the lead at the next check-in.
6. **Pacing.** Spend is the reported cost of the lead and every worker. With a cap, no new worker starts once spend reaches 95% of it (the goal stops and says so on a card); with a deadline too, no new worker starts while spend is ahead of the straight line from the start to the deadline. A Claude Code or Codex plan's weekly limit is paced by the existing setting that holds scheduled runs above a share of the week (`planUsagePauseAt`).
7. **The end.** When every item is merged or skipped, and the lead has seen the cards of any that failed, the goal is done: its worktree is removed so you can check the goal branch out, and a card says how to merge it. A goal never pushes and never touches your current branch.

Goals run autonomously (your call): in a goal's chats, anything that would ask for approval is answered yes. Deny rules and the `.git` guard still refuse. The goal's turns (the lead's plan and check-ins, and every worker) are autonomous for the [shell sandbox](SANDBOX.md) too: the zone's or app's `shellSandbox` setting decides, and its default (`unattended`) fences them, so on macOS a worker can write only in its worktree (plus the temp folders and tool caches) and the lead only in the project folder. `sandboxed: false` on a goal turns the sandbox off for its turns; a zone or app set to `off` does too. Off macOS nothing is fenced and each command's result says so.

## How to use it

- **Open Goals** from the sidebar (above Zones), the command palette ("New goal…"), the home screen ("New goal") or a pane's menu ("Goals").
- **Start one:** what should be true when it's done, the git folder, a test command (the merge gate; strongly suggested), a cap in dollars (suggested at $10; empty means no cap), the lead and worker zones, the check-in interval and one or two workers. It starts from the folder's current branch.
- **Watch it:** the goal page shows the status, spend, the goal branch, the plan with each item's state and a link to its worker's chat, and the cards. "Lead's chat" opens the lead's conversation.
- **Steer it:** answer cards; press "Check in now" to have the lead read them at once; Pause (workers finish the item in hand; nothing new starts; check-ins stop), Resume (a goal stopped at its cap asks for a new cap), Cancel (workers stop, worktrees are removed, branches kept), Delete (the record only).
- **Finish it:** `git merge goal/<name>-<id>` in your folder when you're happy.

Where things live: worktrees under the app's data folder, `goals/<goal id>/goal` (the goal branch) and `goals/<goal id>/item-<n>`. An item's worktree is removed when it is merged or fails; its branch stays.

## The API

All routes take the session token like every other route. Changes emit `goals-changed` `{id, notify?}` on `GET /api/events`.

| Route | What it does |
| --- | --- |
| `GET /api/goals` | Every goal, newest first, with `itemsTotal`, `itemsMerged`, `openCards`, `spentUsd` |
| `POST /api/goals` | Start one: `{description, folder, title?, baseBranch?, leadZoneId?, workerZoneId?, workerModel?, testCommand?, capUsd?, deadlineAt?, checkinMinutes? (60, 5 to 10080), maxWorkers? (1-2), sandboxed? (true)}` → the goal as below |
| `GET /api/goals/:id` | The goal: `status` (planning, running, paused, done, capped, cancelled), `note`, `goalBranch`, `leadChatId`, `scheduleId`, `spentUsd`, `tokens`; `items` (the plan and its workers: `status` pending, working, merged, failed or skipped, `branch`, `workDir`, `chatId`, `attempts`, `note`); `cards` (newest first: `kind` item, question, checkin or note, `title`, `body`, `question`, `rating`, `ticked`, `comment`, `answeredAt`, `fedBackAt`) |
| `POST /api/goals/:id/pause` | Pause |
| `POST /api/goals/:id/resume` | Resume a paused or capped goal; `{capUsd?}` raises the cap |
| `POST /api/goals/:id/cancel` | Cancel |
| `POST /api/goals/:id/checkin` | Check in now (204; the turn runs on) |
| `POST /api/goals/:id/items` | Replace the items not yet started: `{items: [{title or step, detail?, acceptance?}]}`; merged, failed and working ones stay, and one named again is not added twice |
| `POST /api/goal-cards/:id` | Answer a card: `{rating? 1-10, ticked?, comment?}` (an empty comment clears it) |
| `DELETE /api/goals/:id` | Cancel if live, then delete the record (branches and chats stay) |

The workers' and the lead's chats are ordinary chats: read them with `GET /api/chats/:id/messages`. The check-in clock is `GET /api/schedules` (the run named "Goal check-in: ..."); `POST /api/schedules/:id/run` checks in now, as the clock does.

Example:

```sh
curl -s -X POST "$API/api/goals" -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"description":"Add a dark mode to the settings page","folder":"/Users/me/code/app","testCommand":"npm test","capUsd":10}'
```

## How it is built

`src-tauri/src/goals.rs` is the engine; tables `goals`, `goal_items`, `goal_cards` (migration 102). It reuses what exists: worker chats are compete-style sub-agent chats (`agent_spec` + `work_dir`, run by `subchat::run_turn_boxed`); merges and checks use `compete::git` and `compete::run_tests`; check-ins are a `scheduled_runs` row that `schedule::fire_inner` hands to `goals::check_in`, so the weekly-plan hold and "run now" apply; plan items are parsed with the plan tool's `plans::sanitize_steps`; notices go out as the window's own notifications (desktop and paired phone, from the `goals-changed` event) and through `phone_notify` on a standalone phone. The page is `src/components/Goals/GoalTab.tsx` (tabs `goal:all` and `goal:<id>`).

Tests: `goals::tests` (pacing, plan replacement, the merge gate against a real repository: no change, merged, conflict, failed check undone, a dirty goal worktree), `approvals::tests::an_autonomous_chat_is_not_asked_but_deny_rules_hold`, and `scripts/goals.test.mjs` (day groups, the tab id). Proved end to end on the mock with `pw/ww3-goals.mjs` and `pw/ww3-goalsui.mjs` in the harness.

## Not in phase 1

Non-code goals and folder copies, more than two workers, a model per item, a disk-space floor before a worker starts, the lead reviewing a diff before the merge (the tests are the gate), goals in phone sync (a standalone phone), time estimates.
