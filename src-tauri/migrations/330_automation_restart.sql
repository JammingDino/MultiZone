-- What an automation does about MultiZone closing (docs/TRIGGERS.md, "If MultiZone closes"). Both off, as before.
-- `carry_on`: a run cut off goes on from its last finished step. `catch_up`: how many of the things that happened
-- meanwhile it runs for, newest first (0: none).
ALTER TABLE triggers ADD COLUMN carry_on INTEGER NOT NULL DEFAULT 0;
ALTER TABLE triggers ADD COLUMN catch_up INTEGER NOT NULL DEFAULT 0;
-- How often the step a run is on was picked up after a close (a crash loop ends in a question), and the call with an
-- effect it last began: {chatId, messageId, callId, tool, args}. Written before the call, so one a close cut off shows.
ALTER TABLE trigger_runs ADD COLUMN resumes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE trigger_runs ADD COLUMN in_call TEXT;
-- The files a catching-up folder automation has dealt with, and what they looked like then (size and time). The row
-- with an empty path holds the settings the list was made under. `missed`: let go by, still new when saved again.
CREATE TABLE IF NOT EXISTS trigger_files (
    trigger_id TEXT NOT NULL REFERENCES triggers(id) ON DELETE CASCADE,
    path       TEXT NOT NULL,
    sig        TEXT NOT NULL,
    missed     INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (trigger_id, path)
) WITHOUT ROWID;
