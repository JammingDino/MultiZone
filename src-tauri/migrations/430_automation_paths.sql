-- Automations that go two ways (docs/TRIGGERS.md, "Two ways"). Steps carry their own joining in their JSON (`after`), so
-- every automation from before this stays the one line it was.
-- `run_name`: what the automation's own run (step 1) is called; the other steps keep their name in their JSON.
ALTER TABLE triggers ADD COLUMN run_name TEXT;
-- What a run does, as it was when the run began ({prompt, zoneId, steps}): a change made meanwhile waits for the next
-- run, so two paths can't disagree about it. None on runs from before this: they go by the automation.
ALTER TABLE trigger_runs ADD COLUMN flow TEXT;
