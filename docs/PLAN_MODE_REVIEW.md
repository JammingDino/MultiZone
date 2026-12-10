# Plan mode review (10 Dec, w2)

Driven on the mock at 1440 and 390: a 5-step plan, editing and skipping steps, Comment into a revised plan, approving it, Stop then Continue, a model that ends with a step unticked, approval in words, a chat with two sub-agents, and the API's edge cases. The ranked friction is below; the fixes are done, the proposals wait for a yes or no.

## Fixed

1. A stop-after-step sent to a plan still waiting no longer stops its run after the first step once approved; it answers 400.
2. A step you skipped stays skipped when the model reports progress; it used to be turned back into pending or done and run.
3. A plan whose turn ended by itself reads "Paused at 4/5" (card, strip, tasks panel, workspace line); only your Stop reads "Stopped".
4. The plan card in the thread keeps its title on a phone; the chip and Open plan wrap under it.
5. The plan-mode composer hint fits a 390 px box ("Say “go ahead”, or what to change…").
6. `GET /api/plans/:id` returns one plan, so a client holding an id from approve or continue can read it again.

## Proposals (yes or no)

1. **Approve and Continue in one API call.** An API client no longer has to send the hidden "Approved" turn itself. How: `run: true` on `POST /api/plans/:id/approve` and `/continue` sends that same turn server-side; default off.
2. **A finished run no longer reads "Paused at 4/5".** When the model says it is done with the last step still unticked, the plan settles properly. How: when a turn ends with every remaining step in progress and no tool call in its last round, run one short follow-up asking the model to tick them or say what is left.
3. **One Continue, not up to four.** A stopped plan shows Continue on the card, the strip, the panel and the "You stopped this run" banner. How: keep the banner and the strip, show the others as status only.
4. **A revision keeps your skips and edits.** After Comment, the revised plan loses the steps you skipped and reworded. How: match the new steps to the old by title and carry the skip over, marked "kept from your version".
5. **Approve up to step N.** Run the first steps and look before the rest. How: a "Run to here" on each step that skips nothing but stops the run after it, using the existing stop-after-step.
6. **One checklist in the thread.** A reply with text between tool calls shows the plan twice, an old "1 of 5 done" and the final one. How: render only the latest checklist of a turn and fold the earlier ones into "Worked through n steps".
7. **Parsed steps in the API.** `steps` comes back as a JSON string, so every client parses it twice. How: add `stepList` (an array) beside it, leaving `steps` as is.

Not checked: a real model (the local model was busy), the native window, a real phone, Windows.
