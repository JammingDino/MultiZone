-- Memory scopes and chat locks (30 Nov): "locking a chat should lock
-- everything". `origin_chat_id` is the chat a memory was remembered in, so a
-- project or app memory learnt in a locked chat stays hidden with that chat
-- until it is opened, like its chat memories. NULL on older rows and on ones
-- the user typed in. Plain text, not a foreign key: once the chat is gone
-- there is no lock left to keep it behind.
ALTER TABLE memories ADD COLUMN origin_chat_id TEXT;
