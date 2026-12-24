-- Where a symlink pointed before the turn, so an undone delete or move brings back the link and not a copy of its
-- file. NULL: not a link, or not known (taken before this, or on Windows).
ALTER TABLE checkpoint_files ADD COLUMN link TEXT;
