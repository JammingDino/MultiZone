-- Once: a library with locked chats has both search indexes rewritten, as every lock now does.
INSERT INTO messages_fts(messages_fts) SELECT 'optimize' WHERE EXISTS (SELECT 1 FROM chats WHERE lock_kind IS NOT NULL);
INSERT INTO kb_chunks_fts(kb_chunks_fts) SELECT 'optimize' WHERE EXISTS (SELECT 1 FROM chats WHERE lock_kind IS NOT NULL);
