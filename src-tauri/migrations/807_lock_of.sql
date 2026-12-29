-- The chat an automation's run copied this chat's lock from (results.rs `lock_like_run`): opening that one opens this one
-- too, as long as both still have the same key. NULL for a chat locked by hand, or copied by one.
ALTER TABLE chats ADD COLUMN lock_of TEXT;
CREATE INDEX idx_chats_lock_of ON chats(lock_of) WHERE lock_of IS NOT NULL;
