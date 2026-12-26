-- The zone and model picked for a message that waits its turn (commands::pending). NULL = the chat's own.
ALTER TABLE pending_messages ADD COLUMN zone_id TEXT;
ALTER TABLE pending_messages ADD COLUMN model TEXT;
