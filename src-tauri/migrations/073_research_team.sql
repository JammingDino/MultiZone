-- Team research (0.23.3): a lead run split into parts, each researched by a
-- sub-agent on a share of the budget. `team` marks a run that may split; a
-- part's run names its lead (`parent_run_id`) and lives in its sub-chat.
ALTER TABLE research_runs ADD COLUMN team INTEGER NOT NULL DEFAULT 0;
ALTER TABLE research_runs ADD COLUMN parent_run_id TEXT;
ALTER TABLE research_runs ADD COLUMN subchat_id TEXT;
CREATE INDEX IF NOT EXISTS idx_research_runs_parent ON research_runs(parent_run_id);
