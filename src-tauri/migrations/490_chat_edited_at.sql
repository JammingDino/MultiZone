-- A change to a chat's name or settings. It is not activity: `updated_at`, which orders the
-- sidebar and marks a chat unread, stays. Sync takes the later of the two (sync::stamp).
ALTER TABLE chats ADD COLUMN edited_at INTEGER;
