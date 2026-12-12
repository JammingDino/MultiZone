-- The agent's browser (docs/BROWSER.md): one screenshot per step, so a run can be checked afterwards. Goes with its chat.
CREATE TABLE browser_shots (
  id TEXT PRIMARY KEY,
  chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  action TEXT NOT NULL,
  url TEXT NOT NULL DEFAULT '',
  title TEXT NOT NULL DEFAULT '',
  image BLOB NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX browser_shots_chat ON browser_shots(chat_id, created_at);
