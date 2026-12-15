-- Messages queued behind a running turn (commands::pending), kept so a restart does not lose them
-- and every window and the phone list the same ones. `seq` is the order they were typed in.
-- hidden is a JSON array of the unseen parts (a /skill's instructions).
CREATE TABLE pending_messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    chat_id TEXT NOT NULL,
    text TEXT NOT NULL,
    hidden TEXT NOT NULL DEFAULT '[]',
    mode TEXT NOT NULL DEFAULT 'next',
    state TEXT NOT NULL DEFAULT 'queued'
);
CREATE INDEX pending_messages_chat ON pending_messages(chat_id, seq);
