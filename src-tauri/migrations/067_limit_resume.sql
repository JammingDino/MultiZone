-- A chat waiting out a usage limit (0.23.0): at `resets_at` (+1 min) the app
-- sends a continue message into it. One per chat; deleting the chat drops it.
-- `attempts` counts the continue messages already sent for this wait, so a
-- limit that is still there at the reset is retried at most three times.
CREATE TABLE IF NOT EXISTS limit_resumes (
  chat_id    TEXT PRIMARY KEY REFERENCES chats(id) ON DELETE CASCADE,
  zone_id    TEXT,
  resets_at  INTEGER NOT NULL,
  attempts   INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
