-- A topic's summary is stale once something under it changed after it was
-- written. A fact added or edited under it says so by its own updated_at; one
-- moved out or deleted leaves nothing behind to compare, so the topic keeps
-- when its contents last lost something (sweep 32). Triggers, so every path
-- that moves or deletes a memory — the manager, the API, the model's tools,
-- the entry cap — marks it alike.
ALTER TABLE memories ADD COLUMN contents_changed_at INTEGER;

CREATE TRIGGER memories_left_topic_on_delete AFTER DELETE ON memories
WHEN old.parent_id IS NOT NULL
BEGIN
  UPDATE memories SET contents_changed_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
  WHERE id = old.parent_id;
END;

CREATE TRIGGER memories_left_topic_on_move AFTER UPDATE OF parent_id ON memories
WHEN old.parent_id IS NOT NULL AND new.parent_id IS NOT old.parent_id
BEGIN
  UPDATE memories SET contents_changed_at = CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER)
  WHERE id = old.parent_id;
END;
