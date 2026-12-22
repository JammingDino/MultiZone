-- Chats that ask before every call that sends, writes or runs something, whatever their zone lets them do (docs/TRIGGERS.md,
-- "Run once"). `lasts` 1: a chat Run once made, for good. 0: a chat it handed an answer to, until the next message that isn't
-- part of that (triggers/restart.rs).
CREATE TABLE asks_first (
    chat_id TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
    lasts   INTEGER NOT NULL
);
-- A sub-agent, a candidate, a goal's worker or a branch made from such a chat asks too, and still does once that chat is deleted
-- (which clears parent_chat_id).
CREATE TRIGGER asks_first_inherit AFTER INSERT ON chats WHEN NEW.parent_chat_id IS NOT NULL BEGIN
    INSERT OR IGNORE INTO asks_first (chat_id, lasts) SELECT NEW.id, lasts FROM asks_first WHERE chat_id = NEW.parent_chat_id;
END;
-- A message that waits behind a running turn keeps the rule until it is sent.
ALTER TABLE pending_messages ADD COLUMN asks_first INTEGER NOT NULL DEFAULT 0;
