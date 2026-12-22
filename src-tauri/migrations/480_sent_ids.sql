-- The ids phones and pages give the messages they send: a message sent again because its answer never came (the app closed,
-- the network went) is known from the first, also after a restart (T199).
CREATE TABLE sent_ids (
    chat_id   TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    client_id TEXT NOT NULL,
    sent_at   INTEGER NOT NULL,
    PRIMARY KEY (chat_id, client_id)
);
