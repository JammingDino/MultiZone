-- A chat (or a project with its chats) deleted with Undo still on offer: out of every list and search, its rows whole
-- until the time is over. NULL: not deleted. One deletion's rows share the value, which is what Undo and the end go by.
ALTER TABLE chats ADD COLUMN deleting_at INTEGER;
ALTER TABLE chats ADD COLUMN deleting_sets INTEGER NOT NULL DEFAULT 0; -- with the study sets it made
ALTER TABLE projects ADD COLUMN deleting_at INTEGER;
CREATE INDEX chats_deleting ON chats(deleting_at) WHERE deleting_at IS NOT NULL;
