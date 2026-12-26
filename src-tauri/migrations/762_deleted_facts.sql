-- A decision or to-do deleted from Everything stays deleted: its row stays, hidden, so that reading the chat again
-- knows it. A meeting notebook's are read from its write-up, which keeps them: those deleted are listed by their words.
ALTER TABLE brain_facts ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0;
CREATE TABLE brain_note_deleted (
  notebook_id TEXT NOT NULL REFERENCES notebooks(id) ON DELETE CASCADE,
  text        TEXT NOT NULL,
  PRIMARY KEY (notebook_id, text)
);
