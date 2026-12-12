-- Meeting notebook, phase 3 (docs/NOTEBOOK.md). Several recordings on one board: each notebook keeps its own pages,
-- named "nb-summary" + page_tag and "nb-transcript" + page_tag ('' for the first, so existing boards are unchanged).
ALTER TABLE notebooks ADD COLUMN page_tag TEXT NOT NULL DEFAULT '';
-- A to-do sent on: a scheduled run ('schedule') or an automation's run ('automation'). Not synced.
CREATE TABLE todo_links (
  id TEXT PRIMARY KEY,
  reminder_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  target_id TEXT NOT NULL,
  target_name TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);
CREATE INDEX todo_links_reminder ON todo_links(reminder_id);
