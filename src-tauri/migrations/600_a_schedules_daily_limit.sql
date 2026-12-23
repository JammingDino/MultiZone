-- What a schedule spends counts towards the daily limit of the automation whose agent made it (triggers::caps).
-- `made_by` is that automation: the first of the line, so one that has it set is never named by another. None: the user made
-- the schedule or gave it a limit of its own, or it is from before this version.
ALTER TABLE triggers ADD COLUMN made_by TEXT;

-- One of them deleted: what it spent today stays counted, and where it had the limit, the first schedule it made has it now,
-- for the others too. However it is deleted (with the chat it adds to, for one).
CREATE TRIGGER triggers_limit_kept BEFORE DELETE ON triggers
WHEN old.made_by IS NOT NULL OR EXISTS (SELECT 1 FROM triggers WHERE made_by = old.id)
BEGIN
  INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, event, status, error, cost_micros)
  SELECT lower(hex(randomblob(16))), p.id, s.now, s.now, 'one that shared its daily limit was deleted', '{"leftOut":0}', 'skipped',
         '"' || old.name || '" was deleted. What it spent today still counts towards the daily limit.', s.spent
    FROM triggers p, (
      SELECT CAST(strftime('%s', 'now') AS INTEGER) * 1000 AS now,
             (SELECT COALESCE(SUM(cost_micros), 0) FROM trigger_runs WHERE trigger_id = old.id AND fired_at >= m.at)
           + (SELECT COALESCE(SUM(json_extract(a.value, '$.costMicros')), 0) FROM trigger_runs r, json_each(r.steps_log) s, json_each(s.value, '$.attempts') a
               WHERE r.trigger_id = old.id AND r.fired_at < m.at AND r.fired_at > m.at - 2592000000 AND json_extract(a.value, '$.at') >= m.at) AS spent
        FROM (SELECT CAST(strftime('%s', 'now', 'localtime', 'start of day', 'utc') AS INTEGER) * 1000 AS at) m) s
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
