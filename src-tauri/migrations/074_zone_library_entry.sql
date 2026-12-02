-- 0.23.2: the library entry a zone was installed from, so renaming either side
-- keeps the link (its Update badge). NULL for zones made by hand, and for zones
-- installed before this, which still match their entry by name.
ALTER TABLE zones ADD COLUMN library_entry_id TEXT;
