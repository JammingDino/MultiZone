-- Live sharing phase 4 (docs/designs/live-sharing.md): boards this app joined as a guest of another
-- MultiZone app. The board row is the local copy; the guest token is in the secret store.
CREATE TABLE joined_boards (
    board_id TEXT PRIMARY KEY REFERENCES boards(id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    guest_id TEXT NOT NULL,
    name TEXT NOT NULL,
    chat_id TEXT,
    created_at INTEGER NOT NULL,
    ended_at INTEGER
);
CREATE INDEX joined_boards_chat ON joined_boards(chat_id);
