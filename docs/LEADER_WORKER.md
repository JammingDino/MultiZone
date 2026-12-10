# Leader and worker mode: design options

*Draft, 10 Dec 2026. Design only; nothing here is built. From the release plan's "Leader and worker mode" idea: a smart lead (Claude) plans and checks, while cheap or local workers (such as Qwen4-35B-A3B on the Mac mini) make the edits and run the tests.*

## What the first test showed

From `HARNESS_COMPARISON.md`, "Leader and worker" (one rep of six tasks): a Sonnet lead with local workers solved 4 of 6 for $0.75. The local model alone solved 5 of 6 for $0. Sonnet alone solved about 5.5 of 6 for about $1.19. Three things drove the result:

1. **The lead's own planning and re-briefing was most of the spend.** The saving was about a third, not ten times, because each round the lead re-read the transcript and wrote a fresh brief.
2. **Slow workers hit the time cap.** The lead waited on each worker turn in full. Five of six cells hit the 45-minute cap.
3. **The win came where the worker alone failed** (django-13449: 6 minutes, $0.09). A lead helps by steering a stuck worker, not by redoing work the worker can already do.

So any design has to keep the lead's tokens small per check, keep the lead from re-briefing, and keep slow workers from holding everything up.

## Option A: the worker drives, and the lead is a checkpoint

The local model runs the task as an ordinary chat. At set points it calls a new `consult_lead` tool. A point is after a plan, before the final answer, or when the loop guard warns. The lead gets a bounded packet: the task, the worker's plan or diff, and the last test output. It answers in a few lines: go on, fix X, or try Y. That answer is the tool's result in the worker's own turn.

- **Spend:** each consult is one short lead call with no transcript re-read. Expect a few cents a task.
- **Time:** the worker never waits on a lead turn longer than one call. There is no re-briefing.
- **Risk:** the lead sees only what the packet holds, so a wrong diagnosis the worker never mentions goes unseen. A worker that never consults gets no help. The loop-guard trigger covers the worst case.
- **Build:** small. A tool on the worker's zone, a lead provider and model setting on the zone (the reviewer's provider and model pattern), and a cap on consults per turn.

## Option B: the lead plans once, and workers run in compete

The lead reads the issue and writes diagnoses once, as compete does now. Local workers are the candidates. Tests rank them, and the lead picks. The new straggler reports (BZ 6) let the lead message a looping worker or stop it, instead of waiting for it or re-briefing it.

- **Spend:** the lead makes about three calls (diagnose, any straggler nudges, pick), with no per-step oversight.
- **Time:** candidates run in parallel. A slow one no longer holds the result once another has passed, if the lead stops it.
- **Risk:** it needs a test command that tells good from bad. Without one, the lead's pick is a guess. Several local workers at once share one local GPU, so they run slower than one alone.
- **Build:** almost none. Compete needs a per-candidate zone or model (candidates run on the lead's zone today), plus `competeAutoPick` for unattended runs.

## Option C: a team in which the lead only reviews

The worker does the whole task. The lead runs once at the end, as the existing reviewer: a read-only agent on the lead's model. If it finds problems, it sends one fix round back to the worker, then stops.

- **Spend:** one review call, plus one fix round when needed. This is the cheapest option.
- **Time:** the worker's own time, plus one review.
- **Risk:** the lead never steers mid-task, so a worker stuck in a loop stays stuck until the step limit. This does nothing for the tasks the worker fails outright, which are the ones where the lead added value.
- **Build:** none for the mechanism (the reviewer exists). It needs the reviewer on a different provider than the zone, which `review.providerId` already allows.

## Recommendation

Start with **A**, with the loop-guard warning as one of its triggers. It goes straight at the two measured costs: no re-briefing, and no waiting on whole worker turns. It also aims the lead at the one case where it helped, a stuck worker. Keep **B** for tasks with a real test command, since the straggler work makes it usable now. **C** is a cheap baseline to bench against A.

To test A fairly, use tasks the local model fails alone, as the comparison says. Measure lead spend per solved task against Sonnet alone, and keep the 45-minute cap.

Questions for the user:
- Should the lead be per zone (a worker zone names its lead) or per chat?
- Should a consult that the lead answers with "start over" be allowed to reset the worker's turn?
