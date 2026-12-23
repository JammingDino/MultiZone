-- 0.23.13: a finished chat or project can be put out of the way and keeps everything (NULL: not archived).
ALTER TABLE chats ADD COLUMN archived_at INTEGER;
ALTER TABLE projects ADD COLUMN archived_at INTEGER;

-- usage_daily per chat, for usage by project. A chat's project is read when asked, so moving a chat moves its use.
-- Nothing earlier can be backfilled: usage_daily keeps no chat.
CREATE TABLE usage_daily_chat (
  day TEXT NOT NULL,              -- YYYY-MM-DD, local
  chat_id TEXT NOT NULL,
  provider_id TEXT NOT NULL,
  model TEXT NOT NULL,
  requests INTEGER NOT NULL DEFAULT 0,
  input_tokens INTEGER NOT NULL DEFAULT 0,
  cached_input_tokens INTEGER NOT NULL DEFAULT 0,
  output_tokens INTEGER NOT NULL DEFAULT 0,
  cache_write_tokens INTEGER NOT NULL DEFAULT 0,
  cache_write_1h_tokens INTEGER NOT NULL DEFAULT 0,
  reported_cost_micros INTEGER,
  PRIMARY KEY (day, chat_id, provider_id, model)
);
