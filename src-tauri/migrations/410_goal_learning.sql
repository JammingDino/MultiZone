-- Goals phase 4 step 1 (docs/designs/goals-p4-learning.md): record real numbers once, when an item ends.
-- The item row triggers from 400 are per row, so the new columns sync to the phone with no trigger change.
ALTER TABLE goal_items ADD COLUMN started_at INTEGER;
ALTER TABLE goal_items ADD COLUMN active_ms INTEGER NOT NULL DEFAULT 0;
ALTER TABLE goal_items ADD COLUMN cost_micros INTEGER;
ALTER TABLE goal_items ADD COLUMN tokens INTEGER;
ALTER TABLE goal_items ADD COLUMN model_used TEXT;
ALTER TABLE goal_items ADD COLUMN est_low_ms INTEGER;
ALTER TABLE goal_items ADD COLUMN est_high_ms INTEGER;
ALTER TABLE goal_items ADD COLUMN est_cost_micros INTEGER;
ALTER TABLE goal_items ADD COLUMN backfilled INTEGER NOT NULL DEFAULT 0;

-- Filled in by step 4 (templates); the table is here so the goal can point at it.
CREATE TABLE goal_templates (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL DEFAULT 'code',
    description TEXT NOT NULL DEFAULT '',
    finish_line TEXT,
    test_command TEXT,
    cap_usd REAL,
    checkin_minutes INTEGER,
    max_workers INTEGER,
    lead_zone_id TEXT,
    worker_zone_id TEXT,
    worker_model TEXT,
    folder TEXT,
    items TEXT NOT NULL DEFAULT '[]',
    builtin INTEGER NOT NULL DEFAULT 0,
    uses INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
ALTER TABLE goals ADD COLUMN template_id TEXT;

-- backfill: items that ended before this get approximate numbers once (start = the worker chat's first message).
UPDATE goal_items SET
  started_at = (SELECT MIN(created_at) FROM messages WHERE chat_id = goal_items.chat_id),
  cost_micros = COALESCE((SELECT reported_cost_micros FROM chat_usage WHERE chat_id = goal_items.chat_id), 0),
  tokens = COALESCE((SELECT input_tokens + output_tokens FROM chat_usage WHERE chat_id = goal_items.chat_id), 0),
  backfilled = 1
WHERE finished_at IS NOT NULL AND started_at IS NULL AND backfilled = 0 AND chat_id IS NOT NULL;
UPDATE goal_items SET active_ms = MAX(finished_at - started_at, 0)
WHERE backfilled = 1 AND started_at IS NOT NULL AND active_ms = 0;
