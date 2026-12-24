-- What Everything still has to do again: a source that failed to index (`index:<kind>:<id>`) or to be read for
-- decisions (`facts:chat:<id>`, `facts:mail:<id>`), tried again after `at`, longer each time.
CREATE TABLE brain_queue (
  key   TEXT PRIMARY KEY,
  tries INTEGER NOT NULL DEFAULT 0,
  at    INTEGER NOT NULL DEFAULT 0
);

-- A recording's words are read with its board, and a change to them does not change the board's row.
CREATE TRIGGER brain_notebook_update AFTER UPDATE OF title, segments, speakers, summary, entries ON notebooks BEGIN
  INSERT OR IGNORE INTO brain_queue (key) VALUES ('index:board:' || NEW.board_id);
END;
CREATE TRIGGER brain_notebook_delete AFTER DELETE ON notebooks BEGIN
  INSERT OR IGNORE INTO brain_queue (key) VALUES ('index:board:' || OLD.board_id);
END;
-- The recordings already there are read once more.
INSERT OR IGNORE INTO brain_queue (key) SELECT 'index:board:' || board_id FROM notebooks;

-- Which stored mail has been looked at (for decisions: when). What is here already counts as read for decisions: no old mail goes to a
-- model because of an update.
ALTER TABLE brain_mail ADD COLUMN facts_read INTEGER NOT NULL DEFAULT 0;
ALTER TABLE brain_mail ADD COLUMN people_read INTEGER NOT NULL DEFAULT 0;
UPDATE brain_mail SET facts_read = 1;
UPDATE brain_mail SET people_read = 1 WHERE id IN (SELECT src_id FROM brain_mentions WHERE src_kind = 'email');
