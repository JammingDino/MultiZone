-- Triggers (docs/TRIGGERS.md): runs that start themselves on a folder change,
-- a webhook, a clock, new mail (IMAP or Gmail) or a calendar event.
--
-- `config` is the kind's own settings and `state` the pollers' bookmark (last
-- IMAP UID, Gmail ids already seen, the next scheduled time), both JSON so a
-- new kind needs no migration. `steps` are what follows the run: an approval
-- that waits for the user, or another zone's run with this one's answer.
-- Passwords are never here: they go to the OS keychain (`secret_store`).
CREATE TABLE IF NOT EXISTS triggers (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    kind         TEXT NOT NULL,
    zone_id      TEXT,
    project_id   TEXT,
    prompt       TEXT NOT NULL,
    config       TEXT NOT NULL DEFAULT '{}',
    steps        TEXT NOT NULL DEFAULT '[]',
    enabled      INTEGER NOT NULL DEFAULT 1,
    secret       TEXT,
    max_per_hour INTEGER NOT NULL DEFAULT 20,
    state        TEXT NOT NULL DEFAULT '{}',
    last_fired_at INTEGER,
    last_error   TEXT,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL
);

-- One row per firing: what set it off, where it is, and each step's chat.
-- `status`: running, waiting (an approval), done, failed, rejected, skipped.
CREATE TABLE IF NOT EXISTS trigger_runs (
    id          TEXT PRIMARY KEY,
    trigger_id  TEXT NOT NULL REFERENCES triggers(id) ON DELETE CASCADE,
    fired_at    INTEGER NOT NULL,
    source      TEXT NOT NULL,
    event       TEXT NOT NULL DEFAULT '{}',
    status      TEXT NOT NULL,
    step        INTEGER NOT NULL DEFAULT 0,
    chat_id     TEXT,
    output      TEXT,
    error       TEXT,
    steps_log   TEXT NOT NULL DEFAULT '[]',
    finished_at INTEGER
);
CREATE INDEX IF NOT EXISTS trigger_runs_by_trigger ON trigger_runs(trigger_id, fired_at DESC);

-- Where secrets go when the OS has no keychain to give them (the phone, a
-- Linux without a Secret Service, or MULTIZONE_SECRETS=db for tests).
CREATE TABLE IF NOT EXISTS secrets (
    key        TEXT PRIMARY KEY,
    value      TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
