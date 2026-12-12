# Weekend features, tried with a real local model

*13 Dec 2026, w1. Model: `mlx-community--Qwen4-35B-A3B-oQ4e-mtp` (Qwen 35B, 3B active, sees pictures) on the user's local server, through the HTTP API on a fresh `ww1` profile. It is the server's only model: no embedding model, no speech model. Until now these were tried only with the scripted mock. Scripts and screenshots: `MultiZone2-shots/realmodel/`.*

| Feature | Result |
|---|---|
| Tools on demand | Worked |
| Everything (second brain) | Worked; one fix; full-text search only |
| Meeting notebook | Partly (no real transcription here); write-up and meter photo worked |
| Goals for research | Worked |
| Automations with a model condition | Worked |
| The agent's browser | Worked |
| Shared chat with a guest | Failed before the fix (no charts); worked after |

## Per feature

- **Tools on demand: worked.** With all 28 groups on, "chart these numbers" took `load_tools("render_graph")` then `render_chart`: one extra step. A browser form task took `load_tools("browser")` first, then went on: one extra step in 10. The model never named a held-back function directly, so the self-load path was not met with a real model (unit tests cover it). It also chose `smart_fetch` over the browser for a plain "read the heading" ask, which is right.
- **Everything: worked, one fix.** Twelve chats, read on their own (quiet time 0): decisions and to-dos were right and linked to the right chat. Six people found with no mistakes, no "user" or "assistant". "What did I decide about the sync conflict rule?" and "which sensor, and why?" answered correctly with the right numbered sources; an unrelated question said "Nothing in your chats… matches" and invented nothing. Problems: (1) the model listed the *assistant's* launch checklist as eight to-dos of the user's, and "the contact form will be filled…" and "chose a bar chart" as decisions from tool chats. **Fixed:** the extraction prompt now says to take them from what the user said or agreed to; the same chat then gave one to-do and one decision. (2) Topics are noisy (about four per chat, each seen once: "pump", "sales", "local page"); left. Embeddings: the server has no embedding model, so only full-text search was tried (it found everything asked).
- **Meeting notebook: partly.** Whisper is not available in a dev build (`supported: false`: no sidecar, and no system installs allowed), so the audio was not transcribed by a real speech model. A local stand-in returned the exact words of a two-voice `say` recording with speakers; from there the real model wrote a correct summary, the one decision, and three to-dos with the right people and dates ("by Friday" became 18 Dec, "before the twentieth" 20 Dec, "tomorrow morning" 14 Dec), each a reminder. A seven-segment-style multimeter photo ("12.40 V") was read as Voltage 12.4 V, held for the user to confirm as designed. Not checked: real whisper, the voice-print speaker split on this recording, a messy photo.
- **Goals for research: worked.** A general goal (compare three humidity sensors, finish line: comparison board plus one recommendation) was split into four items, run with web search on, and finished in about 25 minutes with a board of sourced findings. One worker (HDC1080) ended without posting to the board; the lead noticed and did that research itself, and said so. The finish-line check passed. Ran two workers at once on the shared server once; not repeated.
- **Automations with a model condition: worked.** A webhook chain "only if the model says yes to: is this urgent?" ran step 2 for "production database is down" (verdict yes) and skipped it for an office newsletter (verdict no). The one-word answer parsed both times. The first step's summary was wordier than asked (the model also commented that the message carried no logs); harmless.
- **The agent's browser: worked.** On a local form page (Playwright's Chromium) the model loaded the browser group, opened the page, looked, typed three fields, clicked Send: the click stopped for the **Submit, sign in, pay** approval, and after approving the page received the exact name, email and message. Nine steps, about 19 s.
- **Shared chat: failed, fixed.** A guest asked for a bar chart and got an ASCII picture: a shared chat keeps only the guest-safe tools, and that filter also removed `load_tools`, so the held-back chart tools were never offered. **Fixed:** a shared chat sends its tools in full (then filters). After the fix `render_chart` was called. The guest's shell request was refused in words ("I don't have a shell tool"), the guest set and its cap showed correctly. Also found: the date tool gave no weekday and the model said "Saturday" for a Sunday; **fixed**, it now returns `weekday`.

## Left

- Real whisper and speaker splitting on the real recording (needs an app build with the engine).
- Embeddings with a real embedding model.
- Topics are many and single-use; a floor of "seen in two places" or fewer per chat would calm the list.
- Everything's search and the notebook were tried through the API, not on screen.
