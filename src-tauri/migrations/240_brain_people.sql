-- Everything, phase 4: people and topics (docs/SECOND_BRAIN.md).
-- An entity is a person or a topic found in chats, mail, notebooks and shared chats. Its aliases
-- say which names (person: `n:<name>`, `e:<email>`; topic: `t:<name>`) are the same one, so a
-- merge or a rename by the user sticks for what is found later. Mentions say where it came up
-- and are dropped with their source (opt-out, mailbox off); locked chats are filtered on read.
CREATE TABLE brain_entities (
  id         TEXT PRIMARY KEY,
  kind       TEXT NOT NULL,                 -- 'person' | 'topic'
  name       TEXT NOT NULL,
  renamed    INTEGER NOT NULL DEFAULT 0,    -- the user chose the name; finding a longer one does not change it
  hidden     INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);

CREATE TABLE brain_entity_aliases (
  kind      TEXT NOT NULL,
  key       TEXT NOT NULL,
  entity_id TEXT NOT NULL REFERENCES brain_entities(id) ON DELETE CASCADE,
  PRIMARY KEY (kind, key)
);
CREATE INDEX idx_brain_entity_aliases_entity ON brain_entity_aliases(entity_id);

CREATE TABLE brain_mentions (
  id        TEXT PRIMARY KEY,
  entity_id TEXT NOT NULL REFERENCES brain_entities(id) ON DELETE CASCADE,
  src_kind  TEXT NOT NULL,                  -- 'chat' | 'email' | 'notebook'
  src_id    TEXT NOT NULL,
  ref       TEXT,                           -- a chat's message id
  at        INTEGER NOT NULL,
  text      TEXT NOT NULL DEFAULT ''
);
CREATE INDEX idx_brain_mentions_src ON brain_mentions(src_kind, src_id);
CREATE INDEX idx_brain_mentions_entity ON brain_mentions(entity_id);
