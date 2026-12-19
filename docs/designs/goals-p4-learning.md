# Goals phase 4: Learning

*20 Dec 2026, w3. Design only; nothing is built. Item 4 of [long-projects.md](long-projects.md); phases 1-3 are in [GOALS.md](../GOALS.md). For a quick yes.*

## What you get

- **Each task says how long and how much, before it starts.** "About 25 min, $0.40-0.70", worked out from tasks like it that already finished. The goal shows a total ("likely 3-4 h, $6-9") next to its cap, so you can see if a plan won't fit before you press Start.
- **A weekly summary.** What your goals got done this week, what failed, what it cost, how much time it took, and how close the estimates were. It's on the Goals page and each goal page, goes to your phone once a week, and can sit on a board as a widget.
- **Templates.** Start a common goal in two taps: a few built-in ones ("Fix the failing tests", "Research and shortlist", ...), or any goal of yours saved as a template, with its plan, check, cap and zones.

All of it is plain sums over rows the app already keeps. No model call, nothing sent anywhere.

## What the app records today, and what it adds

Today (`src-tauri/src/goals.rs`, migrations 102, 180, 260): each item has `title`, `status` (merged, done, failed, skipped), `attempts`, `model` (when set per item), `chat_id` (its worker), `created_at`, `updated_at` and `finished_at`. Cost and tokens are not on the item: they are summed from `chat_usage` for the worker's chat. **There is no start time**, and `finished_at - created_at` counts time spent waiting in the queue and while paused.

So phase 4 first records the real numbers, once, when an item ends (migration 410, new columns on `goal_items`):

| Column | What |
|---|---|
| `started_at` | When its first worker turn began |
| `active_ms` | Time its worker turns actually ran, summed over tries (not waiting, not paused) |
| `cost_micros`, `tokens` | Copied from `chat_usage` when the item ends, so a deleted chat doesn't erase history |
| `model_used` | The model that ran it (item, goal, then the worker zone's, as resolved at the start) |
| `est_low_ms`, `est_high_ms`, `est_cost_micros` | What we predicted when it started, to score the estimates |

Items that finished before this get approximate values once (start = the worker chat's first message, cost from `chat_usage`), marked `backfilled` so they count with less weight. The phone-sync triggers (migration 400) gain the new columns, so a phone sees the same numbers.

## How estimates are made

1. **Find past items like this one**: same goal kind (code or general), finished as merged or done, from any goal. Rank them by how many words of the title and detail they share with this one (common words like "the" and "add" are ignored), then by the same model.
2. **Take the closest 8** and show the middle half of their `active_ms` and cost as a range (25th to 75th percentile). Items that needed a fix round count as they really were. Failed items don't count toward time, but the share that failed shows as a risk: "1 in 4 like this failed".
3. **The goal's total** adds the items up, divides time by how many workers run at once, and adds the lead's usual share (its past cost per item).

**Too little history:** fewer than 3 similar items means no number. The item says "No estimate yet (1 like it so far)". The goal total says "partly estimated" and counts only the items that have estimates. With no history at all, nothing is shown at all. No made-up defaults.

**Before Start:** if the likely cost is above the cap, the start form and the goal page say so ("Likely $9-14; your cap is $10"). It's a warning only. The cap still stops the goal, as today.

**The lead uses them too**: when it plans or re-plans, it gets one read-only line per item with its estimate, so it can split a big item or warn you in a card.

## The weekly summary

A week runs Monday to Sunday, local time. Worked out on request from the rows (no stored copy):

- Items finished, failed and still open. Goals done this week.
- Spend, and active time, per goal and in total. The most expensive item.
- Fix rounds, and items that hit the try limit.
- **Estimate score**: "7 of 9 landed in their range; time ran 20% over on average".
- Cards still waiting for you.

Where it shows:
- **The Goals page** (all goals): a "This week" strip at the top, with arrows for earlier weeks.
- **Each goal's page**: the same numbers for that goal alone.
- **The phone**: one notice a week (Monday 8:00 by default, setting `goalWeeklyAt`; `goalWeeklySummary: false` turns it off). It runs on the scheduled-runs clock, like a goal check-in: a `weekly` row that `schedule::fire_inner` hands to `goals::weekly`. It only reads, so it costs nothing. On a standalone phone, the summary page works from the synced rows.
- **A board widget**: new widget kind `goals-week` (next to `goal` in `WidgetKind`), filter `goal?` for a single goal. As with other widgets, a guest or a public link sees an empty private box.

## Templates

A template is a saved New-goal form plus a starting plan. Its text can hold `{{name}}` blanks, filled in when you use it, using the same blanks as saved runs (`saved_runs`, `runs.rs`).

- **Built in (5, read-only, can be copied):** Fix the failing tests (code), Add a feature with tests (code), Tidy up and update dependencies (code), Research and shortlist {{thing}} (general), Write a draft of {{doc}} (general).
- **Save a goal as a template**: a button on any goal page. It keeps the description, finish line, test command, cap, check-in interval, workers, zones and models, and the plan's item titles (not results, branches or chats). The folder is left blank unless you tick "keep the folder".
- **Use one**: the New goal form gets a "From a template" list, and the palette gets "New goal from template…". The form is filled in and you can change anything before Plan it. If the template has items, the lead starts from them instead of planning from scratch.
- Templates show their own history: "used 4 times, usually $5-7, 2-3 h".

Stored in a new table `goal_templates` (`id`, `name`, `kind`, `description`, `finish_line`, `test_command`, `cap_usd`, `checkin_minutes`, `max_workers`, `lead_zone_id`, `worker_zone_id`, `worker_model`, `folder`, `items` JSON, `builtin`, `uses`, `created_at`, `updated_at`), and `goals.template_id` so its history can be counted. Templates join phone sync as computer-to-phone only.

## New routes

| Route | What it does |
|---|---|
| `GET /api/goals/:id` | Each item gains `estimate` `{lowMs, highMs, lowUsd, highUsd, basis: n, failShare}` or `{basis: n}` when there are too few; the goal gains `estimate` for the total |
| `POST /api/goals/estimate` | Estimate a plan before starting: `{kind, items:[{title, detail?}], model?, maxWorkers?}` |
| `GET /api/goals/summary?week=2026-W51` | The weekly summary of all goals (default: this week) |
| `GET /api/goals/:id/summary?week=` | The same for one goal |
| `GET /api/goal-templates`, `POST /api/goal-templates` | List; make one `{name, ...form fields, items?}` |
| `PATCH /api/goal-templates/:id`, `DELETE /api/goal-templates/:id` | Change, delete (built-in ones are refused) |
| `POST /api/goals/:id/template` | Save this goal as a template `{name, keepFolder?}` |
| `POST /api/goals` | Also takes `{templateId, params: {name: value}}`; fields given beside it win |

Settings `goalWeeklySummary`, `goalWeeklyAt` over `PATCH /api/settings/app_settings`, as every other setting.

## How agents may use it

- **Estimates and summaries: read-only for agents.** Any agent may read them. Nothing in them can be written.
- **Templates: an agent may list, make and change them**, and start a goal from one, under the same rules as `POST /api/goals` today (refused inside an automation step). **Deleting a template is yours only** (refused through `app_control`), so an agent can't remove one you made.
- The weekly notice is the app's own. Agents can't send it or change its text.

## Speed and resource cost

- An estimate is one query over finished items (a few thousand rows at most) and a word match in memory: under 5 ms, cached until the plan or history changes. Nothing is computed while a goal page is closed.
- The weekly summary is one grouped query: under 10 ms. One scheduled tick a week. No background loop, no model call, no network.
- Storage: about 100 bytes more per item; a template is a few KB.
- Recording `active_ms` is a clock read around each worker turn. No cost while running.

## Build plan

| Step | What | Worker hours |
|---|---|---|
| 1 | Record: migration 410 (new item columns, `goal_templates`, `goals.template_id`), timing around worker turns, a snapshot when an item ends, a one-off backfill, sync triggers | 3 |
| 2 | Estimates: the engine with tests (similar items, ranges, too little history), item and goal estimates in the view, `POST /api/goals/estimate`, the cap warning, the lead's planning line, the UI on items and the start form | 5 |
| 3 | Weekly summary: the query with tests, both routes, the strip on the Goals page and goal page, the weekly notice on the schedule clock, the `goals-week` widget, phone page | 5 |
| 4 | Templates: table, 5 built-ins, save-as, "From a template" in the form and palette, routes, `{{blanks}}`, phone sync | 5 |
| 5 | Docs (GOALS.md, API list), a mock end-to-end script (`pw/` in the harness) at 1600x1067 and 390 px, a T row | 3 |

**About 21 worker hours, about 8% of a weekly usage.** Steps 2, 3 and 4 depend only on step 1 and can run as three workers at once.

## Decisions for you

1. **Show a range, and only once 3 similar tasks have finished**; otherwise "No estimate yet"? *Recommended: yes. A wrong number is worse than none.*
2. **The summary is numbers only, built from the rows**, not a note written by a model? *Recommended: numbers only. Free, instant, and the same every time. A written note could come later as an option.*
3. **The weekly phone notice goes out Monday 8:00**, changeable, on by default? *Recommended: yes.*
4. **When the likely cost is over the cap, warn but don't block** the start? *Recommended: warn only. The cap already stops the goal.*
5. **The lead sees the estimates when it plans**? *Recommended: yes, so it can split big items and warn you early.*
6. **Agents may make and change templates, but only you may delete them**? *Recommended: yes.*
7. **These 5 built-in templates** (tests, feature, tidy-up, research, draft)? *Recommended: yes. More can come in skill packs later.*
