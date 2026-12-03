-- 0.23.3 (BL3): usage history for the Usage page and /api/usage/history.
-- Nothing earlier can be backfilled: chat_usage keeps no dates.

-- One row per change in a CLI's plan state, from the scheduler tick.
CREATE TABLE plan_usage_samples (
  cli TEXT NOT NULL,              -- 'claude' | 'codex'
  window TEXT NOT NULL,           -- 'five_hour' | 'seven_day'
  utilization REAL NOT NULL,      -- 0..1
  resets_at INTEGER NOT NULL,     -- unix s; identifies the window
  status TEXT NOT NULL,           -- 'allowed' | 'allowed_warning' | 'rejected'
  seen_at INTEGER NOT NULL,       -- unix ms, when the CLI reported it
  PRIMARY KEY (cli, window, seen_at)
);

-- Tokens per local day, provider, zone and model, beside chat_usage.
CREATE TABLE usage_daily (
  day TEXT NOT NULL,              -- YYYY-MM-DD, local
  provider_id TEXT NOT NULL,
  zone_id TEXT NOT NULL DEFAULT '',
  model TEXT NOT NULL,
  requests INTEGER NOT NULL DEFAULT 0,
  input_tokens INTEGER NOT NULL DEFAULT 0,
  cached_input_tokens INTEGER NOT NULL DEFAULT 0,
  output_tokens INTEGER NOT NULL DEFAULT 0,
  reported_cost_micros INTEGER,   -- only when the provider says what it charged
  PRIMARY KEY (day, provider_id, zone_id, model)
);
