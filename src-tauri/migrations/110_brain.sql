-- Second brain, phase 1 (docs/SECOND_BRAIN.md, docs/designs/second-brain.md).
--
-- One index over chats, boards, memories and files. It is the knowledge index
-- (019, 060) rather than a parallel store: the brain's chunks live in
-- kb_documents / kb_chunks under a hidden project row `__brain__` (made by
-- `brain::ensure_project`), so chunking, vectors, FTS and fusion are shared.
-- Project folders and the global knowledge base keep their own rows and are
-- searched where they are (keyword only, so no query goes to a cloud model).

-- What a document is: 'chat' | 'board' | 'memory' (NULL for an indexed file),
-- the row it came from, when that last changed, and the project it belongs to
-- (for the project filter and the project opt-out).
ALTER TABLE kb_documents ADD COLUMN kind TEXT;
ALTER TABLE kb_documents ADD COLUMN source_id TEXT;
ALTER TABLE kb_documents ADD COLUMN source_at INTEGER;
ALTER TABLE kb_documents ADD COLUMN scope_project_id TEXT;

-- Where in the source a chunk starts (a message id, a board item id) and when
-- that was written, so a hit opens at the right message and sorts on a timeline.
ALTER TABLE kb_chunks ADD COLUMN ref TEXT;
ALTER TABLE kb_chunks ADD COLUMN at INTEGER;

-- Left out of the brain: kind 'chat' or 'project', and its id. Its own table
-- so the opt-out is not a column every chat and project row carries to the phone.
CREATE TABLE brain_optout (
  kind TEXT NOT NULL,
  id   TEXT NOT NULL,
  PRIMARY KEY (kind, id)
);

-- How far through sync_log (089) the brain has read: the log is its change feed.
CREATE TABLE brain_cursor (
  id  INTEGER PRIMARY KEY CHECK (id = 1),
  seq INTEGER NOT NULL DEFAULT 0
);
INSERT INTO brain_cursor (id, seq) VALUES (1, 0);

-- Decisions and to-dos pulled out of quiet chats in the background.
CREATE TABLE brain_facts (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL,          -- 'decision' | 'todo'
  text       TEXT NOT NULL,
  chat_id    TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  message_id TEXT,
  at         INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_brain_facts_chat ON brain_facts(chat_id);
CREATE INDEX idx_brain_facts_at ON brain_facts(at);

-- Which version of each chat the facts were taken from (its content hash), so
-- a chat is read again only when it changed.
CREATE TABLE brain_extracted (
  chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
  hash    TEXT NOT NULL,
  at      INTEGER NOT NULL
);
