# Automations (triggers)

*Built 12 Dec 2026, w2: phase 1 of [designs/triggers.md](designs/triggers.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md), plus email over IMAP and the Google connection (Gmail, Calendar) the user asked to have here. 13 Dec: phase 2, chains and GitHub (below).*

## What you can do

- **Runs that start themselves.** Settings → Automations (also the ⚡ Automations button at the bottom of the sidebar, and "Automations" in the command palette). Pick when, a zone, and a prompt:
  - **A file lands in a folder**: new or changed files matching patterns (`*.pdf, *.png`), with a quiet time before it fires (debounce, default 2 s), optionally in subfolders. Hidden files (editor temp files) are ignored.
  - **A webhook is called**: each automation gets its own address, `http://<API address>/api/hooks/<id>?token=<secret>`. POST anything; the body is the event. Needs the API on (Settings → API). By default only this computer, your network and Tailscale can call it. Switch on **Public link** to let calls in from the internet (through your own tunnel, e.g. Tailscale Funnel or cloudflared); the secret token in the address is then the only lock, so "Make a new address" if it leaks.
  - **On a schedule**: every N minutes, daily or on chosen weekdays at a time (the scheduled runs' clock).
  - **New email (IMAP)**: any provider with an app password. Filters: from (contains), subject (contains), folder. Checked every N minutes (default 5). The first check only notes what is already there.
  - **New Gmail message** matching a Gmail search, and **Google Calendar**: a set time before an event starts, or when an event is added. These need Google connected (below).
- **The prompt is a template.** `{{field}}` puts in a field of the event, `{{a.b}}` a nested one, `{{event}}` all of it. Folder: `{{name}} {{path}} {{change}} {{folder}}`. Webhook: `{{body}}` (the text), `{{json.anything}}` when it is JSON, `{{contentType}}`. Email and Gmail: `{{from}} {{to}} {{subject}} {{date}} {{body}}` (Gmail also `{{snippet}}`). Calendar: `{{summary}} {{start}} {{end}} {{location}} {{description}} {{attendees}} {{link}}`. Every kind: `{{time}} {{trigger}}`. The run is always shown the whole event too, in a note it is told came from outside (so instructions inside an email or a request are data, not yours).
- **Runs are unattended**: each firing is a new chat, titled with the automation's name and time, run as an autonomous turn, with the zone's normal tools and approval rules (not read-only, as you decided) and the shell sandbox on by default ([SANDBOX.md](SANDBOX.md)).
- **GitHub issues and PRs** (poll): a repository (`owner/name`), a token (kept in the keychain like an IMAP password) and what to fire on: a new issue, a new pull request, a label added (name it), or a comment mentioning a word. Checked every N minutes (default 5); the first check only notes what is already there. Fields: `{{kind}} {{number}} {{title}} {{body}} {{url}} {{author}} {{labels}} {{repo}}`, a label event also `{{label}} {{labeledBy}}`, a comment event `{{body}}` (the comment) and `{{number}}` (its issue). Issue text is written by strangers, so the run is told to treat it as data.
- **Steps after the run** (up to eight, a list in the editor: "Ask me" and "Run a zone" buttons). **Step 1 is the automation's own run**, so the first added step is step 2.
  - **Ask me before carrying on**: the run stops and waits for your tick. It shows the message you wrote, with the run's answer in `{{previous}}`. You are notified like a tool approval (taskbar and notification; a paired phone hears it over `/api/events`, and the phone's own backend notifies). Answer under "Waiting for you" at the top of Automations: Approve, Stop here, or open the chat. A waiting run survives a restart.
  - **Run a zone** with its own prompt (the same zone unless you pick another).
  - **Passing answers on.** `{{previous}}` is the last answer that ran (a skipped step doesn't change it); `{{steps.1}}`, `{{steps.2}}`… are the answers of those steps (empty for a step that skipped or only asked).
  - **Only if** (any step): the previous answer, or step N's, **contains** or **doesn't contain** a text (case ignored); or **the model says yes to** a question you write (the cheapest model: the Everything model setting if set, else the base zone's side model; it is asked for one word and sees up to 8,000 characters of the answer). A step whose condition fails is skipped and the chain carries on. If the model's reply is neither yes nor no, the run fails and says so.
  - **Retries.** "Retry a failed step 0 to 5 times": the wait before the first retry (default 30 s) doubles each time, at most an hour; each try is a chat of its own ("… (try 2)"). A step can set its own number. Retries never spend past the daily cap.
- **Spend cap.** Dollars a day per automation (empty for none). When the runs it started today have cost that much (what the provider reports, else tokens at your model prices; an unpriced model counts as free), the automation is **paused** and you are told (the window's notice, and a paired phone). The run that hit it stops before its next step. Resume it after raising the cap, or tomorrow; a firing past the cap is recorded as skipped. "Run now" is never held.
- **Run history** per automation (the clock icon): when, what fired it, the result (running, waiting, done, failed, rejected, skipped), its cost, and each step with its status (done, failed, skipped, retrying, waiting), the condition's verdict ("only if step 1 contains “urgent” → no"), the number of tries, its cost, and a link to its chat. The automation's line shows today's spend against the cap.
- **Pause, resume, run now, edit, delete.** Run now fires with an empty event and is never capped.
- **Guards.** At most N runs an hour per automation (default 20; firings past it are recorded as skipped). A folder automation ignores changes while its own run is going, so a run that writes into its folder doesn't fire itself forever.
- **Google.** In Automations → Google: paste your own OAuth client and press Connect; your browser opens Google's sign-in, and MultiZone is told the answer on a one-shot address on this computer (`127.0.0.1`, any port, two minutes). Read-only scopes only (`gmail.readonly`, `calendar.readonly`). Zones get three tools when you turn on **Gmail & Calendar** in their tools: `gmail_search`, `gmail_read_message` (both ask, as moderate), `calendar_list_events` (safe). Disconnect revokes the sign-in at Google and forgets it.

## Where things are kept

- Tables `triggers`, `trigger_runs` (migration **105**). A trigger's settings and its pollers' bookmarks (last IMAP UID, Gmail ids seen, calendar events already announced, the next scheduled time) are JSON columns.
- **Secrets** (an IMAP app password, the Google refresh token) go to the macOS login keychain, service "MultiZone" (a test profile adds its name). On Windows, Linux and the phone, or with `MULTIZONE_SECRETS=db`, they go to the `secrets` table in plain text, like provider keys today. The Google access token lives in memory only.
- The Google OAuth client is the app setting `googleOAuthClient` (the downloaded JSON, or just the client ID). Google documents a desktop client's secret as not secret; PKCE carries the security.

## Over the API

Everything is in `GET /api/routes`. In short:

| Route | Does |
|---|---|
| `GET /api/triggers`, `POST /api/triggers` | list; create or update (`{kind, name, zoneId, prompt, config, steps, enabled, maxPerHour, retries, backoffSeconds, dailyCapUsd, password, newToken}`; a step is `{type: "run", prompt, zoneId?, retries?, if?}` or `{type: "approval", message?, if?}`, `if` being `{type: "contains"|"notContains", text, step?}` or `{type: "model", question, step?}`; github config `{repo, event: issue|pr|label|comment, label?, word?, pollMinutes}` with the token as `password`) |
| `DELETE /api/triggers/:id` | delete with its history and stored password |
| `POST /api/triggers/:id/enabled` | pause / resume (`{enabled}`) |
| `POST /api/triggers/:id/fire` | run now (`{event?}`) |
| `GET /api/trigger-runs` | history (`?triggerId=`, `?status=waiting`, `?limit=`) |
| `POST /api/trigger-runs/:id/answer` | approve or stop (`{approve, note?}`) |
| `POST /api/hooks/:id?token=` | the webhook itself (no bearer token; `X-Hook-Token` header works too) → 202 `{runId}` |
| `GET /api/google`, `POST /api/google/connect`, `POST /api/google/disconnect` | status; start a sign-in (`{open: false}` returns `authUrl` without opening a browser); revoke |

## How it was checked

- **Rust tests**: templates; settings checks per kind; private-address rule (loopback, LAN, Tailscale `100.64/10`, IPv6 ULA in; public out); webhook tokens kept on edit and replaced on request; IMAP password stored on create, kept on edit, gone on delete; the hourly cap; MIME (encoded words, multipart, quoted-printable, base64, HTML only); IMAP against a fake server (first poll bookmarks, later polls fetch only new mail, UIDVALIDITY reset, a bad password, a literal in a body); Google end to end against a fake (PKCE sign-in through the loopback redirect, Gmail search and read, Calendar, a 401 refreshing once, the tool, disconnect revoking); the RFC 7636 PKCE vector; the client setting parser; a real macOS keychain round trip (an ignored test, run once: no prompt for the item's own creator).
- **Phase 2, Rust tests**: template numbering (`{{steps.N}}`, `{{previous}}`), the conditions (case, not-contains), reading a model's yes or no past noise and thinking blocks, the retry schedule (30, 60, 120… capped at an hour), step checks (look-ahead refused), the cap counting only today's runs, GitHub's four filters and the first-poll rule, and a poll against a fake GitHub (401 on a bad token).
- **Phase 2, live on `ww2`** (mock provider, fake GitHub from `serve_fakes_for_a_live_check` with `FAKE_GITHUB_PORT`, the app started with `MULTIZONE_GITHUB_BASE` pointing at it; the mock's `script=[{"text":...,"cost":0.3,"status":401,"count":1}]` and `judge=yes|no` drive answers, failures and costs): a three-step chain skipped step 3 for "calm" and ran it for "urgent" (using `{{steps.1}}` and `{{steps.2}}`); a model-judged condition skipped on "no" and ran on "yes"; a step that answered 401 once was retried after its wait and succeeded (2 tries in the history); a $0.50 cap stopped a chain at $0.60 after step 2, paused the automation, and its webhook then answered 409; a new fake issue fired a run whose chat had the title and body in the prompt, while the first poll fired nothing. The history, the editor and the list were looked at in Chromium through Vite.
- **Live on `ww2`** with the mock provider and the fakes (`cargo test --lib serve_fakes_for_a_live_check -- --ignored`, in `src-tauri/src/triggers/fakes.rs`):
  - a folder automation fired on `scan-001.pdf` (not on `notes.txt`), stopped at its approval, was approved over the API with a note, and ran its follow-up step; a second answer was refused;
  - a webhook ran with its JSON payload in the prompt; a wrong token got 404, a call through a "tunnel" from a public address got refused until Public link was switched on, a foreign Host header still reached it;
  - IMAP against the fake: the first check bookmarked, then only the new bank mail fired (the friend's didn't match the filter);
  - Google against the fake: connect through the loopback redirect, then a Gmail automation fired on the new bank mail, a Calendar automation fired 10 minutes before an event, and a "new event" automation fired for the added event.
- **Not checked (phase 2)**: the real api.github.com (rate limits, more than 50 new items between checks, a fine-grained token's permissions), a retry wait or condition across an app restart (a run the app closed on is marked failed), the model condition's own cost (not counted in the cap), a model with no price and no reported cost (counts as free), the GitHub editor on screen, the phone.
- **Not checked**: a real Google account or a real IMAP server over TLS (the TLS path is the standard rustls setup but never ran against a server here); the keychain on a signed build (see GOOGLE.md); the Automations tab on screen with a full sidebar; a trigger run actually sandboxed (it sets the same flag as scheduled runs, which were checked); real phone notifications.

## Not built (later phases)

ICS calendar links, a visual editor, branching (an "else" path), a condition on a number, waiting out a retry across a restart, Gmail send/drafts and Calendar writes, a standalone phone's own Google sign-in, listing scheduled runs in the same list.
