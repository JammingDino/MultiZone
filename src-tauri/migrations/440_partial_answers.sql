-- What an answer being written has said so far, saved every two seconds (commands/messages/partial.rs). A row is gone
-- once the answer is saved as a message; one still here when the app starts is an answer a crash or a quit cut off.
CREATE TABLE partial_answers (
    message_id     TEXT PRIMARY KEY,
    chat_id        TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
    turn_id        TEXT NOT NULL,
    zone_id        TEXT,
    active_zone_id TEXT,
    content        TEXT NOT NULL,
    reasoning      TEXT NOT NULL,
    at             INTEGER NOT NULL
);
