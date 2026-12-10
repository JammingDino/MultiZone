-- Phone sync (phase B, docs/PHONE_STANDALONE.md). Every insert, update and
-- delete on the synced tables is logged here by trigger, so no code path can
-- forget to mark a change, and a delete leaves a tombstone. One row per synced
-- row: a newer change replaces the older one and takes a new, larger seq.
-- `origin` is who made the change: NULL on this device, or the peer whose
-- rows `sync::apply` was writing (read from sync_meta inside its transaction).
-- `chat_id` lets a tombstone for a message still say which chat it was in.
CREATE TABLE sync_log (
  seq     INTEGER PRIMARY KEY AUTOINCREMENT,
  tbl     TEXT NOT NULL,
  row_id  TEXT NOT NULL,
  chat_id TEXT,
  deleted INTEGER NOT NULL DEFAULT 0,
  origin  TEXT,
  UNIQUE (tbl, row_id)
);
CREATE INDEX idx_sync_log_chat ON sync_log(chat_id);
-- Every trigger first deletes the row's previous entry by (tbl, row_id); without this each write scans the log.
CREATE INDEX idx_sync_log_row ON sync_log(tbl, row_id);

CREATE TABLE sync_meta (id INTEGER PRIMARY KEY CHECK (id = 1), origin TEXT);
INSERT INTO sync_meta (id, origin) VALUES (1, NULL);

CREATE TRIGGER sync_tags_insert AFTER INSERT ON tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'tags' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('tags', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_tags_update AFTER UPDATE ON tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'tags' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('tags', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_tags_delete AFTER DELETE ON tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'tags' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('tags', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'tags', id, NULL FROM tags;

CREATE TRIGGER sync_chats_insert AFTER INSERT ON chats BEGIN
  DELETE FROM sync_log WHERE tbl = 'chats' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chats', NEW.id, NEW.id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_chats_update AFTER UPDATE ON chats BEGIN
  DELETE FROM sync_log WHERE tbl = 'chats' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chats', NEW.id, NEW.id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_chats_delete AFTER DELETE ON chats BEGIN
  DELETE FROM sync_log WHERE tbl = 'chats' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chats', OLD.id, OLD.id, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'chats', id, id FROM chats;

CREATE TRIGGER sync_messages_insert AFTER INSERT ON messages BEGIN
  DELETE FROM sync_log WHERE tbl = 'messages' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('messages', NEW.id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_messages_update AFTER UPDATE ON messages BEGIN
  DELETE FROM sync_log WHERE tbl = 'messages' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('messages', NEW.id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_messages_delete AFTER DELETE ON messages BEGIN
  DELETE FROM sync_log WHERE tbl = 'messages' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('messages', OLD.id, OLD.chat_id, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'messages', id, chat_id FROM messages;

CREATE TRIGGER sync_chat_tags_insert AFTER INSERT ON chat_tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'chat_tags' AND row_id = NEW.chat_id || '|' || NEW.tag_id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chat_tags', NEW.chat_id || '|' || NEW.tag_id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_chat_tags_update AFTER UPDATE ON chat_tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'chat_tags' AND row_id = NEW.chat_id || '|' || NEW.tag_id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chat_tags', NEW.chat_id || '|' || NEW.tag_id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_chat_tags_delete AFTER DELETE ON chat_tags BEGIN
  DELETE FROM sync_log WHERE tbl = 'chat_tags' AND row_id = OLD.chat_id || '|' || OLD.tag_id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('chat_tags', OLD.chat_id || '|' || OLD.tag_id, OLD.chat_id, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'chat_tags', chat_id || '|' || tag_id, chat_id FROM chat_tags;

CREATE TRIGGER sync_memories_insert AFTER INSERT ON memories BEGIN
  DELETE FROM sync_log WHERE tbl = 'memories' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('memories', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_memories_update AFTER UPDATE ON memories BEGIN
  DELETE FROM sync_log WHERE tbl = 'memories' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('memories', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_memories_delete AFTER DELETE ON memories BEGIN
  DELETE FROM sync_log WHERE tbl = 'memories' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('memories', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'memories', id, NULL FROM memories;

CREATE TRIGGER sync_plans_insert AFTER INSERT ON plans BEGIN
  DELETE FROM sync_log WHERE tbl = 'plans' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('plans', NEW.id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_plans_update AFTER UPDATE ON plans BEGIN
  DELETE FROM sync_log WHERE tbl = 'plans' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('plans', NEW.id, NEW.chat_id, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_plans_delete AFTER DELETE ON plans BEGIN
  DELETE FROM sync_log WHERE tbl = 'plans' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('plans', OLD.id, OLD.chat_id, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'plans', id, chat_id FROM plans;
