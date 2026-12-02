-- The last board row (work_notes rowid) a lead has been told conflicts up to,
-- so a restart doesn't report every past conflict again.
ALTER TABLE chats ADD COLUMN conflicts_seen INTEGER NOT NULL DEFAULT 0;
-- Conflicts already on the board were reported before the mark was kept.
UPDATE chats SET conflicts_seen = (SELECT COALESCE(MAX(rowid), 0) FROM work_notes);
