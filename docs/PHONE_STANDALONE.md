# The phone on its own

*Phase A, 10 Dec 2026. The user's decisions (10 Dec) are binding: one app, standalone by default, a big "Connect to my computer" switch; every provider except the CLI ones; chat only; remote dictation works; no tunnel (Tailscale reaches the computer); no sync in phase A, and never a third-party store.*

## Plan

**What runs on the phone.** The same Rust backend as the desktop, in-process: SQLite, providers, the agentic loop, chat, memory, knowledge search, plans, research, chat lock, and the HTTP API (off until switched on, as on a computer). The window calls it through Tauri's `invoke`, exactly as the desktop window does; nothing is re-implemented in TypeScript. Before this, the Android build was a WebView with one command (`discover_desktops`) and every call went over HTTP to the computer.

**What is gated off, and where.**

| Layer | How | What |
|---|---|---|
| Build (`Cargo.toml`, `lib.rs`) | `#[cfg(desktop)]` / desktop-only target deps | BoringSSL (`wreq`: the phone's smart search uses reqwest with a browser user-agent), microphone capture (`cpal`), tray, quick window, window bounds, updater, single-instance, global shortcut, drag-drop bridge, screen lock, launch paths |
| Small `cfg` seams | a few functions | quick window and shortcut are no-ops; `set_window` answers "a phone's window is the whole screen"; no folder picker; mic capture says the phone records in its window |
| Tools (run time) | `tools::needs_computer`, applied to the offered tool list and again in `dispatch` | files (read/write/edit/glob/grep/move/copy/delete/present), shell, WSL, terminals, teamwork claims, `app_control`/`app_read`, schedules, compete, every MCP tool. A unit test keeps the list in step with the tool groups |
| Never started on the phone | `mobile::run` | MCP servers, schedules, limit resume, the knowledge watcher, folder mirroring, checkpoint pruning |
| Providers | `upsert_provider` refuses `cli://` on mobile; the presets list hides the CLIs on a standalone phone | Claude Code, Codex |
| Dictation | the phone records in the WebView (`MediaRecorder`) and calls `transcribe_audio_upload` on its own backend, which sends the webm as it is (no ffmpeg) | the local whisper engine refuses on a phone and its panel is hidden |
| Settings | the MCP and Schedules tabs are hidden on a standalone phone; "Phone & remote" comes first | |

**How the mode switch works.** `src/lib/remote/phone.ts`. The mode is `standalone` (default) or `computer`, kept in localStorage because the transport decides where every call goes before React mounts. Standalone: the transport ignores the saved computer and `invoke` goes to the phone's backend. Computer: the saved computer becomes the session (the pairing screen if there is none), exactly the remote of 0.17–0.23. Flipping it reloads the window; a saved computer stays saved, so switching back is one tap. The switch is the first section of Settings → Phone & remote, and the pairing screen has "Use this phone on its own". **API:** the phone's backend mirrors the mode in the setting `phone_mode` (`"standalone"` | `"computer"`); `PUT /api/settings/phone_mode` on the phone's own API changes it, and the app adopts it at its next start (`syncPhoneMode`, `main.tsx`).

**How phase B (sync) would fit.** The phone already has the desktop's schema, so sync is row exchange between two copies of one database, not a new store. When the phone is in standalone mode and can reach a paired computer (LAN or Tailscale, the token it already holds), it would push chats and messages created on the phone and pull the computer's, over the existing authenticated API: new routes `GET /api/sync/changes?since=` and `POST /api/sync/apply`, keyed by row ids (already UUIDs) and `updated_at`. Chats are append-mostly, so last-writer-wins per chat with messages merged by id covers almost everything; a chat edited on both sides between syncs keeps both branches. Providers and keys stay per device unless the user asks to copy them. Knowledge indexes stay on the computer (the phone has no folders), so "knowledge (read)" on a phone becomes useful only with phase B or a remote search route. Nothing goes through a third-party store.

## What was tested where

- **On the Mac:** `npm run check:android` now checks the whole shared backend for `aarch64-linux-android`. There is no NDK here, so `scripts/android-stub/` stands in for the C compiler and archiver: `cargo check` never links, so every line of Rust is checked, and the C (SQLite, ring) is compiled for real by the APK job in CI (which has the NDK). The desktop build and tests are unchanged.
- **Through Vite, with `?phone=1`** (forces the phone paths in a desktop browser at a phone-sized viewport): the Settings → Phone & remote switch, the hidden MCP/Schedules tabs, the provider presets without the CLIs, the Dictation tab without the local engine.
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

## Phase A: what remains

- The checklist above on a real phone (nothing here has run on Android yet).
- Onboarding on a fresh standalone phone was walked through Vite at 390 px (10 Dec): it no longer offers the localhost model presets or the Ollama defaults, the "Risky actions" step (the phone has no file or shell tools) or "Import settings" (a file path from the phone's storage); the same import button is gone from the no-provider banner.
- Computer-only controls outside Settings are hidden on a standalone phone (10 Dec): Add folder in the composer and the home screen, "Give it another folder", the project's directory, checks, reviewer and directory index, Study's Add files, the Files and Term workspace tabs, the zone editor's file, shell, terminal, schedule, app-control and teamwork tool groups and every MCP tool, and Settings → Knowledge's folder index. A connected phone and the desktop show them all, as before.
- The keyless search engines may refuse reqwest's fingerprint more often than wreq's; if search is poor on the phone, add an API-key search provider.
- Phone API keys are in the phone's SQLite (app-private storage), as on the desktop; not the Android keystore.
