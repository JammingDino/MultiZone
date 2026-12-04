-- Compete mode (0.23.3): a candidate sub-chat works in its own copy of the
-- project; resolve_working_dir reads this before the project's directory.
ALTER TABLE chats ADD COLUMN work_dir TEXT;

-- Compete mode (0.23.3): one row per run. The lead arms it (`/agents compete`),
-- calls `compete` with its diagnoses, and picks a candidate. Candidates, their
-- diffs and test results are a JSON array, so "pick another" works after the
-- copies are gone and the API hands the run back as one object.
CREATE TABLE compete_runs (
  id TEXT PRIMARY KEY,
  chat_id TEXT NOT NULL REFERENCES chats(id) ON DELETE CASCADE,
  -- The lead turn that took it.
  turn_id TEXT,
  -- armed | running | ranked | applied | stopped | failed
  status TEXT NOT NULL,
  task TEXT NOT NULL DEFAULT '',
  test_command TEXT,
  test_timeout_secs INTEGER,
  -- How many candidates the lead chose.
  n INTEGER,
  project_dir TEXT,
  -- Where the copies live while the run needs them.
  root TEXT,
  baseline TEXT,
  candidates TEXT NOT NULL DEFAULT '[]',
  ranking TEXT,
  winner INTEGER,
  reason TEXT,
  -- The final review of the winner: {findings, fixed}.
  review TEXT,
  tokens INTEGER NOT NULL DEFAULT 0,
  cost_usd REAL,
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX compete_runs_chat ON compete_runs (chat_id, created_at);

-- What a chat cost where the provider says (Claude Code does), so a run can
-- record its candidates' cost.
ALTER TABLE chat_usage ADD COLUMN reported_cost_micros INTEGER;
