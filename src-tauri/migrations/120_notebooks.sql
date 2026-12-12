-- Meeting notebook, phase 1 (docs/NOTEBOOK.md): a recording on a board, its transcript with speakers,
-- and a write-up on the board. The audio is a 16 kHz mono WAV file in the app's data folder (`notebooks/<id>.wav`),
-- not a row: an hour is ~115 MB. `audio_ms` stays after the audio is deleted, so the timestamps still read.
-- `segments`: [{start, end (ms), speaker (0-based), text}]; `speakers`: {"0": "Ana"} names given by the user;
-- `summary`: {summary, decisions: [..], todos: [{text, who?, due?}]}. Stays on its device (not synced): the board is.
CREATE TABLE notebooks (
  id TEXT PRIMARY KEY,
  board_id TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'new',
  progress TEXT NOT NULL DEFAULT '',
  error TEXT,
  has_audio INTEGER NOT NULL DEFAULT 0,
  audio_ms INTEGER NOT NULL DEFAULT 0,
  segments TEXT NOT NULL DEFAULT '[]',
  speakers TEXT NOT NULL DEFAULT '{}',
  summary TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX notebooks_board ON notebooks(board_id);

-- Reminders: a to-do from a notebook (or anything later) that notifies at `due_at` (ms). Synced, so the phone
-- notifies too; whether this device has already shown one is kept apart in `reminders_fired`, which is not.
CREATE TABLE reminders (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '',
  due_at INTEGER NOT NULL,
  done INTEGER NOT NULL DEFAULT 0,
  board_id TEXT,
  notebook_id TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX reminders_due ON reminders(done, due_at);
CREATE TABLE reminders_fired (
  reminder_id TEXT PRIMARY KEY,
  fired_at INTEGER NOT NULL
);

CREATE TRIGGER sync_reminders_insert AFTER INSERT ON reminders BEGIN
  DELETE FROM sync_log WHERE tbl = 'reminders' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('reminders', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_reminders_update AFTER UPDATE ON reminders BEGIN
  DELETE FROM sync_log WHERE tbl = 'reminders' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('reminders', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_reminders_delete AFTER DELETE ON reminders BEGIN
  DELETE FROM sync_log WHERE tbl = 'reminders' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('reminders', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;
