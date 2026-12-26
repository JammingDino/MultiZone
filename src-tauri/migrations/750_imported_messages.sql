-- The messages of an imported chat by the id its export gives them, so a newer export of it adds only what is new. One the
-- user deletes here stays listed, and doesn't come back.
CREATE TABLE imported_messages (
  chat_id     TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL,
  PRIMARY KEY (chat_id, external_id)
) WITHOUT ROWID;
