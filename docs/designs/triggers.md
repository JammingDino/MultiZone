# Triggers and workflows

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes.*

## What you get

- **Runs that start themselves** when something happens: a file lands in a folder ("OCR new scans and file them"), a webhook fires (any app or script can call one), a GitHub issue opens ("draft a fix in a worktree and ask me"), an email arrives ("summarise bank mail to my phone"), a calendar event is near ("brief me 15 minutes before").
- **Steps in a chain.** Zone A, then zone B with A's output, with an **approval step** that waits for your tick on the phone before anything is sent or changed.
- **A run history** you can read: every firing, what set it off, each step's chat, the cost and the outcome. Re-run, pause, or turn a trigger off from it.
- Schedules become one kind of trigger, so everything that runs on its own is in one list.

## How it fits what exists

Reused:
- **Scheduled runs** (`schedule.rs`): a trigger is a schedule with a different "when". It fires through `run_send_entry`, the same path as a typed message, so tools, approvals, sub-agents and Stop all work.
- **Saved runs** (`runs.rs`): a step's prompt is a saved-run template, with the event filled into its parameters (`{{file}}`, `{{subject}}`, `{{issue.body}}`).
- **The file watcher** (`knowledge/watcher.rs`, a debounced `notify` watcher) for folder triggers.
- **The HTTP API** (axum) for webhooks, and the phone pairing for who may reach it.
- **`ask_user` cards, approvals and phone notifications** for approval steps.
- **Google design** ([GOOGLE.md](../GOOGLE.md), 1.2.x) for Gmail and Calendar sign-in, when built.

New:
- Tables `triggers` (kind, settings, enabled), `workflow_steps` (zone or saved run, approval, condition), `trigger_runs` and their step results.
- `POST /api/hooks/:id` with a secret per hook.
- Pollers for GitHub (a token, every few minutes; GitHub's own webhooks would need a public address), email over IMAP, and calendar feeds (an ICS link needs no sign-in).
- A **Runs** pane, with entry points in the sidebar, the palette and Settings → Schedules (renamed "Automations").

## Phases

1. **Folder, webhook and schedule triggers, one step plus an optional approval** (about 1.5 weeks). Run history pane, everything over the API.
2. **Chains** (about 1 week). Several steps, outputs passed on, a simple condition ("only if the summary says urgent"), retries; GitHub issues and PRs by polling.
3. **Email and calendar** (about 1.5 weeks). IMAP with an app password and ICS links first; Gmail and Google Calendar when GOOGLE.md is built.
4. **A visual editor** on a board, later, if lists turn out hard to read.

## Risks and costs

- **Loops.** A run that writes into its own watched folder fires itself forever. Each trigger ignores its own writes and has a cap on runs per hour.
- **Money.** A noisy trigger (a busy inbox) can cost a lot. Each trigger has a daily spend cap; a run past it waits for your tick.
- **Untrusted text.** Email and issue bodies are written by strangers and can carry instructions. Triggered runs start with read-only tools; anything that writes, sends or runs a command asks first, unless you mark the trigger trusted.
- **Exposure.** Webhooks answer only on your computer, your network or your Tailscale, never the open internet, and each needs its secret.
- **Privacy.** An email's text goes to whichever model runs the step; pick a local model for private mail.
- **Passwords.** An IMAP app password is stored in the OS keychain, never in the database.

## Decisions for you

1. **Phase 1 is folder, webhook and schedule triggers with approvals**; GitHub, email and calendar come after? *Recommended: yes.*
2. **Email first over IMAP with an app password** (any provider, no Google setup), Gmail sign-in later? *Recommended: yes.*
3. **Triggered runs get read-only tools by default**, and writing, sending or commands ask on your phone unless you mark a trigger trusted? *Recommended: yes.*
4. **Webhooks reachable only from your computer, network and Tailscale**, no public link? *Recommended: yes.*
