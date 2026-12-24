-- A file's permissions before the turn, so an undone delete or move brings back a script that runs and a private file
-- that is still private. NULL: not known (taken before this, or on Windows).
ALTER TABLE checkpoint_files ADD COLUMN mode INTEGER;
