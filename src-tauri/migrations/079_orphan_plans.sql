-- Plans whose chat was deleted (sweep 10). Plans have no foreign key onto
-- chats, and until 0.23.3 deleting a chat left its plans behind: the steps
-- (held in the row) and the plan's document. The rows go here; the documents,
-- which SQL can't reach, are swept at startup by `plans::sweep_orphan_docs`.
-- Idempotent: a second run finds nothing to delete.
DELETE FROM plans WHERE chat_id NOT IN (SELECT id FROM chats);
