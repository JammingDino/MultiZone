-- Chains (docs/TRIGGERS.md, phase 2): retries with backoff, a daily spend cap
-- per trigger, and what each run cost. Conditions live in the steps' JSON.
ALTER TABLE triggers ADD COLUMN retries INTEGER NOT NULL DEFAULT 0;
ALTER TABLE triggers ADD COLUMN backoff_seconds INTEGER NOT NULL DEFAULT 30;
-- Dollars as millionths; NULL means no cap.
ALTER TABLE triggers ADD COLUMN daily_cap_micros INTEGER;
ALTER TABLE trigger_runs ADD COLUMN cost_micros INTEGER NOT NULL DEFAULT 0;
