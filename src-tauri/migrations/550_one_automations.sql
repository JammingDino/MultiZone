-- Schedules become automations (docs/designs/one-automations.md): every scheduled run is a row of `triggers`, kind
-- 'schedule', with `as_schedule` 1. What a schedule had and an automation hadn't is added for all of them.
--
-- `chat_id`: its own run goes into this chat instead of a new one ('': into a chat, but none is set). No foreign key: what a
-- deleted chat does to it is said below. `watch_chat_id`: each run is given the end of this chat. `notice`: shown on it, not an error.
ALTER TABLE triggers ADD COLUMN chat_id TEXT;
ALTER TABLE triggers ADD COLUMN watch_chat_id TEXT;
ALTER TABLE triggers ADD COLUMN notice TEXT;
ALTER TABLE triggers ADD COLUMN created_by_chat_id TEXT;
ALTER TABLE triggers ADD COLUMN as_schedule INTEGER NOT NULL DEFAULT 0;

-- The same id, next run and switch, so nothing runs twice or is left out. An id an automation has already (both can be chosen
-- over the API) gets an ending. `runAt` on an interval keeps a start that is further away than one interval.
-- json_patch leaves out what is null.
INSERT INTO triggers (id, name, kind, zone_id, project_id, prompt, config, state, enabled, max_per_hour, last_fired_at, created_at, updated_at,
                      chat_id, watch_chat_id, notice, created_by_chat_id, as_schedule)
SELECT CASE WHEN EXISTS (SELECT 1 FROM triggers t WHERE t.id = s.id) THEN s.id || '-schedule' ELSE s.id END,
       s.name, 'schedule', s.zone_id, s.project_id, s.prompt,
       json_patch('{"waitForPlan":true}', json_object('repeat', s.repeat, 'intervalMinutes', s.interval_minutes, 'timeOfDay', s.time_of_day,
           'weekdays', CASE WHEN json_valid(s.weekdays) THEN json(s.weekdays) END, 'runAt', CASE WHEN s.repeat IN ('once', 'interval') THEN s.next_run_at END)),
       json_object('nextRunAt', s.next_run_at), s.enabled, 1000, s.last_run_at, s.created_at, s.updated_at,
       CASE WHEN s.target = 'chat' THEN COALESCE(s.chat_id, '') END, s.watch_chat_id, s.notice, s.created_by_chat_id, 1
  FROM scheduled_runs s;

-- What was kept of its runs, the last one, begins its history. One with a chat and no time was cut off (`note_cut_off`).
INSERT INTO trigger_runs (id, trigger_id, fired_at, finished_at, source, status, step, chat_id, error, steps_log)
SELECT lower(hex(randomblob(16))), CASE WHEN t.as_schedule = 1 THEN s.id ELSE s.id || '-schedule' END, COALESCE(s.last_run_at, s.updated_at), s.last_run_at,
       'it was its last run before schedules became automations', CASE WHEN s.last_run_at IS NULL OR s.last_error IS NOT NULL THEN 'failed' ELSE 'done' END, 1,
       s.last_chat_id, s.last_error,
       json_array(json_object('type', 'run', 'status', CASE WHEN s.last_run_at IS NULL OR s.last_error IS NOT NULL THEN 'failed' ELSE 'done' END, 'chatId', s.last_chat_id, 'error', s.last_error))
  FROM scheduled_runs s JOIN triggers t ON t.id = s.id
 WHERE s.last_run_at IS NOT NULL OR s.last_chat_id IS NOT NULL;

-- The old rows stay until the move has shown itself, read by nothing: see the design for when to drop them.
DROP TRIGGER scheduled_runs_zone_deleted;
ALTER TABLE scheduled_runs RENAME TO scheduled_runs_old;
CREATE TRIGGER schedule_gone AFTER DELETE ON triggers WHEN old.as_schedule = 1
BEGIN
  DELETE FROM scheduled_runs_old WHERE id = old.id;
END;

-- What a deleted zone and a deleted chat did to a schedule, they still do.
CREATE TRIGGER triggers_zone_deleted BEFORE DELETE ON zones
BEGIN
  UPDATE triggers
     SET notice = CASE WHEN chat_id IS NULL THEN 'Its zone "' || old.name || '" was deleted, so it runs on the default zone.' ELSE notice END, zone_id = NULL
   WHERE zone_id = old.id AND as_schedule = 1;
END;
CREATE TRIGGER triggers_chat_deleted BEFORE DELETE ON chats
BEGIN
  DELETE FROM triggers WHERE chat_id = old.id AND as_schedule = 1;
  UPDATE triggers SET enabled = 0, updated_at = updated_at + 1, notice = 'The chat it adds to was deleted, so it was turned off. Pick another chat, then turn it on.' WHERE chat_id = old.id;
  UPDATE triggers SET watch_chat_id = NULL WHERE watch_chat_id = old.id;
END;

-- The schedules as they were read before.
CREATE VIEW scheduled_runs AS
SELECT t.id, t.name, t.prompt, CASE WHEN t.chat_id IS NULL THEN 'new_chat' ELSE 'chat' END AS target, NULLIF(t.chat_id, '') AS chat_id, t.zone_id, t.project_id, t.watch_chat_id,
       json_extract(t.config, '$.repeat') AS repeat, json_extract(t.config, '$.intervalMinutes') AS interval_minutes, json_extract(t.config, '$.timeOfDay') AS time_of_day,
       json_extract(t.config, '$.weekdays') AS weekdays, json_extract(t.state, '$.nextRunAt') AS next_run_at, t.enabled,
       (SELECT r.finished_at FROM trigger_runs r WHERE r.trigger_id = t.id AND r.finished_at IS NOT NULL AND r.status != 'skipped' ORDER BY r.fired_at DESC LIMIT 1) AS last_run_at,
       (SELECT r.chat_id FROM trigger_runs r WHERE r.trigger_id = t.id AND r.chat_id IS NOT NULL ORDER BY r.fired_at DESC LIMIT 1) AS last_chat_id,
       COALESCE(t.last_error, (SELECT r.error FROM trigger_runs r WHERE r.trigger_id = t.id AND r.finished_at IS NOT NULL AND r.status != 'skipped' ORDER BY r.fired_at DESC LIMIT 1)) AS last_error,
       t.notice, t.created_by_chat_id, t.created_at, t.updated_at
  FROM triggers t WHERE t.as_schedule = 1;
