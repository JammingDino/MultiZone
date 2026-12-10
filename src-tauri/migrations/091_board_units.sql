-- Workings phase 5: the units a board measures in (px, mm, cm or in) and how many of them
-- one board unit is, so a dimension line reads "42.0 mm" instead of a pixel count.
ALTER TABLE boards ADD COLUMN unit TEXT NOT NULL DEFAULT 'px';
ALTER TABLE boards ADD COLUMN unit_scale REAL NOT NULL DEFAULT 1;
