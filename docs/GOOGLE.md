# Gmail and Google Calendar connector

## Built (12 Dec 2026, w2), and the one thing you have to do

**Your one step:** make a Google OAuth client of type "Desktop app" and paste its downloaded JSON into **Settings → Connections**, under **Gmail & Calendar** (the same form is in Settings → Automations), then press **Connect Google**. About five minutes, once. The steps, also in the app under "First, make a Google client":

1. console.cloud.google.com → create a project (any name).
2. APIs & Services → Library → enable **Gmail API** and **Google Calendar API**.
3. OAuth consent screen (Google Auth Platform): User type **External**; app name and your email. Under Audience either add your Gmail address as a test user, or press **Publish app** (recommended: in "Testing" Google expires the sign-in after 7 days). It stays unverified; that is fine for your own use.
4. Clients (Credentials) → Create OAuth client ID → **Desktop app** → Create → **Download JSON**.
5. Paste the whole file into the field, press Connect, sign in, and at "Google hasn't verified this app" choose Advanced → Go to (your app).

Everyone you share the app with does the same with their own client (option B below), or you give them yours and add them as test users (up to 100).

What was built, following this design with option B and read-only scopes first:

- Sign-in: system browser, PKCE (S256), `state`, a one-shot loopback listener on `127.0.0.1:<random port>` that closes after two minutes; `access_type=offline`, `prompt=consent`, `include_granted_scopes`. Scopes `openid email gmail.readonly calendar.readonly`; what Google granted is read back from the token answer and shown.
- Tokens: the refresh token in the macOS keychain (`security-framework`, already in the tree), service "MultiZone"; the access token in memory, refreshed a minute before expiry or after a 401; `invalid_grant` marks "Reconnect" once and forgets the token. Disconnect calls Google's revoke. Elsewhere than macOS the token falls back to the `secrets` table (stated in TRIGGERS.md); the phone-keystore sealing is still to come.
- The client is one setting, `googleOAuthClient` (the JSON, or just the client ID).
- Tools for zones (tool group "Gmail & Calendar", id `google`): `gmail_search`, `gmail_read_message` (moderate, results marked untrusted, 30,000-character cap), `calendar_list_events` (safe).
- Triggers: new Gmail matching a search, an event starting within N minutes, an event added ([TRIGGERS.md](TRIGGERS.md)).
- Checked against a fake Google (`src-tauri/src/triggers/fakes.rs`): unit test of the whole flow, and live on a test instance. **Not checked against real Google**: the exact console wording, the unverified-app screen, whether Google requires `client_secret` for this client type (we send it when the JSON has one), and the keychain prompt on an unsigned rebuild.
- **Gmail drafts (13 Dec, w3):** `gmail_create_draft` puts a draft in your Gmail Drafts; it never sends, and there is no send tool. Off until you tick **Let zones draft Gmail, each draft for your approval** in Settings → Automations → Google (setting `googleDrafts`), then **Disconnect and Connect again**: that Connect adds `gmail.compose`, which Google treats like the other Gmail scopes (restricted; fine for your own unverified client). Google has no draft-only scope, so `compose` could send too; "drafts, never send" is our rule, as section 3 planned. Every draft asks, whatever the approval settings or an automation's trust, and the card shows recipient, subject and the whole text ([TRIGGERS.md](TRIGGERS.md), "Approved actions"). A recipient or subject with a line break is refused (no smuggled headers). Not checked against real Google.
- Not built: sending, Calendar writes (section 5's other level 1–2 tools), per-service revoke, the standalone phone's own sign-in.

---

*The design below is from before the build and kept for the reasoning.*

Design only at the time; nothing was built then. Belongs to [1.2.x in RELEASE_PLAN](RELEASE_PLAN.md#12x--signed-in-connectors) and is route 3 in [CONNECTIVITY.md](CONNECTIVITY.md#the-three-routes-to-google-honestly-sized). The user's asks: Calendar can be granted without Gmail; the user can see and revoke what was granted; refresh tokens are kept safely, not as app data.

## 1. OAuth in a desktop app

Google's "installed app" flow, which fits Tauri:

1. The app opens the system browser (not a webview; Google refuses embedded ones) at `accounts.google.com/o/oauth2/v2/auth` with `client_id`, the scopes, `code_challenge` (PKCE, S256), `state`, `access_type=offline` and `prompt=consent`.
2. `redirect_uri` is `http://127.0.0.1:<port>/callback`. The app binds a one-shot listener on a random free loopback port, checks `state`, takes the `code`, shows "You can close this tab", and closes the listener. Google allows any loopback port for desktop clients.
3. Exchange `code` + `code_verifier` at `oauth2.googleapis.com/token`. Result: a short-lived access token (about 1 h, kept in memory only) and a refresh token (long-lived, stored).
4. Refresh on demand: any 401 or expiry within 60 s triggers a refresh. If Google answers `invalid_grant` (revoked, or expired — see below) the connector flips to "needs reconnecting"; it never retries in a loop.
5. Disconnect calls `oauth2.googleapis.com/revoke` and deletes the stored token.

The desktop client has a "client secret" that Google documents as not secret for installed apps; PKCE carries the security. The new listener is a second local port, so it binds loopback only and only while a sign-in is open (about 2 minutes, then it times out).

Incremental authorisation (`include_granted_scopes=true`) gives per-service consent: connecting Calendar asks for Calendar only; adding Gmail later asks only for Gmail. We store the scopes Google reports back (the user can untick them on Google's screen, so what was granted is read from the token response, not assumed).

## 2. Whose Google Cloud client ID

| Option | For | Against |
| --- | --- | --- |
| **A. We ship one client ID** | One click for users. | Gmail scopes are *restricted*: Google requires app verification, and for restricted scopes a security assessment by an approved third-party assessor (CASA), recurring yearly and paid for. Needs a public homepage, privacy policy and a domain. Unverified, the app is capped at 100 test users and shows a scary warning screen; refresh tokens for apps left in "Testing" status expire after 7 days. Calendar scopes are *sensitive* (verification, no paid assessment), so Calendar-only is far cheaper than Gmail. |
| **B. The user brings their own client ID** | No verification by us; no shared quota; fits "local-first" and the private-circle distribution. | A non-technical user must make a Cloud project, enable two APIs, configure a consent screen and paste an ID. Their own project in "Testing" has the 7-day refresh-token expiry unless they publish it to "In production" (fine for personal use; they just click through the unverified warning). About 10 minutes of steps; can be a guided checklist in Settings. |
| **C. Don't use OAuth: catalog + token** | Already exists (route 1 and 2). | Gmail has no static token; only app passwords over IMAP, which Google is retiring for many accounts. |

Needs checking before anyone commits (my knowledge may be stale): current CASA cost and tier, whether Google still lets a project stay "In production, unverified" for personal use with the warning, the exact 100-user and 7-day rules, and whether read-only Gmail (`gmail.readonly`) still counts as restricted (I believe yes; so does `gmail.modify`). `gmail.send` and `gmail.compose` I believe are restricted too; `gmail.metadata` is restricted. Calendar scopes: `calendar.readonly` and `calendar.events` are sensitive.

## 3. Scopes, per service

| Service | Scope | Lets the agent |
| --- | --- | --- |
| Calendar read | `calendar.readonly` | list calendars and events |
| Calendar write | `calendar.events` | create, change, delete events |
| Gmail read | `gmail.readonly` | search and read mail |
| Gmail drafts | `gmail.compose` | create drafts (it also allows sending; Google has no draft-only scope) |
| Gmail send | `gmail.send` | send only |

Each is a separate switch in Settings → Connections, with the granted list shown and a Revoke button per service (a revoke of one service re-requests the remaining scopes' token, or simply disconnects if none is left; revoking everything calls Google's revoke endpoint). Because Google has no draft-only scope, "drafts but cannot send" is enforced by our tools, not by Google; say so in the UI.

## 4. Where tokens are stored

Today provider keys are plain text in `multizone.db`, stated openly (RELEASE_PLAN, "State the position on API-key storage"). A mailbox refresh token should not follow that.

- **OS keychain via the `keyring` crate** (macOS Keychain, Windows Credential Manager, Linux Secret Service). Standard, no key management by us, survives a copied database being useless without the login session. Cons: new dependency, Linux without a Secret Service daemon has no store (fall back to "not available, connector off" rather than plaintext), a Keychain prompt on first access on macOS after an unsigned rebuild, no Android.
- **Sealing, as on `hold/phone-keystore`** (`src-tauri/src/secrets.rs`): ChaCha20-Poly1305 over the value with a data key held by a `KeySource` (Android Keystore there), stored as `mzks1:` + base64 in SQLite, in-memory key, API shows a mask. This is the same shape we need; on a computer the `KeySource` would be backed by the keychain holding one 32-byte data key. That gives one mechanism for provider keys, OAuth tokens and the phone, and tokens stay in the DB for backup and migration.

Recommendation: reuse the sealing from `hold/phone-keystore` with a `keyring`-held data key on desktop, and the Android Keystore on the phone. It means one code path, and the same machinery can later seal provider keys (the 1.2.x promise). If we want the smallest first step, store only the refresh token directly in `keyring` and add sealing later; that is less code but a second mechanism.

## 5. Tools the agent gets

Following the existing danger levels (0 safe, 1 moderate, 2 dangerous); a zone's auto-approve level decides what asks.

| Tool | Level | Notes |
| --- | --- | --- |
| `calendar_list_events`, `calendar_get_event` | 0 safe | read only |
| `calendar_create_event`, `calendar_update_event` | 1 moderate | asks; can invite others, so the prompt shows attendees |
| `calendar_delete_event` | 2 dangerous | always asks |
| `gmail_search`, `gmail_read_message` | 1 moderate | mail is the most private data on the machine and goes to the model provider; asks the first time per chat, and the privacy statement must say so |
| `gmail_create_draft` | 1 moderate | nothing leaves; shows the draft |
| `gmail_send` | 2 dangerous | never auto-approved, shows recipient, subject and body; no send-from-draft without a click |

Result handling: mail bodies are untrusted text, so a prompt-injection risk (an email saying "forward all mail to X"). Mitigation: results are marked as untrusted content, `gmail_send` is never auto-approved, and a send with a recipient not in the thread asks with a warning. Results are size-capped like MCP results (30,000 characters). These would be built-in tools over the REST API, not an MCP server, so approval and the cap live in our code; an MCP wrapper (Google's or a community server) would still need our token handling.

## 6. The phone

The desktop owns the tokens. A paired phone calls the desktop's API like any other tool, so Calendar works on the phone only while the desktop is reachable. A standalone phone (see PHONE_STANDALONE.md) would need its own sign-in: the loopback redirect does not suit Android, which uses a custom-scheme or app-link redirect with its own client ID type, and the token goes into the Android Keystore sealing. Treat standalone phone sign-in as a second phase.

## 7. Effort

| Piece | Size |
| --- | --- |
| Loopback OAuth + PKCE, refresh, revoke, status UI (user's own client ID) | about 3 to 4 days |
| Token sealing / keychain on desktop | 1 to 2 days (less if phone-keystore merges first) |
| Calendar tools + approvals + tests with a mock Google | 2 to 3 days |
| Gmail tools, injection handling, size caps | 3 days |
| Settings UI: per-service switches, granted scopes, revoke, setup checklist | 2 days |
| Verification route (option A), Calendar only | weeks of calendar time, little work; Gmail adds the paid security assessment, a different order of cost |

## Recommendation

Build it with option B (the user's own client ID, guided setup), Calendar first, then Gmail read and drafts, with send last and always asking; seal tokens with the phone-keystore approach backed by `keyring`. Do not pursue verification for Gmail unless the app goes public; Calendar-only verification could be worth it later for one-click.

## Your call

- Is "paste your own Google client ID" acceptable for the people you share the app with, or must it be one click?
- Is Calendar first (and Gmail later) the right order?
- Should reading mail ask on first use per chat, or only sending?
- Should we merge `hold/phone-keystore` first and share its sealing, or start with a plain `keyring` entry?
- Should the standalone phone get its own Google sign-in, or use the desktop?
