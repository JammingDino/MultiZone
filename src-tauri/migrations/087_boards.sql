-- Boards (Workings phase 1): a drawing canvas as a tab. `strokes` is a JSON
-- array of {c: colour, w: width, p: [x, y, pressure, ...]} in board units,
-- saved whole on each change. A project's boards open on its study desk.
CREATE TABLE boards (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  strokes TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX boards_project ON boards(project_id);
