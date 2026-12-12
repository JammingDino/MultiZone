-- A goal item may name its own model; empty means the worker zone's (or the goal's workerModel).
ALTER TABLE goal_items ADD COLUMN model TEXT;
