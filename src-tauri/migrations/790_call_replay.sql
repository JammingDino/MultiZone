-- What a maker gives with a tool call and wants back with it (Google's thought signature): JSON by call id
-- (llm::types::Replay). Not a column of messages, so that no list of a chat's messages, export or share carries it.
CREATE TABLE call_replay (
    id   TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    data TEXT NOT NULL
);
