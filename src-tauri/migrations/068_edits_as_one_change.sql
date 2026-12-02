-- Edits as one change (0.23.3).
--
-- A multi-file `edit` stages one row per file in the review queue; the rows
-- share a `change_id` so they are applied or discarded together. NULL for a
-- row staged on its own.
ALTER TABLE staged_edits ADD COLUMN change_id TEXT;
