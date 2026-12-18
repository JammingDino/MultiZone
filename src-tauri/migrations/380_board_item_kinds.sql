-- Chat cards on boards (0.23.10). Only its being there counts: a board row synced from a device without this column comes
-- from an app that drops chat cards it can't draw, so its items keep this device's cards (sync.rs apply).
ALTER TABLE boards ADD COLUMN item_kinds TEXT NOT NULL DEFAULT 'chat';
