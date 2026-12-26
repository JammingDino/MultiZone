# One Automations: schedules move into the automations

*23 Dec 2026, T242a. The user agreed that Schedules and Automations become one. This is the data and the engine. The page came on 26 Dec: Settings, Automations lists them all, and the name `schedules` still opens it.*

Every saved schedule is now a row of `triggers`, kind `schedule`, with `as_schedule = 1`. `/api/schedules` and `schedule_run` read and write those rows through the view `scheduled_runs`. One clock, one run history.

## Field by field

| Schedule field | Schedule before | Automation before | What happens |
|---|---|---|---|
| `id`, `name`, `prompt`, `zoneId`, `projectId`, `enabled`, `createdAt`, `updatedAt` | yes | yes | same column |
| `target`, `chatId` | new chat, or into one chat | always a new chat | new `chatId` for a clock or a folder (one started from outside always opens a new chat): its own run (step 1) goes into that chat; later steps keep chats of their own |
| `watchChatId` | the run is given the end of that chat | no | new `watchChatId` on every automation |
| `repeat: once`, `runAt` | yes | no | new `config.repeat: "once"` with `config.runAt`; it switches itself off as it fires |
| `runAt` with `interval` (start time) | first run then | first run one interval from now | new `config.runAt` on an interval |
| `intervalMinutes`, `timeOfDay`, `weekdays` | columns | in `config` | in `config` |
| `nextRunAt` | column | in `state` | in `state`, the same instant |
| `lastRunAt`, `lastChatId`, `lastError` | columns | run history | told from the run history; the last run before the move becomes its first line |
| `notice` | a skip, a wait, a deleted zone | no | new `notice` |
| `createdByChatId` | yes | no | new, read only |
| run name, steps, conditions, approvals, retries, cost, daily cap, cap an hour | no | yes | there for every row, at values that change nothing (no retries, no cap, 1000 an hour) |

## Behaviour by behaviour

| | Schedule before | Automation before | What happens |
|---|---|---|---|
| Missed while closed | one run at the next start | one run for all missed times | the same |
| Still going when due again | skipped, a notice | skipped, a line in the history | both, for a schedule |
| Weekly plan use over the limit you set | waits, stays due | runs | `config.waitForPlan`: on for every schedule, off for automations, settable |
| Closed in the middle of a run | said so; not carried on | carried on, or said so | `carryOn` is off for a schedule. A run into a chat you also use is never carried on by itself |
| Fields in the prompt (`{{x}}`) | sent as written | filled in | as each was, by `as_schedule` |
| The hidden note a run opens with | "sent by the scheduled run" | "sent by the trigger", with the event | as each was |
| Its zone is deleted | runs on the default zone, a notice | the run fails and says so | as each was |
| Its chat is deleted | the schedule goes too | (no chat before) | a schedule goes; an automation is switched off and says why |
| Clock or time zone changed | daily and weekly follow | also intervals, and never the same time twice | the automation's rule, for both |
| Unattended rules, approvals, the provider's queue | the same path | the same path | unchanged |
| Notification when a run finishes | the chat's | the chat's | unchanged |
| Goals' check-ins, the Monday summary | schedules with a job of their own | no | still so; an automation says which goal it is for (`goalId`) |
| A to-do made into a schedule | through `schedule::upsert` | no | unchanged |
| Sync to other devices | no | no | still no |
| Packs | no | yes | unchanged: a schedule is not offered |
| An agent may | make one that is on, with your approval of the tool | only make one that is off | as each was, by route. An agent can't turn on a schedule that was given steps, or take `waitForPlan` or a cap off one that is on |

## The move (migration 550)

- One transaction. Each row is copied with its id, its next run and its switch. A time that has passed stays due and runs once, as it would have; a time that has fired had already been moved on.
- A schedule whose id an automation already has gets `-schedule` after it (only possible for ids chosen over the API).
- The old table stays as `scheduled_runs_old`, read by nothing. A schedule deleted later is deleted there too. Drop it, and the trigger `schedule_gone`, in the first release after this one has been out for a week without a lost schedule. Before the update the app also copies the whole database, as for every update.

## Who sees what

- `GET /api/schedules`: the schedules, in the shape they had. `GET /api/triggers` and `GET /api/trigger-runs`: the automations, as before; with `?all=true` the schedules too. Any one of them can be read, changed, run and deleted by id under `/api/triggers`.
- **An older phone app** keeps working: it calls `/api/schedules` on the computer, and those routes and shapes are the same. Its own schedules live on the phone, in its own database, until it is updated; schedules never synced.
- An older app that saves an automation leaves out `chatId` and `watchChatId`: left out means kept, empty means none.
