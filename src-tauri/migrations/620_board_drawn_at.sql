-- When a board was last drawn or written on, where that is not its last change: a rename or a setting moves `updated_at`
-- (the board's revision) on and leaves this at what it was. NULL: `updated_at` is it, so every board keeps its place, and
-- nothing is written here that sync would send again.
ALTER TABLE boards ADD COLUMN drawn_at INTEGER;
