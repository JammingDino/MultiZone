-- A goal's real finish time, for the weekly summary (it used updated_at, which moves on any later note).
ALTER TABLE goals ADD COLUMN finished_at INTEGER;
UPDATE goals SET finished_at = updated_at WHERE status = 'done';
