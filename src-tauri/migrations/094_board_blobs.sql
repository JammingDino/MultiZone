-- Board history keeps each picture once: versions refer to it as `blob:<sha256>` instead of holding a whole copy.
CREATE TABLE board_blobs (
  board_id TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  hash TEXT NOT NULL,
  data TEXT NOT NULL,
  PRIMARY KEY (board_id, hash)
);

-- A recording also keeps what happened besides drawing (page changes, erasing), so the replay can show them.
ALTER TABLE board_audio ADD COLUMN events TEXT NOT NULL DEFAULT '[]';
