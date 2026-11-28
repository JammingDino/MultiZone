-- Deep research with one agent (0.22.x).
--
-- One row per research run: the question, its budget, what it has spent, the
-- sources it read (numbered in reading order, which is the [n] the answer
-- cites) and its notes. A run is armed (`queued`) by `/research` or the API,
-- taken by the chat's next turn (`running`), and ends `done` (it answered) or
-- `stopped` (the turn ended some other way). The JSON columns are lists the
-- run appends to; they are read whole, never queried into.
CREATE TABLE research_runs (
  id                TEXT PRIMARY KEY,
  chat_id           TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  turn_id           TEXT,
  question          TEXT NOT NULL,
  status            TEXT NOT NULL DEFAULT 'queued',
  max_searches      INTEGER NOT NULL,
  max_fetches       INTEGER NOT NULL,
  searches          INTEGER NOT NULL DEFAULT 0,
  fetches           INTEGER NOT NULL DEFAULT 0,
  queries           TEXT NOT NULL DEFAULT '[]',
  sources           TEXT NOT NULL DEFAULT '[]',
  sub_questions     TEXT NOT NULL DEFAULT '[]',
  notes             TEXT NOT NULL DEFAULT '[]',
  stop_reason       TEXT,
  answer_message_id TEXT,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL
);
CREATE INDEX idx_research_runs_chat ON research_runs(chat_id, created_at);
