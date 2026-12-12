-- Goals phase 2 (docs/GOALS.md): a goal is `code` (a git folder, as in phase 1) or `general`
-- (research, writing, planning: no folder; workers report results that go on the goal's board).
-- `finish_line` is what the lead judges a general goal done against (the description when NULL);
-- `finish_checks` counts those judgements, so a lead that keeps finding gaps stops to ask.
ALTER TABLE goals ADD COLUMN kind TEXT NOT NULL DEFAULT 'code';
ALTER TABLE goals ADD COLUMN finish_line TEXT;
ALTER TABLE goals ADD COLUMN board_id TEXT REFERENCES boards(id) ON DELETE SET NULL;
ALTER TABLE goals ADD COLUMN finish_checks INTEGER NOT NULL DEFAULT 0;
