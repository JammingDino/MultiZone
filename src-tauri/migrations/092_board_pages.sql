-- Workings phase 6: pages (a list of {id, name}; items carry the page's id as `pg`, none = the first page),
-- board versions to step back through, and one recorded sound per board (strokes carry `at`, ms into it).
ALTER TABLE boards ADD COLUMN pages TEXT NOT NULL DEFAULT '[]';
CREATE TABLE board_versions (
  id TEXT PRIMARY KEY,
  board_id TEXT NOT NULL REFERENCES boards(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  label TEXT NOT NULL DEFAULT '',
  items TEXT NOT NULL,
  pages TEXT NOT NULL DEFAULT '[]'
);
CREATE INDEX idx_board_versions_board ON board_versions(board_id, created_at);
CREATE TABLE board_audio (
  board_id TEXT PRIMARY KEY REFERENCES boards(id) ON DELETE CASCADE,
  mime TEXT NOT NULL,
  ms INTEGER NOT NULL,
  src TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
