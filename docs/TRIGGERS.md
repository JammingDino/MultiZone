# Automations (triggers)

*Built 12 Dec 2026, w2: phase 1 of [designs/triggers.md](designs/triggers.md), on the user's answers in [DECISIONS.md](designs/DECISIONS.md), plus email over IMAP and the Google connection (Gmail, Calendar) the user asked to have here.*

## What you can do

- **Runs that start themselves.** Settings → Automations (also the ⚡ Automations button at the bottom of the sidebar, and "Automations" in the command palette). Pick when, a zone, and a prompt:
  - **A file lands in a folder**: new or changed files matching patterns (`*.pdf, *.png`), with a quiet time before it fires (debounce, default 2 s), optionally in subfolders. Hidden files (editor temp files) are ignored.
  - **A webhook is called**: each automation gets its own address, `http://<API address>/api/hooks/<id>?token=<secret>`. POST anything; the body is the event. Needs the API on (Settings → API). By default only this computer, your network and Tailscale can call it. Switch on **Public link** to let calls in from the internet (through your own tunnel, e.g. Tailscale Funnel or cloudflared); the secret token in the address is then the only lock, so "Make a new address" if it leaks.
  - **On a schedule**: every N minutes, daily or on chosen weekdays at a time (the scheduled runs' clock).
  - **New email (IMAP)**: any provider with an app password. Filters: from (contains), subject (contains), folder. Checked every N minutes (default 5). The first check only notes what is already there.
  - **New Gmail message** matching a Gmail search, and **Google Calendar**: a set time before an event starts, or when an event is added. These need Google connected (below).
- **The prompt is a template.** `{{field}}` puts in a field of the event, `{{a.b}}` a nested one, `{{event}}` all of it. Folder: `{{name}} {{path}} {{change}} {{folder}}`. Webhook: `{{body}}` (the text), `{{json.anything}}` when it is JSON, `{{contentType}}`. Email and Gmail: `{{from}} {{to}} {{subject}} {{date}} {{body}}` (Gmail also `{{snippet}}`). Calendar: `{{summary}} {{start}} {{end}} {{location}} {{description}} {{attendees}} {{link}}`. Every kind: `{{time}} {{trigger}}`. The run is always shown the whole event too, in a note it is told came from outside (so instructions inside an email or a request are data, not yours).
- **Runs are unattended**: each firing is a new chat, titled with the automation's name and time, run as an autonomous turn, with the zone's normal tools and approval rules (not read-only, as you decided) and the shell sandbox on by default ([SANDBOX.md](SANDBOX.md)).
- **Steps after the run** (up to five; the editor offers the two common ones):
  - **Ask me before carrying on**: the run stops and waits for your tick. It shows the message you wrote, with the run's answer in `{{previous}}`. You are notified like a tool approval (taskbar and notification; a paired phone hears it over `/api/events`, and the phone's own backend notifies). Answer under "Waiting for you" at the top of Automations: Approve, Stop here, or open the chat. A waiting run survives a restart.
  - **Then run another zone** with its own prompt, `{{previous}}` being the first run's answer.
- **Run history** per automation (the clock icon): when, what fired it, the result (running, waiting, done, failed, rejected, skipped), and a link to each step's chat.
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
| `GET /api/triggers`, `POST /api/triggers` | list; create or update (`{kind, name, zoneId, prompt, config, steps, enabled, maxPerHour, password, newToken}`) |
| `DELETE /api/triggers/:id` | delete with its history and stored password |
| `POST /api/triggers/:id/enabled` | pause / resume (`{enabled}`) |
| `POST /api/triggers/:id/fire` | run now (`{event?}`) |
| `GET /api/trigger-runs` | history (`?triggerId=`, `?status=waiting`, `?limit=`) |
| `POST /api/trigger-runs/:id/answer` | approve or stop (`{approve, note?}`) |
| `POST /api/hooks/:id?token=` | the webhook itself (no bearer token; `X-Hook-Token` header works too) → 202 `{runId}` |
| `GET /api/google`, `POST /api/google/connect`, `POST /api/google/disconnect` | status; start a sign-in (`{open: false}` returns `authUrl` without opening a browser); revoke |

## How it was checked

- **Rust tests**: templates; settings checks per kind; private-address rule (loopback, LAN, Tailscale `100.64/10`, IPv6 ULA in; public out); webhook tokens kept on edit and replaced on request; IMAP password stored on create, kept on edit, gone on delete; the hourly cap; MIME (encoded words, multipart, quoted-printable, base64, HTML only); IMAP against a fake server (first poll bookmarks, later polls fetch only new mail, UIDVALIDITY reset, a bad password, a literal in a body); Google end to end against a fake (PKCE sign-in through the loopback redirect, Gmail search and read, Calendar, a 401 refreshing once, the tool, disconnect revoking); the RFC 7636 PKCE vector; the client setting parser; a real macOS keychain round trip (an ignored test, run once: no prompt for the item's own creator).
- **Live on `ww2`** with the mock provider and the fakes (`cargo test --lib serve_fakes_for_a_live_check -- --ignored`, in `src-tauri/src/triggers/fakes.rs`):
  - a folder automation fired on `scan-001.pdf` (not on `notes.txt`), stopped at its approval, was approved over the API with a note, and ran its follow-up step; a second answer was refused;
  - a webhook ran with its JSON payload in the prompt; a wrong token got 404, a call through a "tunnel" from a public address got refused until Public link was switched on, a foreign Host header still reached it;
  - IMAP against the fake: the first check bookmarked, then only the new bank mail fired (the friend's didn't match the filter);
  - Google against the fake: connect through the loopback redirect, then a Gmail automation fired on the new bank mail, a Calendar automation fired 10 minutes before an event, and a "new event" automation fired for the added event.
- **Not checked**: a real Google account or a real IMAP server over TLS (the TLS path is the standard rustls setup but never ran against a server here); the keychain on a signed build (see GOOGLE.md); the Automations tab on screen with a full sidebar; a trigger run actually sandboxed (it sets the same flag as scheduled runs, which were checked); real phone notifications.

## Not built (later phases)

Chains with conditions and retries, GitHub triggers, ICS calendar links, a daily spend cap per automation, a visual editor, Gmail send/drafts and Calendar writes, a standalone phone's own Google sign-in, listing scheduled runs in the same list.
