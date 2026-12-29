# The phone on its own

*Phase A, 10 Dec 2026. The user's decisions (10 Dec) are binding: one app, standalone by default, a big "Connect to my computer" switch; every provider except the CLI ones; chat only; remote dictation works; no tunnel (Tailscale reaches the computer); no sync in phase A, and never a third-party store. Phase B (sync) was built the same day.*

## Plan

**What runs on the phone.** The same Rust backend as the desktop, in-process: SQLite, providers, the agentic loop, chat, memory, knowledge search, plans, research, chat lock, and the HTTP API (off until switched on, as on a computer). The window calls it through Tauri's `invoke`, exactly as the desktop window does; nothing is re-implemented in TypeScript. Before this, the Android build was a WebView with one command (`discover_desktops`) and every call went over HTTP to the computer.

**What is gated off, and where.**

| Layer | How | What |
|---|---|---|
| Build (`Cargo.toml`, `lib.rs`) | `#[cfg(desktop)]` / desktop-only target deps | BoringSSL (`wreq`: the phone's smart search uses reqwest with a browser user-agent), microphone capture (`cpal`), tray, quick window, window bounds, updater, single-instance, global shortcut, drag-drop bridge, screen lock, launch paths |
| Small `cfg` seams | a few functions | quick window and shortcut are no-ops; `set_window` answers "a phone's window is the whole screen"; no folder picker; mic capture says the phone records in its window |
| Tools (run time) | `tools::needs_computer`, applied to the offered tool list and again in `dispatch` | files (read/write/edit/glob/grep/move/copy/delete/present), shell, WSL, terminals, teamwork claims, `app_control`/`app_read`, schedules, compete. A unit test keeps the list in step with the tool groups |
| MCP (16 Dec) | `mcp::trust::needs_computer` in `Manager::connect`, and the query behind the offered tools | a server that starts a program (stdio); hosted ones work, see *MCP on the phone* |
| Never started on the phone | `mobile::run` | schedules, limit resume, the knowledge watcher, folder mirroring, checkpoint pruning |
| Providers | `upsert_provider` refuses `cli://` on mobile; the presets list hides the CLIs on a standalone phone | Claude Code, Codex |
| Dictation | the phone records in the WebView (`MediaRecorder`) and calls `transcribe_audio_upload` on its own backend, which sends the webm as it is (no ffmpeg) | the local whisper engine refuses on a phone and its panel is hidden |
| Settings | the Automations and Secrets tabs are hidden on a standalone phone; "Phone & remote" comes first | |

**How the mode switch works.** `src/lib/remote/phone.ts`. The mode is `standalone` (default) or `computer`, kept in localStorage because the transport decides where every call goes before React mounts. Standalone: the transport ignores the saved computer and `invoke` goes to the phone's backend. Computer: the saved computer becomes the session (the pairing screen if there is none), exactly the remote of 0.17–0.23. Flipping it reloads the window; a saved computer stays saved, so switching back is one tap. The switch is the first section of Settings → Phone & remote, and the pairing screen has "Use this phone on its own". **API:** the phone's backend mirrors the mode in the setting `phone_mode` (`"standalone"` | `"computer"`); `PUT /api/settings/phone_mode` on the phone's own API changes it, and the app adopts it at its next start (`syncPhoneMode`, `main.tsx`).

**Phase B (sync) is built, 10 Dec** — see *Phase B: sync* below.

## Phase B: sync

*10 Dec 2026.* The phone syncs only while it is on its own (standalone) and can reach its paired computer (LAN or Tailscale), with the token it already holds, over the computer's authenticated API. Nothing goes through a third-party store.

**What syncs:** chats (archived or not), messages (what the user attached is in them, whole: a picture, a PDF's text or pages, a text file, a recording's words), chat tags (and the tags themselves), memories, plans, boards, pins, reminders and goals. **What does not:** providers and keys, zones, projects, settings, notebooks, study sets, files a chat made on the computer (its card says "On your computer"), knowledge indexes, and locked chats with the goals they lead (their rows are sealed with the device's own keys). A chat's zone or project link is kept where that zone or project exists on the device and left empty where it does not.

**How changes are found.** Ids are UUIDs (text) in every synced table. `messages` and `chat_tags` have no `updated_at`, and chats' `updated_at` is not bumped by every write, so change detection does not rely on it: migration 089 logs every insert, update and delete on the synced tables by trigger into `sync_log` (one row per synced row; a newer change takes a new, larger `seq`; a delete leaves a tombstone, with the chat it was in). Each log row records its origin: this device, or the peer whose rows were being applied, so nothing is sent back to where it came from. Existing rows are seeded into the log by the migration, so the first sync copies everything.

**The rules** (`src-tauri/src/sync.rs`, unit-tested):

- **A delete wins** over an edit on the other side, and a deleted chat never comes back (a message added on the other side to a deleted chat is dropped with it).
- **A chat whose messages changed on both sides keeps both:** the computer's version stays the chat; the phone's version becomes a branch of it, "<title> (this phone)", on both devices, forked at the last message both had.
- **Any other row changed on both sides** (a chat's title, a memory, a plan): the later `updated_at` wins, with the computer's clock corrected by the skew measured during the sync; a tie goes to the computer. A chat is two halves, each from the side where it is later: its name and settings go by `edited_at`, the rest by `updated_at`. So a chat renamed on one device and written in on the other keeps both, whichever came first; the phone puts it together (`sync::joined`), or the computer when the phone's push meets a change made there. An app from before `edited_at` (0.23.12 and older) doesn't send it, so there a chat goes by its whole row; the computer holds its row to its own `edited_at`, and sends its name back at that phone's next pull.
- **A chat's place:** after a sync its `updated_at` is at least its newest message's time, on both devices, whichever row won.
- **A board too big to send** (its pictures count) stays as it was on the other device, and the sync page names it (`tooBig` in `GET /api/sync/status`). A change to that old one never goes over the big one: it is kept as a board beside it. On the computer one copy follows the phone until someone changes it there. A board joined from a friend is its host's: what the phone draws on it becomes a copy too, and the phone gets the host's back.
- **Written in on both sides** means words the other side doesn't have. A push that arrived without the phone hearing so is no clash.
- **Paired again, or with another computer** (`SyncState.peer`), or with one whose database was put back to an earlier copy (its answer's `next` is below what was asked for), the phone reads everything again and sends its own again. Another computer gets only what was written on the phone.
- **A computer that went back** to an earlier copy of its data takes nothing back by itself. What only the phone still has (or has newer) is held (`SyncState.held`), and the phone asks: `POST /api/sync/give-back {"give": true|false}` on the phone. Yes sends it, and a chat that changed on both keeps both. No keeps it on the phone, and it can be given back later. What the phone had deleted before stays deleted on the phone only. An older computer that was updated again in between is noticed too: at the end of a sync the phone leaves a mark in the computer's data (`mark` in `POST /api/sync/apply`, `sync_mark:<phone>`), and a copy from before that has an earlier one. That needs this version or later on both; with an older app on either side, only what was noticed before is.
- **Re-syncing is idempotent:** applying the same rows again changes nothing, and nothing echoes.
- **A message brings an archived chat back**, also when it was written on the other device; so does one in a chat of an archived project. A chat the computer archived after that message stays archived.
- **A chat deleted on one device** takes its event log, checkpoints and terminals with it on the other.
- **Two versions:** a table or column the older app doesn't know is skipped, and an older app's row never clears what it left out. Each page of changes says which database version it comes from (`schema`). When either side's has changed since the last sync, both send their archived chats and pins once more, and the computer its branches (what they hang under could be lost before 0.23.13), (`GET /api/sync/changes?marks=1`), because the older app had skipped them. A notebook's card on a board lasts through an app that can't draw it.
- **A lock taken off** sends the whole chat again, with what was written while it was locked. A lock taken off on the computer also tells the phone (a row `unlocked` in `sync_log`, never sent while the chat is locked), which then sends again what it wrote in its own copy and the computer refused. Only messages the other side doesn't have count as written: on one side, they go into the chat; on both, the phone's become a "(this phone)" branch. A phone from before 0.23.13 skips that row.

**Big data.** A page of changes ends at 500 rows or about 16 MB. The phone writes what it pulled 1,000 rows at a time, parents first, so it can save a message meanwhile; stopped half way, it goes on at the next sync. A row changed on the phone meanwhile is left as it is and sent. Each answer may take 10 minutes, then the sync ends with an error. What was pulled of messages and boards waits on disk, in a file without a name beside the database, until all of it is here; only what bears on something the phone changed itself is read back into memory. Nothing is written before that, so a pull that breaks off is pulled again, as before. Measured on a made-up library of 202 MB (60,000 messages): the first sync takes the phone's side to 195 MB of memory at most, where it was 533 MB. What the phone gives back, and a pull of everything after the computer's data went back in time, are still held in memory.

**When it runs:** at the app's start, when the phone comes back online or back to the foreground, and after each of its own turns, in the background (the window never waits on it). **Settings → Phone & remote → Sync with my computer** shows "Last synced …" or why not (off, connected to the computer, no paired computer, or the error), with a Sync now button.

**API:** `GET /api/sync/changes?since=&exclude=&limit=` (or `?chat=<id>` for a whole chat) and `POST /api/sync/apply {origin, changes}` on the computer; `POST /api/sync/now`, `POST /api/sync/give-back` and `GET /api/sync/status` on the phone. Off: `PATCH /api/settings/app_settings {"phoneSync": false}` (on by default). The paired computer is the setting `sync_peer` (`{baseUrl, token, id}`), which the phone's window writes from its saved connection at start; an agent can't, and only a phone reads it (`MULTIZONE_PHONE=1` in a debug build).

**Gaps closed (10 Dec, later):** (1) the push carries where the phone's pull ended (`since`) and its clock skew; the computer leaves out a pushed row it changed itself after that point by the normal rules (a delete wins, else the later `updated_at`, a tie or a row with no `updated_at` stays the computer's), and the phone takes the computer's version at its next pull. (2) A deleted chat takes its plans and its own memories (scope `chat`) with it on the other device, and such rows are not brought back or applied to a chat that is not there. (3) Every finished turn on the phone, however it was started (window, its own HTTP API, regenerate), schedules a sync; a kick that arrives during a sync makes one more pass. (4) Pushes go in batches of about 1 MB and a bigger row is sent alone; `POST /api/sync/apply` has a 256 MB body limit instead of the default 2 MB.

Checked live with two fresh instances (10 Dec): a 4 MB message pushed; a chat deleted on the computer took its plan and chat memory off the phone; a stale push (`since` before the computer's edit) left the computer's title, a push without `since` (an older phone) still applied; a turn sent through the phone's own HTTP API reached the computer without a manual sync.

**Known limits:** a message edited on both sides between pull and push keeps the computer's (messages have no `updated_at`); a chat memory of a chat that exists only on the other device is skipped until the chat arrives (the next sync).

**Checked:** unit tests (both sides see both, re-sync idempotent, delete vs edit both ways, both-sides edit keeps both branches, later edit wins with clock skew corrected), and live with two desktop instances (one as the computer, one with the phone's standalone mode as the phone, mock provider): a chat on each side, sync, both see both; delete on the phone, gone on both; a turn on each side in the same chat, both see the chat plus its "(this phone)" branch; sync again changes nothing; off reports "Sync is off." The Settings section was checked through Vite at 390 px with `?phone=1`.

## MCP on the phone

*16 Dec 2026.* A phone paired to a computer shows and manages the computer's servers, and they run there. A phone on its own runs **hosted** servers (`http`/`sse`) itself.

- **A server that starts a program (`stdio`) needs a computer.** It can arrive by a settings import, a pack or the API; it is kept, shown as "Needs a computer" (`trust.state: "needsComputer"`), never started (`Manager::connect` refuses it, even one approved before), never offered to a model, and not installable from the catalogue, which lists only hosted connectors.
- **Same rules as the computer otherwise:** a zone has a tool only once it is ticked, each tool keeps its danger level and the approval that goes with it, and *Load MCP tools on demand* works the same.
- **Lazy.** Nothing connects at start. A server connects when it is saved, tested (Connect, Diagnose), or first used by a chat or the `/` menu; its saved tools are brought up to date then. No socket is kept between requests and there is no background listener.
- **Network loss.** 10 s to connect, 60 s for an answer, 120 s for a tool call; the message names the server, never its full address. The next use connects again, and a session the server has forgotten is opened again by itself (on a computer too).
- **Sign-in** is a pasted token (Access token in the server's form, sent as `Authorization: Bearer`) or headers, as on the computer, which has no browser sign-in for MCP either. The token is stored in the app's private database, like provider keys.
- **Plain `http://`** is allowed, as on the computer. Android's cleartext rule covers the WebView and Java, not Rust's sockets, and `network_security_config.xml` permits it anyway.
- **Zone editor:** every server that is on is listed; one with no tools says why, with Try again (a computer and a paired phone too).
- **Not supported, on either:** the older two-connection SSE transport (a `GET` stream plus a separate post address).

To drive these rules on a computer, start a debug build with `MULTIZONE_PHONE=1` and open it with `?phone=1`.

## What was tested where

- **On the Mac:** `npm run check:android` now checks the whole shared backend for `aarch64-linux-android`. There is no NDK here, so `scripts/c-stub/` stands in for the C compiler and archiver: `cargo check` never links, so every line of Rust is checked, and the C (SQLite, ring) is compiled for real by the APK job in CI (which has the NDK). The desktop build and tests are unchanged.
- **Through Vite, with `?phone=1`** (forces the phone paths in a desktop browser at a phone-sized viewport): the Settings → Phone & remote switch, the hidden Automations tab, the provider presets without the CLIs, the Dictation tab without the local engine.
- **Needs a real phone:** everything that depends on the APK actually linking and running: the backend starting, the database on the phone, a real provider call, dictation, the mode switch's reload.

## Phone checklist (one sitting, phone on the Mac mini's network)

1. Install the APK from a CI build of this branch. It opens straight into the app, not the pairing screen.
2. Settings → Phone & remote is first, and "Connect to my computer" is off.
3. Settings → Providers → add one: Claude Code and Codex are not in the list. Add an API-key provider (e.g. Groq or OpenRouter) and pick a model.
4. New chat: send a message, get a streamed answer. Close and reopen the app: the chat is still there.
5. Ask it to search the web for today's news: it uses smart search and fetch, and answers with citations.
6. Ask it to remember something, start a new chat, and ask what it remembers.
7. Ask it to list the files in your home folder or run a shell command: it has no such tool and says so.
8. `/plan` (or plan mode) for a small trip plan; then `/research` a question: both complete.
9. Settings → Dictation: no "this computer" engine. Choose the same provider and a whisper model, dictate a sentence in a chat (allow the microphone): the text appears.
10. Turn "Connect to my computer" on: the pairing screen (or the saved computer) appears; pair with the Mac mini and see its chats. Turn it off again ("Use this phone on its own" on the pairing screen, or the switch): back to the phone's own chats.
11. Airplane mode with Wi-Fi off: the app still opens and shows its chats (a send fails with a network error, not a hang).
12. Sync (phase B): with "Connect to my computer" off and the phone paired once, Settings → Phone & remote → Sync with my computer reads "Last synced …" shortly after start. Chat on the phone; on the Mac mini the chat appears (after the phone's turn finishes, or Sync now).
13. Start a chat on the Mac mini, reopen the app on the phone (or Sync now): it is there.
14. Delete a chat on the phone and Sync now: it is gone on the Mac mini too, and stays gone after another sync.
15. Airplane mode, send in a chat the Mac mini also has; on the Mac mini send in the same chat; Wi-Fi back on: both devices show the chat with the Mac mini's turn and a "(this phone)" branch with the phone's.
16. Turn Sync chats off: the status reads "Sync is off." and nothing more is copied.

17. MCP: Settings → MCP, then Add manually, a hosted server's address and token: it connects and lists its tools. Settings → Zones → a zone → Choose tools: tick them, go back in: still ticked. Ask the zone to use one: it asks for approval as usual and answers.
18. Airplane mode, ask for the same tool: a clear "couldn't reach" message. Back online, ask again: it works.

## Phase A: what remains

- The checklist above on a real phone (nothing here has run on Android yet).
- Onboarding on a fresh standalone phone was walked through Vite at 390 px (10 Dec): it no longer offers the localhost model presets or the Ollama defaults, the "Risky actions" step (the phone has no file or shell tools) or "Import settings" (a file path from the phone's storage); the same import button is gone from the no-provider banner.
- Computer-only controls outside Settings are hidden on a standalone phone (10 Dec): Add folder in the composer and the home screen, "Give it another folder", the project's directory, checks, reviewer and directory index, Study's Add files, the Files and Term workspace tabs, the zone editor's file, shell, terminal, schedule, app-control and teamwork tool groups, and Settings → Knowledge's folder index. A connected phone and the desktop show them all, as before.
- The keyless search engines may refuse reqwest's fingerprint more often than wreq's; if search is poor on the phone, add an API-key search provider.
- Phone API keys and MCP tokens are in the phone's SQLite (app-private storage), as on the desktop; not the Android keystore. The manifest does not set `android:allowBackup`, so Android's own backup may include that database.
