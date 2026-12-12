-- Goals (docs/GOALS.md, phase 1): a multi-day code goal on a git folder. A lead chat plans items,
-- workers (sub-agent chats) build each item in its own git worktree on its own branch, and the
-- engine merges finished items into the goal branch with the project's tests as the gate.
-- Check-ins ride a scheduled_runs row (schedule_id); cards are what the user rates, ticks and
-- comments on, and their answers go into the next check-in (fed_back_at).
CREATE TABLE IF NOT EXISTS goals (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    folder TEXT NOT NULL,
    base_branch TEXT NOT NULL,
    goal_branch TEXT NOT NULL,
    lead_zone_id TEXT,
    worker_zone_id TEXT,
    worker_model TEXT,
    lead_chat_id TEXT,
    test_command TEXT,
    -- NULL = no cap (offered and suggested, not required).
    cap_usd REAL,
    -- Optional end of the spend line: spend paces linearly to cap_usd by then.
    deadline_at INTEGER,
    checkin_minutes INTEGER NOT NULL DEFAULT 60,
    schedule_id TEXT,
    max_workers INTEGER NOT NULL DEFAULT 1,
    -- The hook for the shell sandbox (docs/designs/computer-use.md phase 1): workers' chats carry it in agent_spec.
    sandboxed INTEGER NOT NULL DEFAULT 1,
    -- planning | running | paused | done | capped | cancelled
    status TEXT NOT NULL DEFAULT 'planning',
    note TEXT,
    last_checkin_at INTEGER,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS goal_items (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL REFERENCES goals(id) ON DELETE CASCADE,
    position INTEGER NOT NULL,
    title TEXT NOT NULL,
    detail TEXT,
    -- pending | working | merged | failed | skipped
    status TEXT NOT NULL DEFAULT 'pending',
    branch TEXT,
    work_dir TEXT,
    chat_id TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    note TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_goal_items_goal ON goal_items(goal_id, position);
CREATE INDEX IF NOT EXISTS idx_goal_items_chat ON goal_items(chat_id);

CREATE TABLE IF NOT EXISTS goal_cards (
    id TEXT PRIMARY KEY,
    goal_id TEXT NOT NULL REFERENCES goals(id) ON DELETE CASCADE,
    item_id TEXT,
    -- item | question | checkin | note
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    question TEXT,
    rating INTEGER,
    ticked INTEGER NOT NULL DEFAULT 0,
    comment TEXT,
    answered_at INTEGER,
    fed_back_at INTEGER,
    created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_goal_cards_goal ON goal_cards(goal_id, created_at);
