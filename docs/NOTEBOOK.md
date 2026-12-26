# Meeting notebook (phases 1 to 3)

*12 Dec 2026, w2; bench mode 13 Dec 2026, w1. Design: [designs/notebook.md](designs/notebook.md); decisions: [designs/DECISIONS.md](designs/DECISIONS.md).*

Record a meeting (or bring in an audio file). You get the transcript with who said what and when, a write-up on a board (summary, decisions, to-dos), the audio kept and playable from any line, and each to-do as a reminder.

## Using it

- **Start**: the notebook button in the sidebar's New row, the palette's **New notebook** (each on a board of its own), or on a board: **Add > New notebook**, its notebook button, or right-click > **Add here…** > **New notebook**.
- **It is a card on the board** (since 0.23.13; before, a panel at the side). Drag it by its head or any bare part, size it by its corner, copy, undo and delete it like any card. One card for each recording, as many on a board as you like; **Add > A notebook** puts a recording you already have on this board too. A copy is the same notebook seen twice, not a second recording.
- **Taking the card off the board keeps the recording**: Undo, or Add > A notebook, puts it back. **Delete the recording and notes…** in the card's … menu is what deletes it, from every board.
- **Small**, it has the strip (who spoke when, in their colours, with a mark for each photo and reading), play, and a line of the write-up. **Opened** (the arrow at its head, a double-click, or dragged bigger), it has the whole transcript, and tabs for **Notes**, **To-dos** and **Readings**. Zoomed far out it is its name and its strip.
- **Slide along the strip** with the mouse, a finger or a pen, or the arrow keys: who said what at that moment. A press plays from there. Without the audio it goes to the line. The magnifying glass finds words in what was said and marks them on the strip.
- **A board from before cards** gets a card for each of its notebooks the first time it is opened, in free space near what you are looking at. It is no step of Undo, and happens once: one you take off stays off (`notebooks.carded`).
- **Leaving never stops a recording.** With its card out of sight, or another tab in front, a small **Recording**, the time and **Stop** shows at the corner; pressed, it goes to the card. A recording the app could not take in is kept in the window with **Try again** (`src/lib/notebookRec.ts`).
- **On a phone** a tap on the card opens it over the whole screen.
- **The write-up as pages**: a new recording no longer adds Summary and Transcript pages by itself. **Put on the board** in the card's menu lays them out, and they are then kept up to date, as existing ones are. Settings > Dictation > Notebook transcription > **Also lay the write-up out on its own pages** (`notebookPages`, off) does it for every recording. The one place that decides is `wants_pages` in `notebook.rs`.
- **Record** (asks you once to get everyone's agreement; a red dot with the time shows while recording) or **Audio file…**. Only you can press Record; an agent can't start one. On the computer's window the computer's microphone records (as dictation does); on a phone or in a browser the page records WAV and sends it.
- **Then**: the card shows "Transcribing: part 2 of 5", "Writing it up", "Ready". Lines appear part by part.
- **Speakers**: chips "Speaker 1", "Speaker 2". Tap one, type a name: it changes every line, the board, the write-up and the reminders.
- **Tap a line** to hear that moment.
- **To-dos (reminders)**: tick done, or change the time. When one comes due a card shows (Done, In an hour, Open the board) and, with the window out of sight, a notification. A phone that synced it notifies too.
- **Delete audio** removes the recording; the transcript, board and reminders stay.
- **Settings > Dictation > Notebook transcription**: this computer's whisper (default) or a provider and model.

### At the bench (phase 2)

- **Type a reading** in the Readings tab ("pH 7.2", "14.3 V", "Voltage: 12.3V") and press Add, or **Photo** to take one (on a phone it opens the camera) or choose a file. Each is stamped when you add it; while recording, also with its moment in the recording.
- **A photo's number** is read by a vision model and shown under "Read off the photos: check each" with the photo. Press OK if it is right, or type over it and press Enter. Only then does it go in the table. A photo it can't read says so; type the number.
- **Readings** list in their tab in time order; tap one to hear that moment. **Write up again** puts readings confirmed after the write-up into it.
- **Its pages** (where it has them): the Summary page gets a Readings table (time, what, value) and a chart for each thing read twice or more; the Transcript page has each photo and reading at its moment between the lines. The transcript in the card does the same; tap a photo or reading to hear it.
- **Without a recording** the readings and photos still go in the table, chart and timeline (by clock time), and Write up again writes up the readings alone.
- **Settings > Dictation > Notebook photos**: the base zone's model reads photos unless you pick a provider and model (it must see pictures).

### Follow-ups (phase 3)

- **Speaker labels from a provider.** When the notebook transcribes with a provider that says who spoke (a `speaker` on each segment, as a string or number), those labels are used instead of the voice-print splitter; numbered in the order first heard, a segment with no label takes the one before. Nothing labelled (local whisper, most providers) falls back to the splitter. Settings > Dictation > Notebook transcription > "Use the provider's speaker labels" (`notebookProviderSpeakers`, on by default). Limit: labels are taken as the same person across the 30 s parts, so a provider that renumbers per request needs a match by voice (not built). The mock labels with `MOCK_SPEAKERS="Ann,Bob,Cy"`.
- **To-dos on to schedules and automations.** The send icon on a to-do opens: pick a zone and **Make this a schedule** (a scheduled run, once at the to-do's reminder time, with the to-do's text as the prompt), or pick an automation and **Run an automation** (fires it now; its event carries `{{todo}}`, `{{body}}`, `{{due}}`, `{{dueAt}}`, `{{reminderId}}`, `{{boardId}}`, `{{notebookId}}`). The to-do lists where it went (`links`). `POST /api/reminders/:id/schedule` takes `{zoneId?, projectId?, name?, repeat?, runAt?, intervalMinutes?, timeOfDay?, weekdays?}`; a one-time time that has passed is refused; `POST /api/reminders/:id/automation` takes `{automationId, event?}`.
- **Several recordings on a board.** **Add > New notebook** (or `POST /api/notebooks {boardId, new: true}`) adds a recording with its own transcript, audio, speakers, write-up and pages (`nb-summary-<id8>`, `nb-transcript-<id8>`; the first keeps the plain names). Each has its own card; every Summary page lists the recordings on the board. Without `new`, asking again still answers the board's first.
- **A phone's recording on the computer.** A phone on its own has no whisper: with a paired computer saved, Record on the phone records WAV in the page and, on Stop, uploads it to the computer (`src/lib/computerNotebook.ts`: a new recording on the same board when the computer has it, else a board of its own, then the usual `PUT …/audio`). The card shows "Sent to your computer: Transcribing part 2 of 5…" and syncs when it is ready. Migration **230**: `notebooks.page_tag`, `todo_links`.

### Live words (preview)

- **Settings > Dictation > Notebook transcription > Live words while recording** (`notebookLiveWords`, off by default; settable over the HTTP API). While recording, the newest audio is read every few seconds and the words show in the card (`liveWords` on the notebook; `liveNote` says why there are none). They are a preview: Stop's transcript replaces them.
- **On the computer**: `notebook.rs` `live_words` reads the microphone buffer after a cursor, at most 10 s at a time (closed at the quietest 100 ms from 6 s on), every 3 s, with the notebook's own transcriber (local whisper, or the provider the setting already picks). Cost stays flat however long the recording runs. No speech model: a quiet note, nothing more. Three failed passes in a row stop it.
- **In a page (browser or phone)**: `notebookRec.ts` sends the newest audio every 4 s to the speech model dictation uses (`transcribe_audio_upload`); needs the computer.
- **Cost**: the app's own work per pass is about 12 ms in a debug build (0.4% of one core); whisper's own use was not measured (no whisper on the test Mac), hence off by default.

## How it works

- **The card** is a board item `{t: "notebook", notebook, tab?, keep, x, y, w, h}`. The canvas moves and sizes it, `chatCards.ts` lays it over the board (`makeNote`, `placeNotes`), and React puts `Board/notebook/card.tsx` in it. Its strip, lists and buttons take the pointer, unless Space is held or the board is presenting; two fingers and Ctrl+wheel are always the board's. What is worked out from the lines (strip, line at a moment, search) is `src/lib/notebookCard.ts`; one player for the whole window is `notebookPlayer.ts`.
- **Long meetings**: only the lines in sight are on the page (`words.tsx`), and a pan or zoom moves the card as one picture, laid out again once it stops.
- **`keep`** is what the card carries with it: title, length, who spoke when in 96 steps, names and the write-up, so a synced device without the recording still shows them. The words said stay in the notebook, which does not sync.
- **An older app** keeps the card it doesn't know (`keep_unknown` in `boards.rs`): it isn't drawn there, and saving the board there doesn't lose it.
- **Guests** see an empty box where the card is; the recording, words and write-up are not sent. Pages laid out on the board are shared with it, as before.
- A board shared as a pack goes out without its notebooks' cards: the recording stays on this computer, and a card carries its write-up.
- **Search** (Everything, `brain.rs`): a board's text includes its notebooks' words where they have no pages; such a passage is `nb:<notebook>:<ms>` (its first line's moment, none for the write-up) and opens the card at the line with the most of the words looked for (`saidAt`).

- **Audio**: any WAV is read directly (other formats need ffmpeg, as dictation's uploads do), kept as 16 kHz mono WAV in `<data>/notebooks/<id>.wav` (about 1.9 MB a minute). A file left by a deleted board is removed at the next start.
- **Transcription**: cut into parts of about 30 s, at the quietest 100 ms within 5 s of each mark, each sent with `verbose_json` to whisper (`local_stt`, started on demand) or the chosen provider. A failed part is tried twice more, not the whole recording. Silence markers (`[BLANK_AUDIO]`, `(music)`) are dropped.
- **Whisper on macOS**: whisper.cpp publishes no macOS server, so the macOS release builds `whisper-server` from the tag `local_stt` pins (one static binary, Metal shaders embedded, ~3.7 MB) and bundles it as a sidecar in `Contents/MacOS` (release.yml, `tauri.bundled-whisper.conf.json`; a `local_stt` test keeps the tags equal). `local_stt` looks there before PATH, so the notebook and dictation only download a model. Dev builds have no sidecar and still use a `whisper-server` on PATH, or one copied beside the binary (`target/debug/whisper-server`), which is the bundle's layout.
- **Speakers** (`src-tauri/src/diarise.rs`): no model. Each segment gets a voice print (mean and spread of 12 MFCCs, plus median pitch), prints are standardised (with floors, so one voice is not stretched apart) and grouped by average linkage; the number of speakers is the grouping with the best silhouette, kept only when it is at least 0.2 and the closest two groups are at least 3 apart, else one speaker. Up to 6 speakers.
  - **How good**: on a generated meeting (macOS `say`, Daniel and Samantha, 9 turns, 39 s) every one of 12 segments went to the right speaker (silhouette 0.32, gap 7.0). Clearly different voices taking turns of a few seconds work. Not handled: overlapping speech, two similar voices, a change of speaker inside one whisper segment (it goes to one of them). `speakers_for` is the one seam, so an embedding model or a provider that labels speakers can replace it.
- **Write-up**: the base zone's model gets the transcript (with times and "Speaker N") and answers JSON `{summary, decisions, todos: [{text, who, due}]}`; `due` is a date (or date and time) it works out from words like "Friday". Read leniently (code fences, words around it). A longer transcript than 120k characters is sent as its start and end (noted in the code).
- **Pages**: the notebook's items carry `nb: <id>` and live on the pages `nb-summary` and `nb-transcript`; a redraw (after transcribing, writing up, or a rename) replaces only those, so anything you add stays.
- **Reminders** (`src-tauri/src/reminders.rs`): a to-do with a date reminds that day at 9:00, with a time at that time, without one (or with a past or unreadable one) at the next 9:00. Re-running the write-up replaces the notebook's open reminders and keeps done ones. Every device checks every 20 s; the window shows a card and notifies (`reminder-fired`); a phone's backend notifies itself. The `reminders` table syncs; which ones a device has shown (`reminders_fired`) does not, so both devices tell you.
- **Migration 120**: `notebooks`, `reminders` (with sync triggers), `reminders_fired`.
- **Bench entries** (`entries` on the notebook): `{id, at (ms since 1970), ms (its moment in the recording, or null), photo, label, value, unit, text, state, note}`. `state` is `ok`, `reading` (the vision model is on it), `check` (a number read off the photo, waiting for you) or `failed` (`note` says why). Only `ok` with a value is a reading. A typed reading is parsed by `parse_reading`: the first number that starts a word (so "CH2 3.3V" is CH2, 3.3, V), the words before it as the label, the word after as the unit; a time of day ("at 14:05") is skipped; "1,234.5" is a thousand, "7,2" is 7.2.
- **Moments**: Record (the computer's microphone, or `{inPage: true}` when a phone or browser page records) notes when it began (`recStartedAt`); an entry added while recording gets `ms` = now minus that, on the computer's clock whichever device added it. A new recording clears earlier entries' moments. `timeline` merges entries into the lines by `ms` (a line before an entry at the same moment); entries with none come last, in the order added.
- **Photos** are kept apart from the notebook row (`notebook_photos`, data URLs; deleting the notebook deletes them and its pages on the board); the card sends them at most 1600 px across as JPEG, and the API takes any picture up to 16 MB. The vision model gets the photo and a prompt for `{label, value, unit}` JSON (read leniently: words like "it reads 4.98 V" work too).
- **Said aloud** (`spoken_readings`): after transcribing, a line saying "pH 7.2" or "14.3 volts" (a number and a unit word: volts, amps, ohms, percent, degrees Celsius, psi, grams, litres, …; or pH and a number) adds a reading at that line's start, with the unit as its symbol and a label from the unit (Voltage, Current, …). A number with no unit word is not a reading. Ids start `say-`; a new transcript replaces them (delete one and it returns if you transcribe again).
- **Photo moments**: `takenAt` (ms since 1970, a phone's file time) on a new entry puts a photo at the moment it was taken, if that is during the recording (`recStartedAt` to its end); `at` becomes that time too. The card sends the file's own time.
- **Several numbers per photo**: the vision model may answer a list; the first goes on the photo's entry, the others become entries of their own at the same moment (state `check`, no photo) for you to confirm.
- **Edit a reading**: the pencil on a row of the Readings table changes its time (m:ss), what, number and unit; over the API it is PATCH `{ms, label, value, unit}`. The table, chart and write-up follow.
- **Write-up**: the confirmed readings go after the transcript with their moments, and the model is asked to say what was read and how it changed.
- **Migration 200**: `notebooks.entries`, `notebooks.rec_started_at`, `notebook_photos`.

## API

The card: `POST /api/notebooks/:id/card` `{boardId?, x?, y?, w?, h?, page?, tab?, once?}` puts it on its board or moves, sizes or turns to a tab the one there (`tab`: transcript, notes, todos, readings); `POST /api/notebooks/:id/pages` is Put on the board; `POST /api/boards/:id/cards/open` `{notebook, ms?}` goes to it, at that moment. `POST /api/notebooks` takes `card: {…}` or `card: false`. `board_write` takes `notebooks: [{id, x, y, w, h, tab}]`, and `board_read` says what each card holds. `GET /api/notebooks?brief=true` leaves the words out.

`GET/POST /api/notebooks`, `GET/PATCH/DELETE /api/notebooks/:id`, `PUT/GET/DELETE /api/notebooks/:id/audio`, `POST /api/notebooks/:id/process` (`{writeUp: true}`: only the write-up), `POST /api/notebooks/:id/record` (`{inPage: true}`), `POST /api/notebooks/:id/entries`, `PATCH/DELETE /api/notebooks/:id/entries/:entryId`, `GET /api/notebooks/:id/entries/:entryId/photo`, `POST /api/notebooks/:id/record/stop`, `GET /api/notebooks/:id/record/level`, `GET/POST /api/reminders`, `PATCH/DELETE /api/reminders/:id`. Each is described in `GET /api/routes`. Events: `notebooks-changed`, `reminders-changed`, `reminder-fired`. Settings: `notebookSttProviderId`, `notebookSttModel`, `notebookVisionProviderId`, `notebookVisionModel`.

Example, from a file to a named, written-up meeting:

```
POST /api/notebooks {"title": "Pump project sync"}           → {id, boardId, …}
PUT  /api/notebooks/<id>/audio {"path": "/path/meeting.wav"}  → status transcribing … ready
PATCH /api/notebooks/<id> {"speakers": {"0": "Daniel", "1": "Sam"}}
GET  /api/reminders?notebookId=<id>
DELETE /api/notebooks/<id>/audio                              → hasAudio false, notes kept
```

At the bench:

```
POST  /api/notebooks/<id>/record {"inPage": true}             → recording; entries get their moment
POST  /api/notebooks/<id>/entries {"text": "Voltage 12.40 V"} → state ok, ms 8900
POST  /api/notebooks/<id>/entries {"photo": "data:image/jpeg;base64,…"} → state reading → check
PATCH /api/notebooks/<id>/entries/<entry> {"text": "Voltage 12.30 V"}   → corrected, state ok
PATCH /api/notebooks/<id>/entries/<entry> {"confirm": true}             → as read, state ok
POST  /api/notebooks/<id>/process {"writeUp": true}           → the write-up with the readings
```

**Proved on `ww1`** (13 Dec, the mock transcribing, reading photos and writing up; `pw/bench.mjs` in the harness): a 30 s page recording from a fake microphone, 3 photos of a drawn meter (12.30, 12.47, 12.62 V) and 2 typed readings (Voltage 12.40 V, Current 1.25 A) stamped at 0:03, 0:08, 0:13, 0:18, 0:23; the mock read 12.31 off the first photo, corrected to 12.30; the second confirmed during the recording, the third after it; the table, a Voltage chart of 4 points, the photos between the lines on the Transcript page; tapping the Current reading put the player at 0:18 and the second photo at 0:13; the write-up listed all five readings. Shots in `MultiZone2-shots/bench/`.

**Proved on `ww1`** (13 Dec, mock; `say` Daniel and Samantha, 26 s, 6 turns): with `MOCK_SPEAKERS=Ann,Bob,Cy` the transcript had 3 speakers (labels used; the splitter gave 2 on the same audio with the setting off); a to-do became a schedule (prompt = its text, with a daily one too) and another ran an automation (done, chat made, event held the to-do); a second recording on the board had its own pages and both Summary pages listed both; a browser in `?phone=1` at 390 px recorded and its audio was transcribed and written up on the computer. Shots in `MultiZone2-shots/notebook3/`.

## Not built yet (from the design)

- Readings said aloud are found when the recording is transcribed (not from the live preview).
- Matching a provider's speaker labels across parts by voice; a phone reading its computer's notebook (the notes come back by board sync, the progress by polling); a to-do's schedule or automation updating when the to-do changes.
- The project's words as a hint to whisper; editing the transcript text.
