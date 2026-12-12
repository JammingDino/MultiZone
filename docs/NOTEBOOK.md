# Meeting notebook (phase 1)

*12 Dec 2026, w2. Design: [designs/notebook.md](designs/notebook.md); decisions: [designs/DECISIONS.md](designs/DECISIONS.md).*

Record a meeting (or bring in an audio file). You get the transcript with who said what and when, a write-up on a board (summary, decisions, to-dos), the audio kept and playable from any line, and each to-do as a reminder.

## Using it

- **Start**: the notebook button in the sidebar's New row, the palette's **New notebook**, or a board's notebook button (bottom bar) / right-click menu **Record a meeting (notebook)**. A new notebook gets its own board with two pages, **Summary** and **Transcript**; on an existing board those pages are added.
- **Record** (asks you once to get everyone's agreement; a red badge with the time shows while recording) or **Audio file…**. On the computer's window the computer's microphone records (as dictation does); on a phone or in a browser the page records WAV and sends it.
- **Then**: the panel shows "Transcribing: part 2 of 5", "Writing it up", "Ready". Lines appear part by part.
- **Speakers**: chips "Speaker 1", "Speaker 2". Tap one, type a name: it changes every line, the board, the write-up and the reminders.
- **Tap a line** to hear that moment.
- **To-dos (reminders)**: tick done, or change the time. When one comes due a card shows (Done, In an hour, Open the board) and, with the window out of sight, a notification. A phone that synced it notifies too.
- **Delete audio, keep notes** removes the recording; the transcript, board and reminders stay.
- **Settings > Dictation > Notebook transcription**: this computer's whisper (default) or a provider and model.

## How it works

- **Audio**: any WAV is read directly (other formats need ffmpeg, as dictation's uploads do), kept as 16 kHz mono WAV in `<data>/notebooks/<id>.wav` (about 1.9 MB a minute). A file left by a deleted board is removed at the next start.
- **Transcription**: cut into parts of about 30 s, at the quietest 100 ms within 5 s of each mark, each sent with `verbose_json` to whisper (`local_stt`, started on demand) or the chosen provider. A failed part is tried twice more, not the whole recording. Silence markers (`[BLANK_AUDIO]`, `(music)`) are dropped.
- **Whisper on macOS**: whisper.cpp publishes no macOS server, so the macOS release builds `whisper-server` from the tag `local_stt` pins (one static binary, Metal shaders embedded, ~3.7 MB) and bundles it as a sidecar in `Contents/MacOS` (release.yml, `tauri.bundled-whisper.conf.json`; a `local_stt` test keeps the tags equal). `local_stt` looks there before PATH, so the notebook and dictation only download a model. Dev builds have no sidecar and still use a `whisper-server` on PATH; `TAURI_CONFIG="$(cat src-tauri/tauri.bundled-whisper.conf.json)" cargo build` with the binary at `src-tauri/binaries/whisper-server-aarch64-apple-darwin` gives a dev build the same layout.
- **Speakers** (`src-tauri/src/diarise.rs`): no model. Each segment gets a voice print (mean and spread of 12 MFCCs, plus median pitch), prints are standardised (with floors, so one voice is not stretched apart) and grouped by average linkage; the number of speakers is the grouping with the best silhouette, kept only when it is at least 0.2 and the closest two groups are at least 3 apart, else one speaker. Up to 6 speakers.
  - **How good**: on a generated meeting (macOS `say`, Daniel and Samantha, 9 turns, 39 s) every one of 12 segments went to the right speaker (silhouette 0.32, gap 7.0). Clearly different voices taking turns of a few seconds work. Not handled: overlapping speech, two similar voices, a change of speaker inside one whisper segment (it goes to one of them). `speakers_for` is the one seam, so an embedding model or a provider that labels speakers can replace it.
- **Write-up**: the base zone's model gets the transcript (with times and "Speaker N") and answers JSON `{summary, decisions, todos: [{text, who, due}]}`; `due` is a date (or date and time) it works out from words like "Friday". Read leniently (code fences, words around it). A longer transcript than 120k characters is sent as its start and end (noted in the code).
- **Board**: the notebook's items carry `nb: <id>` and live on the pages `nb-summary` and `nb-transcript`; a redraw (after transcribing, writing up, or a rename) replaces only those, so anything you add stays.
- **Reminders** (`src-tauri/src/reminders.rs`): a to-do with a date reminds that day at 9:00, with a time at that time, without one (or with a past or unreadable one) at the next 9:00. Re-running the write-up replaces the notebook's open reminders and keeps done ones. Every device checks every 20 s; the window shows a card and notifies (`reminder-fired`); a phone's backend notifies itself. The `reminders` table syncs; which ones a device has shown (`reminders_fired`) does not, so both devices tell you.
- **Migration 120**: `notebooks`, `reminders` (with sync triggers), `reminders_fired`.

## API

`GET/POST /api/notebooks`, `GET/PATCH/DELETE /api/notebooks/:id`, `PUT/GET/DELETE /api/notebooks/:id/audio`, `POST /api/notebooks/:id/process`, `POST /api/notebooks/:id/record`, `POST /api/notebooks/:id/record/stop`, `GET /api/notebooks/:id/record/level`, `GET/POST /api/reminders`, `PATCH/DELETE /api/reminders/:id`. Each is described in `GET /api/routes`. Events: `notebooks-changed`, `reminders-changed`, `reminder-fired`. Settings: `notebookSttProviderId`, `notebookSttModel`.

Example, from a file to a named, written-up meeting:

```
POST /api/notebooks {"title": "Pump project sync"}           → {id, boardId, …}
PUT  /api/notebooks/<id>/audio {"path": "/path/meeting.wav"}  → status transcribing … ready
PATCH /api/notebooks/<id> {"speakers": {"0": "Daniel", "1": "Sam"}}
GET  /api/reminders?notebookId=<id>
DELETE /api/notebooks/<id>/audio                              → hasAudio false, notes kept
```

## Not in phase 1 (from the design)

- Words appearing live while recording (parts are transcribed after Stop).
- Bench mode: photos and readings stamped in time, a readings table and chart (phase 2).
- Several recordings per board; phone audio copied to the computer when the phone records on its own (it sends to the computer it is connected to).
- The project's words as a hint to whisper; editing the transcript text.
- The second brain indexing notebooks.
