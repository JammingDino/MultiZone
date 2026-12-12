-- Live shared chats, phase 1 (docs/LIVE_SHARING.md).
-- One live share per chat: an invite code (shown again to the host, so kept as
-- text; it expires and rotates when a guest is removed) and a daily cap per guest.
CREATE TABLE IF NOT EXISTS chat_shares (
  id               TEXT PRIMARY KEY,
  chat_id          TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  code             TEXT NOT NULL,
  created_at       INTEGER NOT NULL,
  expires_at       INTEGER NOT NULL,
  daily_cap_micros INTEGER NOT NULL,
  ended_at         INTEGER
);
CREATE INDEX IF NOT EXISTS idx_chat_shares_chat ON chat_shares(chat_id);
CREATE INDEX IF NOT EXISTS idx_chat_shares_code ON chat_shares(code);

-- A guest holds a token for one share; only its hash is kept, as for devices.
CREATE TABLE IF NOT EXISTS chat_guests (
  id           TEXT PRIMARY KEY,
  share_id     TEXT NOT NULL REFERENCES chat_shares(id) ON DELETE CASCADE,
  name         TEXT NOT NULL,
  token_hash   TEXT NOT NULL UNIQUE,
  created_at   INTEGER NOT NULL,
  last_seen_at INTEGER,
  removed_at   INTEGER,
  spent_day    TEXT,
  spent_micros INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_chat_guests_share ON chat_guests(share_id);

-- Who wrote a user message in a shared chat: the guest's name; NULL is the host.
ALTER TABLE messages ADD COLUMN author TEXT;
