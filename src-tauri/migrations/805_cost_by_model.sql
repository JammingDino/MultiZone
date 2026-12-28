-- A chat's cost is added up from these rows, each at its own model's price (usage_history.rs `cost_of`), between any two steps:
-- so they are found by chat, and requests the provider gave a cost for are kept apart from those it didn't.
-- day '': kept without a day, being past the days kept, or with the history off.
CREATE TABLE usage_daily_chat_new (
  chat_id TEXT NOT NULL,
  day TEXT NOT NULL,              -- YYYY-MM-DD, local
  provider_id TEXT NOT NULL,
  model TEXT NOT NULL,
  reported INTEGER NOT NULL DEFAULT 0, -- 1: with a cost from the provider, in reported_cost_micros
  requests INTEGER NOT NULL DEFAULT 0,
  input_tokens INTEGER NOT NULL DEFAULT 0,
  cached_input_tokens INTEGER NOT NULL DEFAULT 0,
  output_tokens INTEGER NOT NULL DEFAULT 0,
  cache_write_tokens INTEGER NOT NULL DEFAULT 0,
  cache_write_1h_tokens INTEGER NOT NULL DEFAULT 0,
  reported_cost_micros INTEGER,
  PRIMARY KEY (chat_id, provider_id, model, reported, day)
) WITHOUT ROWID;
INSERT INTO usage_daily_chat_new
  SELECT chat_id, day, provider_id, model, reported_cost_micros IS NOT NULL, requests, input_tokens, cached_input_tokens, output_tokens,
         cache_write_tokens, cache_write_1h_tokens, reported_cost_micros FROM usage_daily_chat;
DROP TABLE usage_daily_chat;
ALTER TABLE usage_daily_chat_new RENAME TO usage_daily_chat;
-- What is at work now under a spending limit goes on from the sum it had (usage_history.rs `keep_sums`, which takes this away).
INSERT INTO settings (key, value) SELECT 'costs_by_model', 'new'
  WHERE EXISTS (SELECT 1 FROM goals WHERE cap_usd IS NOT NULL AND uncounted_micros IS NOT NULL AND status NOT IN ('done', 'cancelled'))
     OR EXISTS (SELECT 1 FROM trigger_runs WHERE status IN ('running', 'waiting'));
