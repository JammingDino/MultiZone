-- 0.23.3: each zone a chat has run on, as it was at the chat's first turn
-- there. Used when app_settings zoneSnapshots is "keep"; captured always, so
-- turning it on protects chats that ran since.
CREATE TABLE chat_zone_snapshots (
  chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  zone_id TEXT NOT NULL,            -- no FK: the snapshot outlives the zone, harmlessly
  zone_json TEXT NOT NULL,          -- the Zone as serialised
  zone_updated_at INTEGER NOT NULL, -- the zone's updated_at when taken
  taken_at INTEGER NOT NULL,
  PRIMARY KEY (chat_id, zone_id)
);
