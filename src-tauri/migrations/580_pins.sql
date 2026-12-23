-- 0.23.13: chats and boards pinned to the top of the sidebar's Recent list. A table of its own, not a column: a pinned
-- board would sync as a changed board, all its ink with it, and clash with drawing done on the other device.
CREATE TABLE pins (
  kind TEXT NOT NULL,              -- 'chat' or 'board'
  id TEXT NOT NULL,
  pinned_at INTEGER NOT NULL,      -- ms
  PRIMARY KEY (kind, id)
);

-- A pin goes with what it pins.
CREATE TRIGGER pins_chat_gone AFTER DELETE ON chats BEGIN DELETE FROM pins WHERE kind = 'chat' AND id = OLD.id; END;
CREATE TRIGGER pins_board_gone AFTER DELETE ON boards BEGIN DELETE FROM pins WHERE kind = 'board' AND id = OLD.id; END;

-- Phone sync (sync.rs), as for chat_tags. `chat_id` keeps a locked chat's pin on its device.
CREATE TRIGGER sync_pins_insert AFTER INSERT ON pins BEGIN
  DELETE FROM sync_log WHERE tbl = 'pins' AND row_id = NEW.kind || '|' || NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('pins', NEW.kind || '|' || NEW.id, CASE NEW.kind WHEN 'chat' THEN NEW.id END, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_pins_update AFTER UPDATE ON pins BEGIN
  DELETE FROM sync_log WHERE tbl = 'pins' AND row_id = NEW.kind || '|' || NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('pins', NEW.kind || '|' || NEW.id, CASE NEW.kind WHEN 'chat' THEN NEW.id END, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_pins_delete AFTER DELETE ON pins BEGIN
  DELETE FROM sync_log WHERE tbl = 'pins' AND row_id = OLD.kind || '|' || OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('pins', OLD.kind || '|' || OLD.id, CASE OLD.kind WHEN 'chat' THEN OLD.id END, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;
