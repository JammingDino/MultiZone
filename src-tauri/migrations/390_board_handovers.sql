-- The Grid, step 4 (handover.rs): what an arrow into a chat card last handed that chat, by fingerprint, so it goes again
-- only once it changed. `how` is 'sent', or 'off' when the chip was taken off before sending.
CREATE TABLE board_handovers (
  chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  key TEXT NOT NULL,
  hash TEXT NOT NULL,
  how TEXT NOT NULL DEFAULT 'sent',
  at INTEGER NOT NULL,
  PRIMARY KEY (chat_id, key)
);
