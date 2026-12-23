-- The memories recalled for the turn that wrote an answer: a JSON list of ids, shown under it. The text
-- stays in `memories`, so deleting a memory leaves nothing of it here.
ALTER TABLE messages ADD COLUMN recalled_memories TEXT;
