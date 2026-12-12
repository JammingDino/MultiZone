# Decisions on the seven designs (the user, 12 Dec 2026)

Ticked = agreed as written. Unticked = not agreed; the line under it is the plan instead. Build in the README's order.

## Shell sandbox and computer use
- Agreed: macOS first, network on; fix the "sandboxed" wording on `execute_code`.
- Agreed: sandbox on by default for unattended runs (goals, schedules, triggers, compete), off in ordinary chats, a switch for each.
- Agreed: phase 2 drives the user's own Chrome/Edge in a throwaway profile, no Docker.
- Not agreed: "always ask before submitting a form, signing in or paying, even unattended". Plan: these follow the normal approval rules and the zone's settings (configurable per zone and over the API), with no hard-wired extra prompt. Default the setting to ask in ordinary chats.

## Goals (long projects)
- Agreed: called "Goals".
- Agreed: phase 1 is code (a git folder, workers in their own copies); non-code goals in phase 2.
- Not agreed: a required spending cap. Plan: a cap is offered and suggested, but unlimited is allowed.
- Not agreed: risky commands waiting for a tick until the sandbox ships. Plan: Goals run autonomously; the sandbox is built first so this rarely matters.

## Triggers and workflows
- Agreed: folder, webhook and schedule triggers first, with approval steps and run history.
- Agreed: email over IMAP with an app password first.
- The user added: **put the Google connections (Gmail, Calendar) in here, and do as much of that autonomously as possible.** See GOOGLE.md for the earlier plan.
- Not agreed: read-only tools unless a trigger is trusted. Plan: triggered runs get the zone's normal tools and approval rules.
- Approved actions: Gmail drafts (not send), GitHub comment and label; always asks. (13 Dec, w3; [TRIGGERS.md](../TRIGGERS.md).)
- Not agreed: webhooks only on this computer / network / Tailscale. Plan: local and Tailscale by default, with an optional public link (secret URL token) the user can switch on.

## Second brain
- All agreed: local embeddings only (full-text without one); every chat in by default with per-project/per-chat opt-out, locked chats never; background extraction of decisions and to-dos by the cheapest or local model; a standalone phone asks the computer's index.

## Meeting and lab notebook
- Agreed: transcribe on the computer's own Whisper by default; cloud only if picked.
- Agreed: keep the audio, with "delete audio, keep notes".
- Not agreed: no speaker names in phase 1. Plan: speaker names (diarisation) in phase 1.
- Not agreed: to-dos stay on the board. Plan: to-dos also become reminders/notifications (phone and computer).

## Live sharing
- All agreed: network and Tailscale only in phase 1; guest-safe tools; the user pays with a daily cap per guest; chats first, then boards with cursors.

## Sharing zones, web and iPhone apps
- Agreed: the library is a GitHub repo the user controls.
- Not agreed: installs that bring MCP servers or scripts always ask, skills arrive off. Plan: installs show what's included but don't block on a prompt; skills arrive on. (Revisit if third-party libraries are added.)
- Not agreed: iPhone only after phases 1–2 (Xcode + Apple Developer Program). Plan: undecided; don't start the iPhone app or spend money until the user says so.
- Not agreed: park family/team accounts. Plan: family/team accounts with shared budgets are in scope (a later phase).

## How to work
- If the user doesn't answer a question within 20 minutes, assume they're away: take the recommended option, note it, keep working.
