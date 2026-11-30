-- Encrypting a locked chat (0.21). See `chat_lock/seal.rs` for the design.
-- Numbered 065 rather than 064 so it cannot clash with a parallel branch's 064.
--
-- Each lock root's X25519 key pair: the public half in the clear (encrypting
-- needs only that), the secret wrapped under the chat's own password
-- (`lock_secret`) and sealed to the app key (`lock_secret_app`). Never
-- selected into the `Chat` row the window and API receive.
ALTER TABLE chats ADD COLUMN lock_public TEXT;
ALTER TABLE chats ADD COLUMN lock_secret TEXT;
ALTER TABLE chats ADD COLUMN lock_secret_app TEXT;
-- While encrypted, `title` holds the "Locked chat" placeholder and
-- `context_summary` is NULL; the real ones are here.
ALTER TABLE chats ADD COLUMN sealed_title TEXT;
ALTER TABLE chats ADD COLUMN sealed_summary TEXT;

-- The app key pair: the secret wrapped under the app password.
ALTER TABLE app_lock ADD COLUMN public_key TEXT;
ALTER TABLE app_lock ADD COLUMN secret TEXT;
