-- The optional reviewer (0.24).
--
-- `projects.review` is the project's reviewer setting as JSON
-- ({enabled, providerId?, model?}); NULL inherits app_settings `reviewDefault`,
-- which is off unless turned on. One `reviews` row per agent response that
-- changed files while the reviewer was on: the UNIQUE turn is what makes it
-- once per response. `findings` is the reviewer's list, read whole.
ALTER TABLE projects ADD COLUMN review TEXT;

CREATE TABLE reviews (
  id          TEXT PRIMARY KEY,
  chat_id     TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  turn_id     TEXT NOT NULL UNIQUE,
  message_id  TEXT,
  status      TEXT NOT NULL DEFAULT 'running',
  findings    TEXT NOT NULL DEFAULT '[]',
  fix_prompt  TEXT,
  error       TEXT,
  subchat_id  TEXT,
  provider_id TEXT,
  model       TEXT,
  dismissed   INTEGER NOT NULL DEFAULT 0,
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
);
CREATE INDEX idx_reviews_chat ON reviews(chat_id, created_at);
