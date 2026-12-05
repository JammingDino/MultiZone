-- A discarded staged edit is kept, marked, rather than deleted, so applying or
-- discarding it again can answer "already discarded" (409) instead of a 404
-- that reads as if it never existed (sweep 35).
ALTER TABLE staged_edits ADD COLUMN discarded_at INTEGER;
