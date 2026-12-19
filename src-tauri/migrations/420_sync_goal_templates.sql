-- Phone sync for goal templates (docs/designs/goals-p4-learning.md, step 4): computer to phone only
-- (sync.rs drops goal_templates from a phone's push). Same triggers as 400 gave goals.

CREATE TRIGGER sync_goal_templates_insert AFTER INSERT ON goal_templates BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_templates' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_templates', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_templates_update AFTER UPDATE ON goal_templates BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_templates' AND row_id = NEW.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_templates', NEW.id, NULL, 0, (SELECT origin FROM sync_meta WHERE id = 1));
END;

CREATE TRIGGER sync_goal_templates_delete AFTER DELETE ON goal_templates BEGIN
  DELETE FROM sync_log WHERE tbl = 'goal_templates' AND row_id = OLD.id;
  INSERT INTO sync_log (tbl, row_id, chat_id, deleted, origin)
  VALUES ('goal_templates', OLD.id, NULL, 1, (SELECT origin FROM sync_meta WHERE id = 1));
END;
