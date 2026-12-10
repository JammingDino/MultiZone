-- Deleting a chat cascades to its imported_chats row; without an index on chat_id every delete scanned the table.
CREATE INDEX IF NOT EXISTS idx_imported_chats_chat ON imported_chats(chat_id);
