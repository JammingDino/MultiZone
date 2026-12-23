-- The restore that undid this change to this file (its own checkpoint's id). Kept because the disk
-- can't say so once the file has been edited again, and the row would offer an Undo that writes
-- over that edit.
ALTER TABLE checkpoint_files ADD COLUMN undone_by TEXT;
