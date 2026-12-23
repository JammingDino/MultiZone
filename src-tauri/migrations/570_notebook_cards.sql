-- A notebook is a card on its board (docs/NOTEBOOK.md). `carded`: it was given its card once, so an older notebook gets one
-- the first time its board opens, and never again after the user takes it off.
ALTER TABLE notebooks ADD COLUMN carded INTEGER NOT NULL DEFAULT 0;
