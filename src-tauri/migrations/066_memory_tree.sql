-- Memory topics (30 Nov): a memory can sit under a topic. A topic is a row
-- with `title` set; its `content` is a one- or two-sentence summary (may be
-- empty). `parent_id` is a topic in the same scope, NULL for the scope's top
-- level. Plain text, not a foreign key, like `origin_chat_id`: deleting a
-- topic moves its children up to its parent in Rust, so no fact goes with it.
-- Existing rows stay where they were: at the top level of their scope.
ALTER TABLE memories ADD COLUMN parent_id TEXT;
ALTER TABLE memories ADD COLUMN title TEXT;
CREATE INDEX IF NOT EXISTS idx_memories_parent ON memories(parent_id);
