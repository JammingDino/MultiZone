# Long projects: give MultiZone a goal that takes days

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes.*

## What you get

- **Type a goal, a folder and a budget** ("get the phone app to parity with the desktop, 15% of this week"). MultiZone writes a plan of tasks; you edit it and press Start.
- **Workers build in their own copies.** Each task runs as a sub-agent in its own git worktree (or a folder copy for non-code work), on the cheapest zone that fits. A coordinator merges finished work, runs your check command, and hands out the next task.
- **It paces itself.** It spends to a line (dollars for API keys, % of the week for Claude Code and Codex plans), stops tidily before the cap, and picks up again after a usage reset.
- **Check-ins on a clock** post a short "what changed for you" update, and notify your phone.
- **A review page you tick on the phone.** Dated cards, each with a 1-10 rating, Done / Looks good ticks, a comment, and "Your call" questions. Your answers go into the next check-in, so the plan follows them.

This is the coordinator workflow you run today in Claude Code (the `long-agent-runs` skill), built into the app.

## How it fits what exists

Reused, mostly as is:
- **Copies:** Compete already makes a copy per candidate (APFS clone, else a detached git worktree, else a plain copy) and diffs it against a recorded base (`compete/mod.rs`).
- **Workers:** sub-agent chats (`tools/subchat.rs`), one-off sub-agents, the lead check-in (`consult_lead`, LEADER_WORKER.md) and the reviewer.
- **Plan:** the plan tool and plan mode with its editable, approvable steps (`plans.rs`).
- **Clock and pacing:** scheduled runs (`schedule.rs`, fired through the same path as a typed message), auto-resume after a usage limit (`limit_resume.rs`), the plan meter and usage history (`usage_history.rs`).
- **Asking you:** `ask_user` cards that pause a turn (`questions.rs`), attention panels, phone notifications (`phone_notify.rs`), the paired phone (it sees everything the desktop does).

New:
- A **Goal** (tables `goals`, `goal_tasks`, `goal_cards`): the goal text, folder, base branch, budget, check-in schedule, and the cards with their ratings, ticks and comments.
- A **coordinator turn**: a chat on the goal, woken by its schedule and by "worker finished". It reads the board of tasks, merges a finished worker's branch into the goal branch, runs the check, writes a card, and starts the next worker. Conflicts go back to a worker as a task.
- A **Goal pane** (desktop and phone layout): the task list with status badges, the cards, and the spend line. Entry points: the New chat row, the command palette, the home screen.
- Routes for all of it, so an outside agent (or Claude Code) can drive a goal over the API.

## Phases

1. **Code goals, one or two workers at a time** (about 2 weeks). Git folders only. Plan, copies, merge, check command, budget stop, check-ins, the Goal pane with cards and ticks feeding the next check-in. Desktop and paired phone.
2. **Non-code goals and more workers** (about 1-2 weeks). Folder copies with a review-and-apply step (the existing diff review), up to N workers in parallel, a model chosen per task (including a local model), disk guard.
3. **The standalone phone** (about 1 week). Goals and cards join phone sync, so you can tick cards away from home and the computer picks them up.
4. **Learning** (about 1 week). Time estimates per task from history, a weekly summary, templates for common goals.

## Risks and costs

- **Money.** An unattended run can burn a week's plan. Every goal needs a cap; the run stops before it and says so on a card.
- **Unattended commands.** Workers run shell commands while you sleep. Until the shell sandbox lands (computer-use.md, phase 1), anything outside the approval allow list waits for your tick.
- **Disk.** Worktrees plus build folders filled the 460 GB disk on 10 Dec. Workers prune build folders, and no worker starts under a free-space floor (default 30 GB).
- **Your branches.** A goal never pushes and never touches main; it ends with a branch for you to merge.
- **Privacy.** All local; cloud models see only what workers send them, as today.

## Decisions for you

1. **Call it "Goals"**, since "Projects" already means a folder of chats? *Recommended: yes.*
2. **Phase 1 is code-only** (a git folder), with non-code goals in phase 2? *Recommended: yes.*
3. **A cap is required on every goal**, no unlimited option? *Recommended: yes.*
4. **Until the sandbox ships, shell commands off the allow list wait for your tick** on the review page? *Recommended: yes.*
