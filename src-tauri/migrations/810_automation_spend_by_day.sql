-- What each automation's runs cost, by the local day it was booked on (triggers::spent_today). The database keeps it, so no way
-- of booking a cost can leave it out: a run that goes on for days counts on each of them what it spent there.
CREATE TABLE trigger_spend_daily (
  trigger_id TEXT NOT NULL REFERENCES triggers(id) ON DELETE CASCADE,
  day TEXT NOT NULL,                -- YYYY-MM-DD, local
  micros INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (trigger_id, day)
) WITHOUT ROWID;

-- Today's so far, as it was counted until now: today's runs, and the tries that older runs made today. No odd row may stop the
-- update: a run whose automation is gone is left out, only objects are read as JSON, and TOTAL can't overflow.
INSERT INTO trigger_spend_daily
SELECT trigger_id, date('now', 'localtime'), CAST(TOTAL(micros) AS INTEGER) FROM (
  SELECT trigger_id, cost_micros AS micros FROM trigger_runs WHERE date(fired_at / 1000, 'unixepoch', 'localtime') = date('now', 'localtime')
  UNION ALL
  SELECT r.trigger_id, json_extract(CASE WHEN a.type = 'object' THEN a.value ELSE '{}' END, '$.costMicros')
    FROM trigger_runs r, json_each(CASE WHEN json_valid(r.steps_log) THEN r.steps_log ELSE '[]' END) s,
         json_each(CASE WHEN s.type = 'object' THEN s.value ELSE '{}' END, '$.attempts') a
   WHERE date(r.fired_at / 1000, 'unixepoch', 'localtime') < date('now', 'localtime')
     AND json_extract(CASE WHEN s.type = 'object' THEN s.value ELSE '{}' END, '$.status') NOT IN ('running', 'retrying')
     AND date(json_extract(CASE WHEN a.type = 'object' THEN a.value ELSE '{}' END, '$.at') / 1000, 'unixepoch', 'localtime') = date('now', 'localtime'))
 WHERE trigger_id IN (SELECT id FROM triggers)
 GROUP BY trigger_id HAVING TOTAL(micros) > 0;

CREATE TRIGGER trigger_runs_spent_new AFTER INSERT ON trigger_runs
WHEN new.cost_micros != 0 AND EXISTS (SELECT 1 FROM triggers WHERE id = new.trigger_id)
BEGIN
  INSERT INTO trigger_spend_daily (trigger_id, day, micros) VALUES (new.trigger_id, COALESCE(date(new.fired_at / 1000, 'unixepoch', 'localtime'), date('now', 'localtime')), new.cost_micros)
    ON CONFLICT (trigger_id, day) DO UPDATE SET micros = micros + excluded.micros;
END;

CREATE TRIGGER trigger_runs_spent AFTER UPDATE OF cost_micros ON trigger_runs
WHEN new.cost_micros != old.cost_micros AND EXISTS (SELECT 1 FROM triggers WHERE id = new.trigger_id)
BEGIN
  INSERT INTO trigger_spend_daily (trigger_id, day, micros) VALUES (new.trigger_id, date('now', 'localtime'), new.cost_micros - old.cost_micros)
    ON CONFLICT (trigger_id, day) DO UPDATE SET micros = micros + excluded.micros;
END;

-- Chats that spend for a run outside its steps (triggers::aside): one its answer was handed to, or one whose sub-agents went on
-- after the step. `before`: what the chat had cost when that began, or was last booked. `held`: the daily limit stops it.
CREATE TABLE trigger_aside (
  chat_id TEXT NOT NULL,
  run_id TEXT NOT NULL REFERENCES trigger_runs(id) ON DELETE CASCADE,
  before INTEGER NOT NULL,
  held INTEGER NOT NULL DEFAULT 1,
  PRIMARY KEY (chat_id, run_id)
) WITHOUT ROWID;

-- The run a chat worked for when a usage limit stopped it: what goes on there after the wait is that run's money too.
ALTER TABLE limit_resumes ADD COLUMN run_id TEXT;

-- As migration 600 made it, with the day's sum from the table above.
DROP TRIGGER IF EXISTS triggers_limit_kept;
CREATE TRIGGER triggers_limit_kept BEFORE DELETE ON triggers
WHEN old.made_by IS NOT NULL OR EXISTS (SELECT 1 FROM triggers WHERE made_by = old.id)
BEGIN
  INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, event, status, error, cost_micros)
  SELECT lower(hex(randomblob(16))), p.id, s.now, s.now, 'one that shared its daily limit was deleted', '{"leftOut":0}', 'skipped',
         '"' || old.name || '" was deleted. What it spent today still counts towards the daily limit.', s.spent
    FROM triggers p, (
      SELECT CAST(strftime('%s', 'now') AS INTEGER) * 1000 AS now,
             (SELECT COALESCE(SUM(micros), 0) FROM trigger_spend_daily WHERE trigger_id = old.id AND day = date('now', 'localtime')) AS spent) s
   WHERE p.id = COALESCE(old.made_by, (SELECT id FROM triggers WHERE made_by = old.id ORDER BY created_at, id LIMIT 1))
     AND CASE WHEN old.made_by IS NULL THEN old.daily_cap_micros ELSE p.daily_cap_micros END IS NOT NULL AND s.spent > 0;

  -- With no limit there is nothing to hand on.
  UPDATE triggers SET made_by = CASE WHEN old.daily_cap_micros IS NOT NULL THEN (SELECT id FROM triggers WHERE made_by = old.id ORDER BY created_at, id LIMIT 1) END
   WHERE made_by = old.id;
  -- The first one names itself now.
  UPDATE triggers
     SET made_by = NULL, daily_cap_micros = MIN(COALESCE(daily_cap_micros, old.daily_cap_micros), old.daily_cap_micros), updated_at = updated_at + 1,
         notice = '"' || old.name || '" was deleted. Its limit of $' || printf('%.2f', old.daily_cap_micros / 1e6) || ' a day is this one''s now.'
   WHERE made_by = id;
END;
