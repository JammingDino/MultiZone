-- A goal's limit now also counts what has only a price, not a cost from its provider. NULL: a goal from before, whose earlier
-- spending is still to be left out of it (goals.rs `count_from_here`). A new goal has 0.
ALTER TABLE goals ADD COLUMN uncounted_micros INTEGER;
