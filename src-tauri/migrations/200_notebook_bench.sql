-- Meeting notebook, phase 2: bench mode (docs/NOTEBOOK.md). Photos and readings stamped in time.
-- `entries`: [{id, at (ms since 1970), ms (into the recording, when known), photo, label, value, unit, text,
-- state: ok | reading | check | failed, note}]; only `ok` ones with a value are readings (the table, the chart,
-- the write-up). `rec_started_at`: when the current recording began (ms since 1970), to stamp what is added during it.
ALTER TABLE notebooks ADD COLUMN entries TEXT NOT NULL DEFAULT '[]';
ALTER TABLE notebooks ADD COLUMN rec_started_at INTEGER;
-- The photos themselves (data URLs), apart from the row every read of the notebook parses.
CREATE TABLE notebook_photos (
  id TEXT PRIMARY KEY,
  notebook_id TEXT NOT NULL REFERENCES notebooks(id) ON DELETE CASCADE,
  src TEXT NOT NULL
);
CREATE INDEX notebook_photos_nb ON notebook_photos(notebook_id);
