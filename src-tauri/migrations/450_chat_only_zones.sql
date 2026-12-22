-- Side by side: "ask two models the same thing" gives each model a zone of its own, which belongs to that one chat.
-- It answers, streams and can be edited like any zone, but no zone list shows it until it is kept (chat_id NULL).
ALTER TABLE zones ADD COLUMN chat_id TEXT REFERENCES chats(id) ON DELETE CASCADE;

-- How this chat lays out several answers ('columns'); NULL follows the zoneLayout setting.
ALTER TABLE chats ADD COLUMN zone_layout TEXT;

-- A branch still answered by such a zone, or still showing its answers, takes it over when the first chat is deleted.
CREATE TRIGGER chat_only_zones_move BEFORE DELETE ON chats
BEGIN
  UPDATE zones SET chat_id = COALESCE(
      (SELECT id FROM chats WHERE zone_id = zones.id AND id <> old.id LIMIT 1),
      (SELECT chat_id FROM chat_zones WHERE zone_id = zones.id AND chat_id <> old.id LIMIT 1),
      (SELECT chat_id FROM messages WHERE zone_id = zones.id AND chat_id <> old.id LIMIT 1),
      old.id)
    WHERE chat_id = old.id;
END;
