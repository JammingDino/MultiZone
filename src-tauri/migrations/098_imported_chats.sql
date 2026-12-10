-- Chats brought in from another app's export (ChatGPT, Claude.ai, Claude Code, Codex).
-- One row per conversation, so importing the same file again adds nothing.
CREATE TABLE IF NOT EXISTS imported_chats (
  source      TEXT NOT NULL,
  external_id TEXT NOT NULL,
  chat_id     TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  imported_at INTEGER NOT NULL,
  PRIMARY KEY (source, external_id)
);
