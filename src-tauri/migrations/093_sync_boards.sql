-- Phone sync for boards (docs/WORKINGS.md, docs/PHONE_STANDALONE.md): a board is one row (title, items,
-- pages, paper, ...), so syncing it is the same trigger log as chats. board_versions and board_audio
-- are NOT logged: versions are per-device history, and audio can be 24 MB.

CREATE TRIGGER sync_boards_insert AFTER INSERT ON boards BEGIN
  DELETE FROM sync_log WHERE tbl = 'boards' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('boards', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_boards_update AFTER UPDATE ON boards BEGIN
  DELETE FROM sync_log WHERE tbl = 'boards' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('boards', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_boards_delete AFTER DELETE ON boards BEGIN
  DELETE FROM sync_log WHERE tbl = 'boards' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('boards', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'boards', id, NULL FROM boards;
