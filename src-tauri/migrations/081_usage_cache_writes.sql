-- Cache writes cost more than plain input (Anthropic: 1.25× for 5 minutes,
-- 2× for an hour), so the usage history keeps them apart to price them.
-- Rows from before this are zero here: their writes stay priced as input.
ALTER TABLE usage_daily ADD COLUMN cache_write_tokens INTEGER NOT NULL DEFAULT 0;
ALTER TABLE usage_daily ADD COLUMN cache_write_1h_tokens INTEGER NOT NULL DEFAULT 0;
