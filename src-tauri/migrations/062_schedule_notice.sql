-- A note shown on a scheduled run that still runs but not as it was set up:
-- its zone was deleted, so it now runs on the default zone. Not an error (the
-- run works), so not last_error. Cleared when the run is edited.
ALTER TABLE scheduled_runs ADD COLUMN notice TEXT;

-- BEFORE, so zone_id still names the zone; the foreign key sets it NULL after.
CREATE TRIGGER scheduled_runs_zone_deleted BEFORE DELETE ON zones
BEGIN
  UPDATE scheduled_runs
     SET notice = 'Its zone "' || old.name || '" was deleted, so it runs on the default zone.'
   WHERE zone_id = old.id AND target = 'new_chat';
END;
