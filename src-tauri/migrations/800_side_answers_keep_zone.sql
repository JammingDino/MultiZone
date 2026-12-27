-- A side answer keeps its zone's id when that zone is deleted: SET NULL (007) made it one of the main conversation's.
-- Only the foreign key goes, as SQLite's own steps for that say (lang_altertable, section 7): no row is rewritten.
-- One table does two jobs: its CHECK stops the upgrade, with nothing changed, unless the text is there exactly once,
-- and making and dropping it moves on the schema version, so every other open connection reads the schema again.
CREATE TABLE zone_key_once (found INTEGER NOT NULL CHECK (found = 1));
INSERT INTO zone_key_once
SELECT COALESCE(SUM((length(sql) - length(replace(sql, 'zone_id TEXT REFERENCES zones(id) ON DELETE SET NULL', ''))) / length('zone_id TEXT REFERENCES zones(id) ON DELETE SET NULL')), 0)
  FROM sqlite_schema WHERE type = 'table' AND name = 'messages';

PRAGMA writable_schema = ON;
UPDATE sqlite_schema SET sql = replace(sql, 'zone_id TEXT REFERENCES zones(id) ON DELETE SET NULL', 'zone_id TEXT')
 WHERE type = 'table' AND name = 'messages';
DROP TABLE zone_key_once;
-- RESET is OFF, and this connection reads the schema again too.
PRAGMA writable_schema = RESET;
