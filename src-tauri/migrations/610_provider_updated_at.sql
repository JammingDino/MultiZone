-- When a provider was last saved, so a form read before a change made elsewhere isn't saved over it. 0: not since this version.
ALTER TABLE providers ADD COLUMN updated_at INTEGER NOT NULL DEFAULT 0;
