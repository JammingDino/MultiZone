# Meeting and lab notebook

*12 Dec 2026, w3. Design only; nothing is built. For a quick yes.*

## What you get

- **Press Record** on the phone or the computer in a meeting or at the bench. Words appear as you go.
- **Afterwards, a board page** with a summary, the decisions, and to-dos (with who and when), plus the transcript. Tap a line to hear that moment.
- **At the bench**, snap photos and say or type readings ("pH 7.2", "14.3 V"). Each lands on the board in time order with its photo; readings become a table and a chart.
- **Next time, it remembers**: a new meeting links to the last one's open to-dos, and the second brain can search every notebook.

## How it fits what exists

Reused:
- **Boards** (Workings): pages, notes, text, photos, and a recorded sound per board whose strokes already carry their time into it (`board_audio`, migration 092). That is the timeline this needs.
- **`board_write`** (`tools/boards.rs`): an agent already adds notes, boxes and text to a board.
- **Dictation**: the provider route (`stt_api.rs`), the local whisper.cpp server (`local_stt.rs`), and the phone's live partial transcripts.
- **The phone**: boards open and sync on the standalone phone, the screen-off keep-alive service keeps a long recording going, and the share sheet brings in photos.
- **OCR and vision** for photos of instrument displays; **charts** (`ChartBlock`) for readings.

New:
- **Long recordings**: split into slices of about 30 seconds with timestamps, each transcribed on its own, so an hour-long meeting works and a dropped slice is retried, not the whole hour.
- A **Notebook board** layout: transcript lane, photos and readings in time order, and the summary page an agent writes when you stop.
- A **readings parser** ("pH 7.2 at 14:05") into a small table on the board.
- More than one recording per board (today it is one), and phone recordings copied to the computer when it can be reached (today audio stays on the device that made it).
- Entry points: "New notebook" in the New chat row, the palette, and a Record button on any board.

## Phases

1. **Record, transcribe, write it up** (about 1.5 weeks). Desktop and phone; sliced transcription with timestamps; on Stop an agent writes summary, decisions and to-dos onto a new page; tap-to-hear.
2. **Bench mode** (about 1 week). Photos and readings stamped in time, the readings table and chart, numbers read off photos by a vision model.
3. **Who said what, and follow-ups** (about 1 week). Speaker names (you name the voices; a provider that labels speakers if one is set), to-dos sent to schedules or triggers, several recordings per board, phone audio copied to the computer.

## Risks and costs

- **Consent.** Recording people needs their agreement. A visible recording badge shows the whole time, and the first use reminds you to ask.
- **Privacy.** Audio sent to a cloud transcriber leaves the machine. The default is your computer's own whisper; a phone away from home sends its audio to the computer over Tailscale.
- **Disk.** About 0.5-1 MB per minute; an hour is 30-60 MB. Audio can be deleted while keeping the notes.
- **Battery.** An hour of recording on the phone; the keep-alive service keeps it running, at a battery cost.
- **Accuracy.** Whisper mishears names and jargon. The project's words are passed to it as a hint, and the transcript is editable.

## Decisions for you

1. **Transcribe on your computer's whisper by default**, even from the phone (over Tailscale), and a cloud service only if you pick one? *Recommended: yes.*
2. **Keep the audio after transcribing**, with a "delete audio, keep notes" button? *Recommended: yes.*
3. **Phase 1 without speaker names** (who said what comes in phase 3)? *Recommended: yes.*
4. **To-dos stay on the board in phase 1** rather than becoming reminders on their own? *Recommended: yes.*
