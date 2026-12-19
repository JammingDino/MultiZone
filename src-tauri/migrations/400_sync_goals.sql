-- Phone sync for goals (docs/GOALS.md, phase 3): the computer's goals, plan items and review cards reach a standalone
-- phone; the phone's answers on cards go back (see sync.rs: only goal_cards come back, answer columns only).

CREATE TRIGGER sync_goals_insert AFTER INSERT ON goals BEGIN
  DELETE FROM sync_log WHERE tbl = 'goals' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goals', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goals_update AFTER UPDATE ON goals BEGIN
  DELETE FROM sync_log WHERE tbl = 'goals' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goals', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goals_delete AFTER DELETE ON goals BEGIN
  DELETE FROM sync_log WHERE tbl = 'goals' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goals', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_items_insert AFTER INSERT ON goal_items BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_items' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_items', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_items_update AFTER UPDATE ON goal_items BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_items' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_items', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_items_delete AFTER DELETE ON goal_items BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_items' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_items', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_cards_insert AFTER INSERT ON goal_cards BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_cards' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_cards', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_cards_update AFTER UPDATE ON goal_cards BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_cards' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_cards', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_cards_delete AFTER DELETE ON goal_cards BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_cards' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_cards', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;

INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'goals', id, NULL FROM goals;
INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'goal_items', id, NULL FROM goal_items;
INSERT INTO sync_log (tbl, row_id, chat_id) SELECT 'goal_cards', id, NULL FROM goal_cards;
