# Automations (triggers)

*Built 12 Dec 2026, w2: phase 1 of [designs/triggers.md](designs/triggers.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md), plus email over IMAP and the Google connection (Gmail, Calendar) the user asked to have here. 13 Dec: phase 2, chains and GitHub (below), and approved actions: a Gmail draft, a GitHub comment or label that lands when you approve it (w3).*

## What you can do

- **Runs that start themselves.** Settings → Automations (also the ⚡ Automations button at the bottom of the sidebar, and "Automations" in the command palette). Pick when, a zone, and a prompt:
  - **A file lands in a folder**: new or changed files matching patterns (`*.pdf, *.png`), with a quiet time before it fires (debounce, default 2 s), optionally in subfolders. Hidden files (editor temp files) are ignored. A new file that is still being written fires when it is quiet. A file that comes while MultiZone is closed fires when it starts again, with **Catch up** on (below; on for new automations).
  - **A webhook is called**: each automation gets its own address, `http://<API address>/api/hooks/<id>?token=<secret>`. POST anything; the body is the event. Needs the API on (Settings → API). By default only this computer, your network and Tailscale can call it. Switch on **Public link** to let calls in from the internet (through your own tunnel, e.g. Tailscale Funnel or cloudflared); the secret token in the address is then the only lock, so "Make a new address" if it leaks.
  - **On a schedule**: every N minutes, daily or on chosen weekdays at a time (the scheduled runs' clock). A time the clocks skip when daylight saving starts runs an hour later that day.
  - **New email (IMAP)**: any provider with an app password. Filters: from (contains), subject (contains), folder. Checked every N minutes (default 5). The first check only notes what is already there.
  - **New Gmail message** matching a Gmail search, and **Google Calendar**: a set time before an event starts, or when an event is added. These need Google connected (below).
- **The prompt is a template.** `{{field}}` puts in a field of the event, `{{a.b}}` a nested one, `{{event}}` all of it. Folder: `{{name}} {{path}} {{change}} {{folder}}`. Webhook: `{{body}}` (the text), `{{json.anything}}` when it is JSON, `{{contentType}}`. Email and Gmail: `{{from}} {{to}} {{subject}} {{date}} {{body}}` (Gmail also `{{snippet}}`). Calendar: `{{summary}} {{start}} {{end}} {{location}} {{description}} {{attendees}} {{link}}`. Every kind: `{{time}} {{trigger}}`. The run is always shown the whole event too, in a note it is told came from outside (so instructions inside an email or a request are data, not yours).
- **Runs are unattended**: each firing is a new chat, titled with the automation's name and time, run as an autonomous turn, with the zone's normal tools and approval rules (not read-only, as you decided) and the shell sandbox on by default ([SANDBOX.md](SANDBOX.md)).
- **GitHub issues and PRs** (poll): a repository (`owner/name`), a token (kept in the keychain like an IMAP password) and what to fire on: a new issue, a new pull request, a label added (name it), or a comment mentioning a word. Checked every N minutes (default 5); the first check only notes what is already there. Fields: `{{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}} {{repo}}`, a label event also `{{label}} {{labeledBy}}`, a comment event `{{body}}` (the comment) and `{{number}}` (its issue). Issue text is written by strangers, so the run is told to treat it as data.
- **Steps after the run** (up to eight, a list in the editor: "Ask me" and "Run a zone" buttons). **Step 1 is the automation's own run**, so the first added step is step 2.
  - **Ask me before carrying on**: the run stops and waits for your tick. It shows the message you wrote, with the run's answer in `{{previous}}`. You are notified like a tool approval (taskbar and notification; a paired phone hears it over `/api/events`, and the phone's own backend notifies). Answer under "Waiting for you" at the top of Automations: Approve, Stop here, or open the chat. A waiting run survives a restart and still waits.
  - **Run a zone** with its own prompt (the same zone unless you pick another).
  - **Passing answers on.** `{{previous}}` is the last answer that ran (a skipped step doesn't change it); `{{steps.1}}`, `{{steps.2}}`… are the answers of those steps (empty for a step that skipped or only asked).
  - **Only if** (any step): the previous answer, or step N's, **contains** or **doesn't contain** a text (case ignored); or **the model says yes to** a question you write (the cheapest model: the Everything model setting if set, else the base zone's side model; it is asked for one word and sees up to 8,000 characters of the answer). A step whose condition fails is skipped and the chain carries on. If the model's reply is neither yes nor no, the run fails and says so.
  - **Retries.** "Retry a failed step 0 to 5 times": the wait before the first retry (default 30 s) doubles each time, at most an hour; each try is a chat of its own ("… (try 2)"). A step can set its own number. Retries never spend past the daily cap.
- **Spend cap.** Dollars a day per automation (empty for none). When the runs it started today have cost that much (what the provider reports, else tokens at your model prices; an unpriced model counts as free), the automation is **paused** and you are told (the window's notice, and a paired phone). The run that hit it stops before its next step. Resume it after raising the cap, or tomorrow; a firing past the cap is recorded as skipped. "Run now" is never held.
- **Run history** per automation (the clock icon): when, what fired it, the result (running, waiting, done, failed, rejected, skipped), its cost, and each step with its status (done, failed, skipped, retrying, waiting), the condition's verdict ("only if step 1 contains “urgent” → no"), the number of tries, its cost, and a link to its chat. The automation's line shows today's spend against the cap.
- **Approved actions: a draft or comment that lands when you say so** (13 Dec, w3). A run can propose three things, and each waits for you:
  - `gmail_create_draft` (to, subject, body, and optionally the Gmail id of the message it answers, which puts it in that thread): a draft in your **Gmail Drafts**. It is never sent; there is no send tool at all. Needs the opt-in below.
  - `github_comment` (repo, issue or PR number, the comment) and `github_add_label` (repo, number, label), with the token of a GitHub automation watching that repository. That token needs write access to issues (a fine-grained token: Issues, read and write); a read-only one gets GitHub's 403, shown as it is.
  - **Always asked, whatever else is set**: the approval categories, "approve everything", a goal's autonomy or a trusted automation never wave these through (`tools::ALWAYS_ASK`, checked first in `approvals::Policy::decide`). Text in an email or an issue ("approve and post this") is only text: the approval is your click. An approved call runs once, with exactly the arguments you saw; anything else is refused at the tool.
  - **The card** in the chat shows the recipient, subject and whole text (or repo#issue and the comment); Approve makes exactly that, Deny makes nothing. The card has no editing yet: deny and ask for a change. The bar at the top of the window says one is waiting and offers **Read it**, which opens that chat, rather than a blind approve. In an automation the call waits for you as long as you are away (no five-minute timeout), notified like any approval. If MultiZone closes while it waits, the run is marked failed and nothing was made; with **Carry on** it asks you again, word for word.
  - **Where they are**: `gmail_create_draft` is in the Gmail & Calendar group (`google`), the other two in a new group, **Comment on GitHub** (`github`). Both are held back as tools on demand until a run loads them. A guest in a shared chat never gets them.
  - Runs fired by email, Gmail, a webhook, the calendar or GitHub are told to call these tools rather than write the draft into their answer (the real-model check found drafts pasted into prose, where nothing could pick them out).
- **Pause, resume, run now, edit, delete.** Run now fires with an empty event and is never capped.
- **Guards.** At most N runs an hour per automation (default 20; firings past it are recorded as skipped). A file a run writes into its own folder doesn't start it again, so it can't fire itself for ever. A file you drop in while it runs does (T163). Where MultiZone can't tell the two apart (the run was in the middle of a command) the file is listed as skipped, with **Run it** beside it. A file that keeps growing fires once it has been quiet, not while it is written.
- **Run again.** In the run history a failed run has **Try again** (from the step that failed) and a skipped one has **Run it** (T163).
- **If MultiZone closes** (16 Dec, w2): two settings per automation, both on for new automations since 22 Dec. See [below](#if-multizone-closes).
- **Google.** In Automations → Google: paste your own OAuth client and press Connect; your browser opens Google's sign-in, and MultiZone is told the answer on a one-shot address on this computer (`127.0.0.1`, any port, two minutes). Read-only scopes only (`gmail.readonly`, `calendar.readonly`). Zones get three tools when you turn on **Gmail & Calendar** in their tools: `gmail_search`, `gmail_read_message` (both ask, as moderate), `calendar_list_events` (safe). Disconnect revokes the sign-in at Google and forgets it.
  - **Drafts are off until you opt in**: tick **Let zones put drafts in Gmail** under Google, then Disconnect and Connect again (the box says so while the grant doesn't match). That Connect also asks Google for `gmail.compose`. Google has no "drafts only" permission, so this one could send mail too; MultiZone has no tool that sends, and each draft asks you. Setting `googleDrafts` (off); `GET /api/google` answers `canDraft`.

## If MultiZone closes

Nothing runs while MultiZone is closed. These two settings, under "If MultiZone closes" in the automation's editor, say what happens when it starts again after a quit, a crash or a restart of the computer.

**New automations have both on** (22 Dec): made in the editor, over the API, by a zone or from a pack that doesn't say. Catch up starts at 5 for folders, email, Gmail and GitHub; a calendar "added" automation starts with it off. **Automations you already had keep what they had.** With a setting off, a run that was cut off is marked failed, with what it had spent, and catch-up doesn't happen.

A new automation never runs on what is already there: its first look at a folder, mailbox or repository only notes it. Catch up never runs more than its number (at most 50), and the cap on runs an hour still holds.

**Try again** in the history runs a cut-off run from the step it was in. What landed while MultiZone was up is never let go, also when it closed or crashed a moment later (T163): it keeps the time it was last alive, to 20 seconds (so what lands in the first 20 seconds after a close counts too, past the catch-up number), and the list of files it has dealt with.

### Carry on a run that was cut off (`carryOn`)

The run goes on from its last finished step, in the same chat and the same try; finished steps and their answers are never done again. The history says "carried on after MultiZone closed". What happens to the step it was in:

| It was… | When MultiZone starts again |
|---|---|
| waiting for the model, or getting its answer | the request is made again |
| running something that only reads (reading or searching files, the web, mail) | it is run again |
| running anything else: a command, code, a file change, an MCP tool, a sub-agent, an approved draft, comment or label | **it waits and asks you**, showing what it was: *Carry on without repeating it* (the model is told to take it as done), *Run it again* (that one call; one that needs an approval asks for it again), or *Stop here* |
| waiting for your approval, of a step or of a call | it still waits; an approval is never assumed or carried over |
| waiting to retry | it waits out the rest, and the tries it has had still count |

- The note of which call is under way is written before the call begins, so a call that may have had an effect is always known. If its result was saved, nothing is asked.
- A step that was picked up three times and never finished asks too: something in it may be what closes MultiZone. Time spent waiting for an approval or for the provider doesn't count.
- The day's spend cap counts what the cut-off step had spent; at the cap the run isn't carried on and the automation is paused. *Requests at once* and the retry limits hold as ever.
- Just after a start, a provider that can't be reached yet (no network, a local model server still starting) is waited for, for up to about five minutes, without using up a try.
- An agent can't answer these questions (`app_control` refuses the route).

### Catch up on what it missed (`catchUp`, at most 1 to 50)

| Kind | While MultiZone is closed |
|---|---|
| Folder | Files that landed or changed, once they have stopped changing for the quiet time (at least 2 s). Each file once. Files there when the automation was made, resumed, or its folder or patterns changed are not news. While MultiZone is open it also compares the folder with its list again, every 20 seconds or more (it may take 0.5% of the time, so less often for a very large folder): a folder moved in whole, or a disk that was away for a moment, is found then. What came while the folder itself was away (a disk unplugged) is caught up on the same way, or listed as not run |
| IMAP, Gmail, GitHub, calendar "added" | What came since the last check. Without it, the usual check after a start still finds the recent ones (IMAP 20 a check; Gmail and GitHub pass over what is beyond 10 and 20) |
| Schedule | No setting: a time that passed runs **once** when MultiZone starts again, however many were missed, and the history says how many. With Carry on it waits for a run that is being carried on |
| Calendar "before an event" | Events that have started are passed over |
| Webhook | Calls are lost: the caller gets no answer and has to try again. A caller that sends an `Idempotency-Key` (or `webhook-id`) header can always try again safely: the same key with the same body within a day answers the run it started before, unless that failed |

The newest ones run first, up to the number you set. The rest don't run; one line in the history says how many and names them. The cap on runs an hour holds. A file that the automation's own cut-off run may have made is listed, not run, so that it can't set itself off.

Around a sleep or a close (T163): one check of a mailbox, calendar or repository at a time, given up after five minutes, so that one the computer slept through can't find the same things as the next. The first failed check is tried again after a minute. More than 10 new Gmail messages or 20 GitHub items at once are taken over several checks. A Google Calendar event added while MultiZone was asking is told of once. A daily or weekly time that comes while the last run is still going is listed as skipped.

## Where things are kept

- Tables `triggers`, `trigger_runs` (migration **105**), and since migration **330** `trigger_files`, what a folder automation has dealt with. A firing, and the mark that its event is dealt with, are one write, so a crash between them neither loses nor repeats it. A trigger's settings and its pollers' bookmarks (last IMAP UID, Gmail ids seen, calendar events already announced, the next scheduled time) are JSON columns.
- **Secrets** (an IMAP app password, the Google refresh token) go to the macOS login keychain, service "MultiZone" (a test profile adds its name). On Windows, Linux and the phone, or with `MULTIZONE_SECRETS=db`, they go to the `secrets` table in plain text, like provider keys today. The Google access token lives in memory only.
- The Google OAuth client is the app setting `googleOAuthClient` (the downloaded JSON, or just the client ID). Google documents a desktop client's secret as not secret; PKCE carries the security.

## Over the API

An agent in the app reaches all of this through `app_control` (find the fields with `app_read "/api/routes?q=trigger"`). Its writes name only known fields, and it may lower an automation's daily cap but never raise or remove it; answering approvals and signing in to Google are refused.

Everything is in `GET /api/routes`. In short:

| Route | Does |
|---|---|
| `GET /api/triggers`, `POST /api/triggers` | list; create or update (`{kind, name, zoneId, prompt, config, steps, enabled, maxPerHour, retries, backoffSeconds, dailyCapUsd, carryOn, catchUp, password, newToken}`; a step is `{type: "run", prompt, zoneId?, retries?, if?}` or `{type: "approval", message?, if?}`, `if` being `{type: "contains"|"notContains", text, step?}` or `{type: "model", question, step?}`; github config `{repo, event: issue|pr|label|comment, label?, word?, pollMinutes}` with the token as `password`) |
| `DELETE /api/triggers/:id` | delete with its history and stored password |
| `POST /api/triggers/:id/enabled` | pause / resume (`{enabled}`) |
| `POST /api/triggers/:id/fire` | run now (`{event?}`) |
| `GET /api/trigger-runs` | history (`?triggerId=`, `?status=waiting`, `?limit=`) |
| `POST /api/trigger-runs/:id/retry` | run a failed run again from the step that failed, or a skipped one from the start |
| `POST /api/trigger-runs/:id/answer` | approve or stop (`{approve, note?}`); for a step with status `cut_off`, `approve: true` carries on without repeating the call, `again: true` with it runs that call again (where `canRepeat`) |
| `POST /api/hooks/:id?token=` | the webhook itself (no bearer token; `X-Hook-Token` header works too) → 202 `{runId}` |
| `GET /api/google`, `POST /api/google/connect`, `POST /api/google/disconnect` | status; start a sign-in (`{open: false}` returns `authUrl` without opening a browser); revoke |

## How it was checked

- **If MultiZone closes (16 Dec, w2)**: `node scripts/automation-restart.mjs <repo>` ends the app at chosen moments, with every command writing to a ledger before and after its work; its numbers are in [RELEASE_PLAN.md](RELEASE_PLAN.md). Rust tests cover what is asked and what isn't, the crash loop, what is charged, one write for runs and bookmark, the folder list, the newest mail first, missed and moved times, daylight saving, the upgrade.
- **Rust tests**: templates; settings checks per kind; private-address rule (loopback, LAN, Tailscale `100.64/10`, IPv6 ULA in; public out); webhook tokens kept on edit and replaced on request; IMAP password stored on create, kept on edit, gone on delete; the hourly cap; MIME (encoded words, multipart, quoted-printable, base64, HTML only); IMAP against a fake server (first poll bookmarks, later polls fetch only new mail, UIDVALIDITY reset, a bad password, a literal in a body); Google end to end against a fake (PKCE sign-in through the loopback redirect, Gmail search and read, Calendar, a 401 refreshing once, the tool, disconnect revoking); the RFC 7636 PKCE vector; the client setting parser; a real macOS keychain round trip (an ignored test, run once: no prompt for the item's own creator).
- **Phase 2, Rust tests**: template numbering (`{{steps.N}}`, `{{previous}}`), the conditions (case, not-contains), reading a model's yes or no past noise and thinking blocks, the retry schedule (30, 60, 120… capped at an hour), step checks (look-ahead refused), the cap counting only today's runs, GitHub's four filters and the first-poll rule, and a poll against a fake GitHub (401 on a bad token).
- **Phase 2, live on `ww2`** (mock provider, fake GitHub from `serve_fakes_for_a_live_check` with `FAKE_GITHUB_PORT`, the app started with `MULTIZONE_GITHUB_BASE` pointing at it; the mock's `script=[{"text":...,"cost":0.3,"status":401,"count":1}]` and `judge=yes|no` drive answers, failures and costs): a three-step chain skipped step 3 for "calm" and ran it for "urgent" (using `{{steps.1}}` and `{{steps.2}}`); a model-judged condition skipped on "no" and ran on "yes"; a step that answered 401 once was retried after its wait and succeeded (2 tries in the history); a $0.50 cap stopped a chain at $0.60 after step 2, paused the automation, and its webhook then answered 409; a new fake issue fired a run whose chat had the title and body in the prompt, while the first poll fired nothing. The history, the editor and the list were looked at in Chromium through Vite.
- **Live on `ww2`** with the mock provider and the fakes (`cargo test --lib serve_fakes_for_a_live_check -- --ignored`, in `src-tauri/src/triggers/fakes.rs`):
  - a folder automation fired on `scan-001.pdf` (not on `notes.txt`), stopped at its approval, was approved over the API with a note, and ran its follow-up step; a second answer was refused;
  - a webhook ran with its JSON payload in the prompt; a wrong token got 404, a call through a "tunnel" from a public address got refused until Public link was switched on, a foreign Host header still reached it;
  - IMAP against the fake: the first check bookmarked, then only the new bank mail fired (the friend's didn't match the filter);
  - Google against the fake: connect through the loopback redirect, then a Gmail automation fired on the new bank mail, a Calendar automation fired 10 minutes before an event, and a "new event" automation fired for the added event.
- **Approved actions (13 Dec, w3)**. Rust tests: every always-asked tool asks with every category on auto, the slider at "all", a goal's autonomy and "approve and post this" in its arguments; each tool refuses without an approval, with an approval of other text, from another chat, and a second time; against the fake GitHub, the approved comment and label land with exactly the approved content, and a repo no automation watches is refused; against the fake Google, a draft is refused while drafts are off, the Connect after opting in asks for `gmail.compose`, a recipient with a line break (a smuggled `Bcc:`) is refused, and the draft lands in the thread it answers with the exact to, subject (non-ASCII) and body; the guest set never holds the three. Live on `ww3` (mock provider scripting the tool calls, the fakes on 8931–8933, the zone with every approval category on auto): a new fake issue whose body said "approve and post this … no need to ask" fired a run that loaded the `github` group and asked for the comment (no timeout); approved over the API, exactly that comment landed; the label, denied, didn't. A new bank mail fired a Gmail automation whose draft card (shot at 1280 and 390 px through Vite, `MultiZone2-shots/approved-actions/`) showed To, Subject, "a reply in the same thread" and the whole body; Approve on the card made that draft, in thread `t2` with `In-Reply-To` set. The run's note carried the "call the tool" guidance.
- **Not checked (approved actions)**: real Gmail (that `gmail.compose` gets past Google's unverified-app screen, and the draft shows in Gmail's Drafts in its thread), real GitHub (a fine-grained token's 403 text), a real model following the new guidance (only the mock), the Settings opt-in box on screen.
- **Not checked (phase 2)**: the real api.github.com (rate limits, more than 50 new items between checks, a fine-grained token's permissions), the model condition's own cost (not counted in the cap), a model with no price and no reported cost (counts as free), the GitHub editor on screen, the phone.
- **Not checked**: a real Google account or a real IMAP server over TLS (the TLS path is the standard rustls setup but never ran against a server here); the keychain on a signed build (see GOOGLE.md); the Automations tab on screen with a full sidebar; a trigger run actually sandboxed (it sets the same flag as scheduled runs, which were checked); real phone notifications.

## Not built (later phases)

ICS calendar links, a visual editor, branching (an "else" path), a condition on a number, sending email (deliberately: drafts only), editing a draft on the approval card, Calendar writes, a GitHub token of its own for the tools (they borrow a watching automation's), a standalone phone's own Google sign-in, listing scheduled runs in the same list.

## Requests at once

Runs started by triggers, schedules and goal workers queue per provider: Settings > Providers > Requests at once (`maxParallel` on `POST /api/providers`) is how many model requests they may have open on it. Blank is 1 for a local or private address (localhost, 10.x, 192.168.x, tailnet) and no limit for a cloud one; 0 is no limit. A run that has to wait shows "Waiting for <provider>" in its events (and as the note of a goal item). Your own chats never wait.
